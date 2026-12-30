#[cfg(feature = "tracy")]
use std::collections::HashMap;
#[cfg(feature = "tracy")]
use std::sync::{Mutex, OnceLock};

pub mod gpu;
pub mod memory;

pub use gpu::{
    GpuTimestampPool, GpuTimestampSample, TracyGpuContext, TracyGpuSpan, upload_monotonic_gpu_spans,
};
pub use memory::{
    MemoryShadowPool, MemorySummary, PoolSnapshot, TracingGlobalAllocator, VRAM_CATEGORY_COUNT,
    VramCategory, memory_summary, plot_vram_categories, sample_process_memory_bytes,
    sync_connected_memory_pools, untracked_frees_counts, vram_alloc, vram_alloc_categorized,
    vram_block_alloc, vram_block_free, vram_free,
};

#[cfg(feature = "tracy")]
const ZONE_CALLSTACK_DEPTH: u16 = if cfg!(feature = "tracy-sampling") {
    10
} else {
    0
};

#[cfg(feature = "tracy")]
static PLOT_NAMES: OnceLock<Mutex<HashMap<&'static str, tracy_client::PlotName>>> = OnceLock::new();

#[cfg(feature = "tracy")]
pub struct ZoneGuard {
    _span: Option<tracy_client::Span>,
}

#[cfg(not(feature = "tracy"))]
pub struct ZoneGuard;

pub fn tracing_startup() {
    #[cfg(feature = "tracy")]
    {
        let _ = tracy_client::Client::start();
        memory::set_profiler_ready(true);
    }
}

pub fn tracing_shutdown() -> (u64, u64, u64) {
    memory::set_profiler_ready(false);
    untracked_frees_counts()
}

pub fn is_connected() -> bool {
    #[cfg(feature = "tracy")]
    {
        tracy_client::Client::running().is_some() && tracy_client::Client::is_connected()
    }
    #[cfg(not(feature = "tracy"))]
    {
        false
    }
}

pub fn frame_mark() {
    #[cfg(feature = "tracy")]
    {
        memory::sync_connected_memory_pools();
        if let Some(client) = tracy_client::Client::running() {
            client.frame_mark();
        }
    }
}

pub fn set_thread_name(name: &str) {
    #[cfg(feature = "tracy")]
    {
        if let Some(client) = tracy_client::Client::running() {
            client.set_thread_name(name);
        }
    }
    #[cfg(not(feature = "tracy"))]
    {
        let _ = name;
    }
}

pub fn message(text: &str) {
    #[cfg(feature = "tracy")]
    {
        if let Some(client) = tracy_client::Client::running() {
            client.message(text, 0);
        }
    }
    #[cfg(not(feature = "tracy"))]
    {
        let _ = text;
    }
}

pub fn plot_f64(name: &'static str, value: f64) {
    #[cfg(feature = "tracy")]
    {
        if let Some(client) = tracy_client::Client::running() {
            let map = PLOT_NAMES.get_or_init(|| Mutex::new(HashMap::new()));
            let plot_name = if let Ok(mut guard) = map.lock() {
                *guard
                    .entry(name)
                    .or_insert_with(|| tracy_client::PlotName::new_leak(name.to_owned()))
            } else {
                return;
            };
            client.plot(plot_name, value);
        }
    }
    #[cfg(not(feature = "tracy"))]
    {
        let _ = (name, value);
    }
}

#[track_caller]
pub fn zone_span(name: &'static str) -> ZoneGuard {
    #[cfg(feature = "tracy")]
    {
        let location = core::panic::Location::caller();
        let span = tracy_client::Client::running().map(|client| {
            client.span_alloc(
                Some(name),
                name,
                location.file(),
                location.line(),
                ZONE_CALLSTACK_DEPTH,
            )
        });
        ZoneGuard { _span: span }
    }
    #[cfg(not(feature = "tracy"))]
    {
        let _ = name;
        ZoneGuard
    }
}
