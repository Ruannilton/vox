mod http;
pub(crate) mod mailbox;
pub(crate) mod main_queries;
mod routes;
pub(crate) mod world_queries;

use std::io::{self, Read};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use tracing::info;

use self::mailbox::{ApiError, ApiReply, QueryMailbox};
use self::main_queries::{MainQuery, answer_main_query};
use self::routes::ApiQuery;
use self::world_queries::WorldQuery;
use crate::debug::state::WorldDebugPort;

pub use self::main_queries::MainView;

const MAX_CONNECTIONS: usize = 16;
const QUERY_TIMEOUT: Duration = Duration::from_secs(2);
const LOAD_RETRY_INTERVAL: Duration = Duration::from_millis(20);
const SOCKET_TIMEOUT: Duration = Duration::from_secs(1);
const DRAIN_TIMEOUT: Duration = Duration::from_millis(50);
const MAX_DRAIN_BYTES: u64 = 64 * 1024;

pub struct DebugApi {
    address: SocketAddr,
    context: Arc<ServerContext>,
    accept_thread: Option<JoinHandle<()>>,
}

struct ServerContext {
    stop_requested: AtomicBool,
    open_connections: AtomicUsize,
    main_mailbox: QueryMailbox<MainQuery>,
    world: RwLock<Arc<WorldDebugPort>>,
}

struct ConnectionSlot(Arc<ServerContext>);

impl DebugApi {
    pub fn start(port: u16, world: Arc<WorldDebugPort>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let address = listener.local_addr()?;
        let context = Arc::new(ServerContext {
            stop_requested: AtomicBool::new(false),
            open_connections: AtomicUsize::new(0),
            main_mailbox: QueryMailbox::default(),
            world: RwLock::new(world),
        });
        let accept_context = Arc::clone(&context);
        let accept_thread = thread::Builder::new()
            .name("debug_api".to_owned())
            .spawn(move || accept_loop(listener, accept_context))?;
        info!("API de depuração em http://{address}/");
        Ok(Self {
            address,
            context,
            accept_thread: Some(accept_thread),
        })
    }

    pub fn replace_world_port(&self, world: Arc<WorldDebugPort>) {
        let previous = std::mem::replace(&mut *self.context.world.write(), world);
        previous.mailbox.close();
    }

    pub fn service_main(&self, view: &mut MainView<'_>) {
        let world = Arc::clone(&self.context.world.read());
        let catalog = &world.catalog;
        self.context.main_mailbox.service(|query| {
            let _zone = vox_tracy::zone_span("debug_api_main_query");
            answer_main_query(query, view, catalog)
        });
    }

    pub fn stop(&mut self) {
        let Some(accept_thread) = self.accept_thread.take() else {
            return;
        };
        self.context.stop_requested.store(true, Ordering::Release);
        self.context.main_mailbox.close();
        self.context.world.read().mailbox.close();
        if TcpStream::connect_timeout(&self.address, SOCKET_TIMEOUT).is_ok() {
            let _ = accept_thread.join();
        }
    }
}

impl Drop for DebugApi {
    fn drop(&mut self) {
        self.stop();
    }
}

impl ServerContext {
    fn answer(&self, query: ApiQuery) -> ApiReply {
        match query {
            ApiQuery::Index => Ok(routes::index()),
            ApiQuery::Main(query) => self.main_mailbox.ask(query, QUERY_TIMEOUT),
            ApiQuery::World(query) => self.ask_world(query),
        }
    }

    fn ask_world(&self, query: WorldQuery) -> ApiReply {
        let deadline = Instant::now() + QUERY_TIMEOUT;
        let world = Arc::clone(&self.world.read());
        let mut reply = world.mailbox.ask(query.clone(), QUERY_TIMEOUT);
        while query.awaits_load(&reply) {
            thread::sleep(LOAD_RETRY_INTERVAL);
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() || self.stop_requested.load(Ordering::Acquire) {
                break;
            }
            let world = Arc::clone(&self.world.read());
            match world.mailbox.ask(query.clone(), remaining) {
                Err(ApiError { status: 503, .. }) => break,
                next => reply = next,
            }
        }
        reply
    }
}

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.open_connections.fetch_sub(1, Ordering::AcqRel);
    }
}

fn accept_loop(listener: TcpListener, context: Arc<ServerContext>) {
    vox_tracy::set_thread_name("debug_api");
    for incoming in listener.incoming() {
        if context.stop_requested.load(Ordering::Acquire) {
            break;
        }
        let Ok(stream) = incoming else {
            thread::sleep(LOAD_RETRY_INTERVAL);
            continue;
        };
        let open_before = context.open_connections.fetch_add(1, Ordering::AcqRel);
        let slot = ConnectionSlot(Arc::clone(&context));
        if open_before >= MAX_CONNECTIONS {
            let error = ApiError::new(503, "Conexões simultâneas demais");
            respond(stream, Err(error));
            continue;
        }
        let _ = thread::Builder::new()
            .name("debug_api_connection".to_owned())
            .spawn(move || serve_connection(stream, &slot.0));
    }
}

