use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Weak};
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Value, json};

pub(crate) type ApiReply = Result<Value, ApiError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ApiError {
    pub(crate) status: u16,
    pub(crate) message: String,
}

pub(crate) struct QueryMailbox<Query> {
    pending: AtomicBool,
    inbox: Mutex<Inbox<Query>>,
}

struct Inbox<Query> {
    closed: bool,
    envelopes: VecDeque<Envelope<Query>>,
}

struct Envelope<Query> {
    query: Query,
    requester: Weak<()>,
    reply_sender: SyncSender<ApiReply>,
}

impl ApiError {
    pub(crate) fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub(crate) fn bad_request(message: impl Into<String>) -> Self {
        Self::new(400, message)
    }

    pub(crate) fn body(&self) -> Value {
        json!({ "error": self.message })
    }
}

impl<Query> Default for QueryMailbox<Query> {
    fn default() -> Self {
        Self {
            pending: AtomicBool::new(false),
            inbox: Mutex::new(Inbox {
                closed: false,
                envelopes: VecDeque::new(),
            }),
        }
    }
}

impl<Query> QueryMailbox<Query> {
    pub(crate) fn ask(&self, query: Query, timeout: Duration) -> ApiReply {
        let requester = Arc::new(());
        let (reply_sender, reply_receiver) = mpsc::sync_channel(1);
        {
            let mut inbox = self.inbox.lock();
            if inbox.closed {
                return Err(closed_error());
            }
            inbox.envelopes.push_back(Envelope {
                query,
                requester: Arc::downgrade(&requester),
                reply_sender,
            });
            self.pending.store(true, Ordering::Release);
        }
        match reply_receiver.recv_timeout(timeout) {
            Ok(reply) => reply,
            Err(RecvTimeoutError::Timeout) => Err(ApiError::new(
                503,
                "O jogo não respondeu à consulta a tempo",
            )),
            Err(RecvTimeoutError::Disconnected) => Err(closed_error()),
        }
    }

    pub(crate) fn service(&self, mut answer: impl FnMut(&Query) -> ApiReply) {
        if !self.pending.load(Ordering::Acquire) {
            return;
        }
        let envelopes = {
            let mut inbox = self.inbox.lock();
            self.pending.store(false, Ordering::Release);
            std::mem::take(&mut inbox.envelopes)
        };
        for envelope in envelopes {
            if envelope.requester.strong_count() == 0 {
                continue;
            }
            let _ = envelope.reply_sender.send(answer(&envelope.query));
        }
    }

    pub(crate) fn close(&self) {
        let mut inbox = self.inbox.lock();
        inbox.closed = true;
        inbox.envelopes.clear();
        self.pending.store(false, Ordering::Release);
    }
}

fn closed_error() -> ApiError {
    ApiError::new(503, "A API de depuração está encerrando")
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Instant;

    use super::*;

    #[test]
    fn reply_crosses_threads() {
        let mailbox = Arc::new(QueryMailbox::<u32>::default());
        let asker = Arc::clone(&mailbox);
        let handle = thread::spawn(move || asker.ask(21, Duration::from_secs(5)));
        while !handle.is_finished() {
            mailbox.service(|&query| Ok(json!(query * 2)));
            thread::yield_now();
        }
        assert_eq!(handle.join().expect("thread"), Ok(json!(42)));
    }

    #[test]
    fn unanswered_query_times_out_with_503() {
        let mailbox = QueryMailbox::<u32>::default();
        let error = mailbox
            .ask(1, Duration::from_millis(10))
            .expect_err("esperado tempo esgotado");
        assert_eq!(error.status, 503);
    }

    #[test]
    fn abandoned_query_is_not_executed() {
        let mailbox = QueryMailbox::<u32>::default();
        let _ = mailbox.ask(1, Duration::from_millis(1));
        let mut calls = 0;
        mailbox.service(|_| {
            calls += 1;
            Ok(Value::Null)
        });
        assert_eq!(calls, 0);
    }

    #[test]
    fn service_without_pending_query_does_not_call_answer() {
        let mailbox = QueryMailbox::<u32>::default();
        mailbox.service(|_| panic!("não deveria ser chamado"));
    }

    #[test]
    fn close_releases_waiting_and_later_queries() {
        let mailbox = Arc::new(QueryMailbox::<u32>::default());
        let asker = Arc::clone(&mailbox);
        let started = Instant::now();
        let handle = thread::spawn(move || asker.ask(1, Duration::from_secs(30)));
        while !mailbox.pending.load(Ordering::Acquire) {
            thread::yield_now();
        }
        mailbox.close();
        let waiting = handle.join().expect("thread").expect_err("fechada");
        let later = mailbox
            .ask(2, Duration::from_secs(30))
            .expect_err("fechada");
        assert_eq!(waiting.status, 503);
        assert_eq!(later.status, 503);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
