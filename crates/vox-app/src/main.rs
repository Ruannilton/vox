use tracing::error;
use winit::event_loop::{ControlFlow, EventLoop};

use crate::voxapp::{VoxApp, vox_app_config::VoxAppConfig};

mod voxapp;

#[global_allocator]
static GLOBAL_ALLOCATOR: vox_tracy::TracingGlobalAllocator =
    vox_tracy::TracingGlobalAllocator::new();

const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let app_config = VoxAppConfig::new();

    let event_loop = EventLoop::new().expect("falha ao criar EventLoop winit");
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = VoxApp::new(app_config);

    if let Err(err) = event_loop.run_app(&mut app) {
        error!("Erro no loop de eventos winit: {}", err);
    }
    app.shutdown();
}