fn serve_connection(mut stream: TcpStream, context: &ServerContext) {
    let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
    let reply = http::read_request(&mut stream)
        .and_then(|request| routes::resolve(&request))
        .and_then(|query| context.answer(query));
    respond(stream, reply);
}

fn respond(mut stream: TcpStream, reply: ApiReply) {
    let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
    let written = match reply {
        Ok(body) => http::write_response(&mut stream, 200, &body),
        Err(error) => http::write_response(&mut stream, error.status, &error.body()),
    };
    if written.is_ok() && stream.shutdown(Shutdown::Write).is_ok() {
        let _ = stream.set_read_timeout(Some(DRAIN_TIMEOUT));
        let _ = io::copy(&mut stream.take(MAX_DRAIN_BYTES), &mut io::sink());
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use serde_json::{Value, json};

    use super::*;

    fn start() -> DebugApi {
        DebugApi::start(0, Arc::new(WorldDebugPort::default())).expect("porta livre")
    }

    fn get(address: SocketAddr, target: &str) -> (u16, Value) {
        let mut stream = TcpStream::connect(address).expect("conexão");
        write!(stream, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").expect("envio");
        read_response(stream)
    }

    fn read_response(mut stream: TcpStream) -> (u16, Value) {
        let mut response = String::new();
        stream.read_to_string(&mut response).expect("resposta");
        let status = response[9..12].parse().expect("status");
        let (_, body) = response.split_once("\r\n\r\n").expect("corpo");
        (status, serde_json::from_str(body).expect("json"))
    }

    #[test]
    fn serves_index_and_errors_over_tcp() {
        let api = start();
        let (status, body) = get(api.address, "/");
        assert_eq!(status, 200);
        assert!(
            body["routes"]
                .as_array()
                .is_some_and(|routes| !routes.is_empty())
        );
        assert_eq!(get(api.address, "/api/nada").0, 404);
        let (status, body) = get(api.address, "/api/chunk?x=1&y=2&z=tres");
        assert_eq!(status, 400);
        assert_eq!(body, json!({ "error": "Parâmetro inválido: z" }));
    }

    #[test]
    fn world_query_is_answered_by_the_owner_thread() {
        let api = start();
        let address = api.address;
        let client = thread::spawn(move || get(address, "/api/world"));
        while !client.is_finished() {
            api.context
                .world
                .read()
                .mailbox
                .service(|_| Ok(json!({ "revision": 7 })));
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            client.join().expect("cliente"),
            (200, json!({ "revision": 7 }))
        );
    }

    #[test]
    fn load_query_is_asked_again_until_available() {
        let api = start();
        let address = api.address;
        let client = thread::spawn(move || get(address, "/api/block?x=0&y=0&z=0&load=true"));
        let mut calls = 0;
        while !client.is_finished() {
            api.context.world.read().mailbox.service(|_| {
                calls += 1;
                Ok(if calls < 3 {
                    json!({ "available": false, "reason": "not_in_mirror" })
                } else {
                    json!({ "available": true })
                })
            });
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            client.join().expect("cliente"),
            (200, json!({ "available": true }))
        );
        assert_eq!(calls, 3);
    }

    #[test]
    fn busy_port_is_an_error_and_stop_releases_it() {
        let mut api = start();
        let port = api.address.port();
        assert!(DebugApi::start(port, Arc::new(WorldDebugPort::default())).is_err());
        api.stop();
        api.stop();
        assert!(DebugApi::start(port, Arc::new(WorldDebugPort::default())).is_ok());
    }

    #[test]
    fn stop_does_not_wait_for_pending_queries() {
        let mut api = start();
        let address = api.address;
        let client = thread::spawn(move || get(address, "/api/status"));
        while api.context.open_connections.load(Ordering::Acquire) == 0 {
            thread::yield_now();
        }
        let started = Instant::now();
        api.stop();
        assert_eq!(client.join().expect("cliente").0, 503);
        assert!(started.elapsed() < QUERY_TIMEOUT / 2);
    }

    #[test]
    fn rejects_connections_above_the_limit() {
        let api = start();
        let idle: Vec<TcpStream> = (0..MAX_CONNECTIONS)
            .map(|_| TcpStream::connect(api.address).expect("conexão"))
            .collect();
        let extra = TcpStream::connect(api.address).expect("conexão");
        assert_eq!(read_response(extra).0, 503);
        drop(idle);
    }
}
