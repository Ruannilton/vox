use tracing::error;
use winit::event_loop::{ControlFlow, EventLoop};

use crate::voxapp::VoxApp;
use crate::voxapp::vox_app_config::{VoxAppConfig, parse_cli, run_content_check};

mod voxapp;

#[global_allocator]
static GLOBAL_ALLOCATOR: vox_tracy::TracingGlobalAllocator =
    vox_tracy::TracingGlobalAllocator::new();

const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let cli = parse_cli();
    if cli.check_content {
        std::process::exit(run_content_check(&cli));
    }
    let app_config = VoxAppConfig::new(cli);

    let event_loop = EventLoop::new().expect("falha ao criar EventLoop winit");
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = VoxApp::new(app_config);

    if let Err(err) = event_loop.run_app(&mut app) {
        error!("Erro no loop de eventos winit: {}", err);
        app.record_failure();
    }
    app.shutdown();
    let exit_code = app.exit_code();
    drop(app);
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}
