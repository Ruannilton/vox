use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashMap;
#[cfg(feature = "tracy")]
use std::collections::HashSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;

pub const VRAM_CATEGORY_COUNT: usize = 12;

#[cfg(feature = "tracy")]
const TRACY_POOL_VRAM: &[u8] = b"VRAM\0";
#[cfg(feature = "tracy")]
const TRACY_POOL_VRAM_BLOCKS: &[u8] = b"VRAM_Blocks\0";

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VramCategory {
    ChunksFull = 0,
    ChunksCoarseLod = 1,
    Lighting = 2,
    RayTracing = 3,
    Fluids = 4,
    Subvoxels = 5,
    Textures = 6,
    Atmosphere = 7,
    FrameGraphTransient = 8,
    Ui = 9,
    Staging = 10,
    Other = 11,
}

impl VramCategory {
    pub const ALL: [Self; VRAM_CATEGORY_COUNT] = [
        Self::ChunksFull,
        Self::ChunksCoarseLod,
        Self::Lighting,
        Self::RayTracing,
        Self::Fluids,
        Self::Subvoxels,
        Self::Textures,
        Self::Atmosphere,
        Self::FrameGraphTransient,
        Self::Ui,
        Self::Staging,
        Self::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::ChunksFull => "ChunksFull",
            Self::ChunksCoarseLod => "ChunksCoarseLod",
            Self::Lighting => "Lighting",
            Self::RayTracing => "RayTracing",
            Self::Fluids => "Fluids",
            Self::Subvoxels => "Subvoxels",
            Self::Textures => "Textures",
            Self::Atmosphere => "Atmosphere",
            Self::FrameGraphTransient => "FrameGraphTransient",
            Self::Ui => "Ui",
            Self::Staging => "Staging",
            Self::Other => "Other",
        }
    }

    pub fn tracy_plot_name(self) -> &'static str {
        match self {
            Self::ChunksFull => "VRAM/Stage/ChunksFull",
            Self::ChunksCoarseLod => "VRAM/Stage/ChunksCoarseLod",
            Self::Lighting => "VRAM/Stage/Lighting",
            Self::RayTracing => "VRAM/Stage/RayTracing",
            Self::Fluids => "VRAM/Stage/Fluids",
            Self::Subvoxels => "VRAM/Stage/Subvoxels",
            Self::Textures => "VRAM/Stage/Textures",
            Self::Atmosphere => "VRAM/Stage/Atmosphere",
            Self::FrameGraphTransient => "VRAM/Stage/FrameGraphTransient",
            Self::Ui => "VRAM/Stage/Ui",
            Self::Staging => "VRAM/Stage/Staging",
            Self::Other => "VRAM/Stage/Other",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolSnapshot {
    pub live_bytes: u64,
    pub live_count: u64,
    pub untracked_frees: u64,
    pub tracked_entries: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemorySummary {
    pub ram: PoolSnapshot,
    pub vram: PoolSnapshot,
    pub vram_blocks: PoolSnapshot,
    pub vram_by_category: [(VramCategory, PoolSnapshot); VRAM_CATEGORY_COUNT],
}

impl Default for VramCategory {
    fn default() -> Self {
        Self::Other
    }
}

#[derive(Default)]
struct ShadowPoolState {
    allocations: HashMap<usize, usize>,
    categories: HashMap<usize, VramCategory>,
    category_live_bytes: [u64; VRAM_CATEGORY_COUNT],
    category_live_counts: [u64; VRAM_CATEGORY_COUNT],
    #[cfg(feature = "tracy")]
    sent_to_tracy: HashSet<usize>,
    live_bytes: u64,
    live_count: u64,
    untracked_frees: u64,
}

pub struct MemoryShadowPool {
    state: Mutex<ShadowPoolState>,
}

impl MemoryShadowPool {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(ShadowPoolState::default()),
        }
    }

    pub fn record_alloc(&self, pointer: usize, size: usize) {
        self.record_alloc_categorized(pointer, size, VramCategory::Other);
    }

    pub fn record_alloc_categorized(&self, pointer: usize, size: usize, category: VramCategory) {
        if pointer == 0 || size == 0 {
            return;
        }
        let mut guard = self.state.lock();
        if let Some(previous_size) = guard.allocations.insert(pointer, size) {
            guard.live_bytes = guard.live_bytes.saturating_sub(previous_size as u64);
            if let Some(previous_category) = guard.categories.insert(pointer, category) {
                let previous_index = previous_category as usize;
                guard.category_live_bytes[previous_index] = guard.category_live_bytes
                    [previous_index]
                    .saturating_sub(previous_size as u64);
                guard.category_live_counts[previous_index] =
                    guard.category_live_counts[previous_index].saturating_sub(1);
            }
        } else {
            guard.live_count = guard.live_count.saturating_add(1);
            guard.categories.insert(pointer, category);
        }
        let category_index = category as usize;
        guard.category_live_bytes[category_index] =
            guard.category_live_bytes[category_index].saturating_add(size as u64);
        guard.category_live_counts[category_index] =
            guard.category_live_counts[category_index].saturating_add(1);
        guard.live_bytes = guard.live_bytes.saturating_add(size as u64);
    }

    pub fn record_free(&self, pointer: usize) -> Option<usize> {
        if pointer == 0 {
            return None;
        }
        let mut guard = self.state.lock();
        if let Some(previous_size) = guard.allocations.remove(&pointer) {
            #[cfg(feature = "tracy")]
            guard.sent_to_tracy.remove(&pointer);
            if let Some(category) = guard.categories.remove(&pointer) {
                let category_index = category as usize;
                guard.category_live_bytes[category_index] = guard.category_live_bytes
                    [category_index]
                    .saturating_sub(previous_size as u64);
                guard.category_live_counts[category_index] =
                    guard.category_live_counts[category_index].saturating_sub(1);
            }
            guard.live_bytes = guard.live_bytes.saturating_sub(previous_size as u64);
            guard.live_count = guard.live_count.saturating_sub(1);
            Some(previous_size)
        } else {
            guard.untracked_frees = guard.untracked_frees.saturating_add(1);
            None
        }
    }

    pub fn category_snapshots(&self) -> [(VramCategory, PoolSnapshot); VRAM_CATEGORY_COUNT] {
        let guard = self.state.lock();
        let mut result = [(VramCategory::Other, PoolSnapshot::default()); VRAM_CATEGORY_COUNT];
        for (index, &category) in VramCategory::ALL.iter().enumerate() {
            result[index] = (
                category,
                PoolSnapshot {
                    live_bytes: guard.category_live_bytes[index],
                    live_count: guard.category_live_counts[index],
                    untracked_frees: 0,
                    tracked_entries: guard.category_live_counts[index] as usize,
                },
            );
        }
        result
    }

    pub fn snapshot(&self) -> PoolSnapshot {
        let guard = self.state.lock();
        PoolSnapshot {
            live_bytes: guard.live_bytes,
            live_count: guard.live_count,
            untracked_frees: guard.untracked_frees,
            tracked_entries: guard.allocations.len(),
        }
    }

    pub fn clear(&self) {
        let mut guard = self.state.lock();
        guard.allocations.clear();
        guard.categories.clear();
        guard.category_live_bytes = [0; VRAM_CATEGORY_COUNT];
        guard.category_live_counts = [0; VRAM_CATEGORY_COUNT];
        guard.live_bytes = 0;
        guard.live_count = 0;
        guard.untracked_frees = 0;
    }
}

impl Default for MemoryShadowPool {
    fn default() -> Self {
        Self::new()
    }
}

struct MemoryRegistry {
    profiler_ready: AtomicBool,
    #[cfg(feature = "tracy")]
    was_connected: AtomicBool,
    ram_pool: MemoryShadowPool,
    vram_pool: MemoryShadowPool,
    vram_block_pool: MemoryShadowPool,
}

impl MemoryRegistry {
    fn new() -> Self {
        Self {
            profiler_ready: AtomicBool::new(false),
            #[cfg(feature = "tracy")]
            was_connected: AtomicBool::new(false),
            ram_pool: MemoryShadowPool::new(),
            vram_pool: MemoryShadowPool::new(),
            vram_block_pool: MemoryShadowPool::new(),
        }
    }
}

pub struct TracingGlobalAllocator;

impl TracingGlobalAllocator {
    pub const fn new() -> Self {
        Self
    }
}

impl Default for TracingGlobalAllocator {
    fn default() -> Self {
        Self::new()
    }
}

thread_local! {
    static IN_ALLOCATOR_GUARD: Cell<bool> = const { Cell::new(false) };
}

static MEMORY_REGISTRY: OnceLock<MemoryRegistry> = OnceLock::new();

fn registry() -> &'static MemoryRegistry {
    MEMORY_REGISTRY.get_or_init(MemoryRegistry::new)
}

unsafe impl GlobalAlloc for TracingGlobalAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            with_reentrancy_guard(|| {
                let current_registry = registry();
                current_registry
                    .ram_pool
                    .record_alloc(pointer as usize, layout.size());
                emit_tracy_ram_alloc(current_registry, pointer, layout.size());
            });
        }
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        if !pointer.is_null() {
            with_reentrancy_guard(|| {
                let current_registry = registry();
                current_registry
                    .ram_pool
                    .record_alloc(pointer as usize, layout.size());
                emit_tracy_ram_alloc(current_registry, pointer, layout.size());
            });
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        if !pointer.is_null() {
            with_reentrancy_guard(|| {
                let current_registry = registry();
                if current_registry
                    .ram_pool
                    .record_free(pointer as usize)
                    .is_some()
                {
                    emit_tracy_ram_free(current_registry, pointer);
                }
            });
        }
        unsafe { System.dealloc(pointer, layout) };
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if !pointer.is_null() {
            with_reentrancy_guard(|| {
                let current_registry = registry();
                if current_registry
                    .ram_pool
                    .record_free(pointer as usize)
                    .is_some()
                {
                    emit_tracy_ram_free(current_registry, pointer);
                }
            });
        }
        let new_pointer = unsafe { System.realloc(pointer, layout, new_size) };
        let (live_pointer, live_size) = if new_pointer.is_null() {
            (pointer, layout.size())
        } else {
            (new_pointer, new_size)
        };
        if !live_pointer.is_null() {
            with_reentrancy_guard(|| {
                let current_registry = registry();
                current_registry
                    .ram_pool
                    .record_alloc(live_pointer as usize, live_size);
                emit_tracy_ram_alloc(current_registry, live_pointer, live_size);
            });
        }
        new_pointer
    }
}

pub fn set_profiler_ready(ready: bool) {
    registry().profiler_ready.store(ready, Ordering::Release);
}

pub fn sync_connected_memory_pools() {
    #[cfg(feature = "tracy")]
    {
        let current_registry = registry();
        if !current_registry.profiler_ready.load(Ordering::Acquire) {
            return;
        }
        let connected = crate::is_connected();
        if connected {
            if !current_registry.was_connected.swap(true, Ordering::AcqRel) {
                with_reentrancy_guard(|| {
                    replay_named_pool(current_registry, &current_registry.vram_pool, false);
                    replay_named_pool(current_registry, &current_registry.vram_block_pool, true);
                });
            }
        } else if current_registry.was_connected.swap(false, Ordering::AcqRel) {
            current_registry
                .vram_pool
                .state
                .lock()
                .sent_to_tracy
                .clear();
            current_registry
                .vram_block_pool
                .state
                .lock()
                .sent_to_tracy
                .clear();
        }
    }
}

pub fn vram_alloc(pointer: usize, size: usize) {
    vram_alloc_categorized(pointer, size, VramCategory::Other);
}

pub fn vram_alloc_categorized(pointer: usize, size: usize, category: VramCategory) {
    with_reentrancy_guard(|| {
        let current_registry = registry();
        current_registry
            .vram_pool
            .record_alloc_categorized(pointer, size, category);
        #[cfg(feature = "tracy")]
        if crate::is_connected() && current_registry.profiler_ready.load(Ordering::Acquire) {
            current_registry
                .vram_pool
                .state
                .lock()
                .sent_to_tracy
                .insert(pointer);
            emit_tracy_named_alloc(current_registry, pointer, size, false);
        }
    });
}

pub fn plot_vram_categories() {
    let snapshots = registry().vram_pool.category_snapshots();
    for (category, snapshot) in snapshots {
        if snapshot.live_bytes > 0 {
            crate::plot_f64(
                category.tracy_plot_name(),
                snapshot.live_bytes as f64 / (1024.0 * 1024.0),
            );
        }
    }
}

pub fn vram_free(pointer: usize) {
    with_reentrancy_guard(|| {
        let current_registry = registry();
        if current_registry.vram_pool.record_free(pointer).is_some() {
            emit_tracy_named_free(current_registry, pointer, false);
        }
    });
}

pub fn vram_block_alloc(pointer: usize, size: usize) {
    with_reentrancy_guard(|| {
        let current_registry = registry();
        current_registry.vram_block_pool.record_alloc(pointer, size);
        #[cfg(feature = "tracy")]
        if crate::is_connected() && current_registry.profiler_ready.load(Ordering::Acquire) {
            current_registry
                .vram_block_pool
                .state
                .lock()
                .sent_to_tracy
                .insert(pointer);
            emit_tracy_named_alloc(current_registry, pointer, size, true);
        }
    });
}

pub fn vram_block_free(pointer: usize) {
    with_reentrancy_guard(|| {
        let current_registry = registry();
        if current_registry
            .vram_block_pool
            .record_free(pointer)
            .is_some()
        {
            emit_tracy_named_free(current_registry, pointer, true);
        }
    });
}

pub fn memory_summary() -> MemorySummary {
    let current_registry = registry();
    MemorySummary {
        ram: current_registry.ram_pool.snapshot(),
        vram: current_registry.vram_pool.snapshot(),
        vram_blocks: current_registry.vram_block_pool.snapshot(),
        vram_by_category: current_registry.vram_pool.category_snapshots(),
    }
}

pub fn untracked_frees_counts() -> (u64, u64, u64) {
    let summary = memory_summary();
    (
        summary.ram.untracked_frees,
        summary.vram.untracked_frees,
        summary.vram_blocks.untracked_frees,
    )
}

pub fn sample_process_memory_bytes() -> Option<(u64, u64)> {
    #[cfg(windows)]
    {
        use core::mem::size_of;
        use windows_sys::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let mut counters: PROCESS_MEMORY_COUNTERS_EX = unsafe { core::mem::zeroed() };
        counters.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let success = unsafe {
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                counters.cb,
            )
        };
        if success != 0 {
            let working_set = counters.WorkingSetSize as u64;
            let private_usage = counters.PrivateUsage as u64;
            crate::plot_f64("RAM/WorkingSetMiB", working_set as f64 / (1024.0 * 1024.0));
            crate::plot_f64("RAM/PrivateMiB", private_usage as f64 / (1024.0 * 1024.0));
            return Some((working_set, private_usage));
        }
        None
    }
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let (working_set, private_usage) = parse_linux_proc_status_memory(&status)?;
        crate::plot_f64("RAM/WorkingSetMiB", working_set as f64 / (1024.0 * 1024.0));
        crate::plot_f64("RAM/PrivateMiB", private_usage as f64 / (1024.0 * 1024.0));
        return Some((working_set, private_usage));
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

#[cfg(any(test, target_os = "linux"))]
fn parse_linux_proc_status_memory(content: &str) -> Option<(u64, u64)> {
    let mut vm_rss_kib = None;
    let mut rss_anon_kib = None;
    let mut vm_data_kib = None;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            vm_rss_kib = rest
                .split_whitespace()
                .next()
                .and_then(|value| value.parse::<u64>().ok());
        } else if let Some(rest) = line.strip_prefix("RssAnon:") {
            rss_anon_kib = rest
                .split_whitespace()
                .next()
                .and_then(|value| value.parse::<u64>().ok());
        } else if let Some(rest) = line.strip_prefix("VmData:") {
            vm_data_kib = rest
                .split_whitespace()
                .next()
                .and_then(|value| value.parse::<u64>().ok());
        }
    }
    let working_set = vm_rss_kib?.saturating_mul(1024);
    let private_usage = rss_anon_kib
        .or(vm_data_kib)
        .unwrap_or(0)
        .saturating_mul(1024);
    Some((working_set, private_usage))
}

fn with_reentrancy_guard(callback: impl FnOnce()) {
    let entered = IN_ALLOCATOR_GUARD.try_with(|flag| {
        if flag.get() {
            false
        } else {
            flag.set(true);
            true
        }
    });
    if matches!(entered, Ok(true)) {
        callback();
        let _ = IN_ALLOCATOR_GUARD.try_with(|flag| flag.set(false));
    }
}

#[cfg(feature = "tracy")]
fn emit_tracy_ram_alloc(current_registry: &MemoryRegistry, pointer: *mut u8, size: usize) {
    if !current_registry.profiler_ready.load(Ordering::Acquire) {
        return;
    }
    unsafe {
        tracy_client::sys::___tracy_emit_memory_alloc(pointer.cast(), size);
    }
}

#[cfg(not(feature = "tracy"))]
fn emit_tracy_ram_alloc(_current_registry: &MemoryRegistry, _pointer: *mut u8, _size: usize) {}

#[cfg(feature = "tracy")]
fn emit_tracy_ram_free(current_registry: &MemoryRegistry, pointer: *mut u8) {
    if !current_registry.profiler_ready.load(Ordering::Acquire) {
        return;
    }
    unsafe {
        tracy_client::sys::___tracy_emit_memory_free(pointer.cast());
    }
}

#[cfg(not(feature = "tracy"))]
fn emit_tracy_ram_free(_current_registry: &MemoryRegistry, _pointer: *mut u8) {}

#[cfg(feature = "tracy")]
fn replay_named_pool(
    current_registry: &MemoryRegistry,
    pool: &MemoryShadowPool,
    is_block_pool: bool,
) {
    let entries: Vec<(usize, usize)> = {
        let mut guard = pool.state.lock();
        let pending: Vec<(usize, usize)> = guard
            .allocations
            .iter()
            .filter(|(pointer, _)| !guard.sent_to_tracy.contains(pointer))
            .map(|(&pointer, &size)| (pointer, size))
            .collect();
        for &(pointer, _) in &pending {
            guard.sent_to_tracy.insert(pointer);
        }
        pending
    };
    for (pointer, size) in entries {
        emit_tracy_named_alloc(current_registry, pointer, size, is_block_pool);
    }
}

#[cfg(feature = "tracy")]
fn emit_tracy_named_alloc(
    current_registry: &MemoryRegistry,
    pointer: usize,
    size: usize,
    is_block_pool: bool,
) {
    if !current_registry.profiler_ready.load(Ordering::Acquire) {
        return;
    }
    let pool_name = if is_block_pool {
        TRACY_POOL_VRAM_BLOCKS
    } else {
        TRACY_POOL_VRAM
    };
    unsafe {
        tracy_client::sys::___tracy_emit_memory_alloc_named(
            pointer as *const core::ffi::c_void,
            size,
            pool_name.as_ptr().cast(),
        );
    }
}

#[cfg(feature = "tracy")]
fn emit_tracy_named_free(current_registry: &MemoryRegistry, pointer: usize, is_block_pool: bool) {
    if !current_registry.profiler_ready.load(Ordering::Acquire) {
        return;
    }
    let pool_name = if is_block_pool {
        TRACY_POOL_VRAM_BLOCKS
    } else {
        TRACY_POOL_VRAM
    };
    unsafe {
        tracy_client::sys::___tracy_emit_memory_free_named(
            pointer as *const core::ffi::c_void,
            pool_name.as_ptr().cast(),
        );
    }
}

#[cfg(not(feature = "tracy"))]
fn emit_tracy_named_free(
    _current_registry: &MemoryRegistry,
    _pointer: usize,
    _is_block_pool: bool,
) {
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    const STRESS_THREAD_COUNT: usize = 4;
    const STRESS_ITERATIONS_PER_THREAD: usize = 1000;

    #[test]
    fn test_tracing_memory_prestartup_lifecycle() {
        let pool = MemoryShadowPool::new();
        pool.record_alloc(0x1000, 128);
        assert_eq!(pool.snapshot().live_bytes, 128);
        assert_eq!(pool.snapshot().live_count, 1);

        pool.record_alloc(0x2000, 256);
        assert_eq!(pool.snapshot().live_bytes, 384);
        assert_eq!(pool.snapshot().live_count, 2);

        assert_eq!(pool.record_free(0x1000), Some(128));
        pool.record_alloc(0x3000, 512);
        assert_eq!(pool.snapshot().live_bytes, 768);
        assert_eq!(pool.snapshot().live_count, 2);

        assert_eq!(pool.record_free(0x2000), Some(256));
        assert_eq!(pool.snapshot().live_bytes, 512);
        assert_eq!(pool.snapshot().live_count, 1);

        assert_eq!(pool.record_free(0x3000), Some(512));
        let final_snapshot = pool.snapshot();
        assert_eq!(final_snapshot.live_bytes, 0);
        assert_eq!(final_snapshot.live_count, 0);
        assert_eq!(final_snapshot.untracked_frees, 0);
    }

    #[test]
    fn test_tracing_memory_unmatched_free() {
        let pool = MemoryShadowPool::new();
        assert_eq!(pool.record_free(0xDEAD_BEEF), None);
        let snapshot = pool.snapshot();
        assert_eq!(snapshot.untracked_frees, 1);
        assert_eq!(snapshot.live_bytes, 0);
        assert_eq!(snapshot.live_count, 0);
    }

    #[test]
    fn test_tracing_memory_concurrent_realloc_has_no_untracked_frees() {
        let handles: Vec<_> = (0..STRESS_THREAD_COUNT * 2)
            .map(|_| {
                thread::spawn(|| {
                    let allocator = TracingGlobalAllocator::new();
                    for iteration in 0..STRESS_ITERATIONS_PER_THREAD * 50 {
                        let mut size = 64 + iteration % 64;
                        let alignment = 16;
                        unsafe {
                            let mut layout =
                                Layout::from_size_align(size, alignment).expect("layout valido");
                            let mut pointer = allocator.alloc(layout);
                            for _ in 0..4 {
                                size *= 2;
                                pointer = allocator.realloc(pointer, layout, size);
                                layout = Layout::from_size_align(size, alignment)
                                    .expect("layout valido");
                            }
                            allocator.dealloc(pointer, layout);
                        }
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().expect("worker thread must finish cleanly");
        }
        assert_eq!(untracked_frees_counts().0, 0);
    }

    #[test]
    fn parse_linux_proc_status_memory_reads_rss_and_anon() {
        let sample = "Name:\tvox\nVmRSS:\t   123456 kB\nRssAnon:\t    65432 kB\nVmData:\t   99999 kB\n";
        assert_eq!(
            parse_linux_proc_status_memory(sample),
            Some((123_456 * 1024, 65_432 * 1024))
        );
        let fallback = "VmRSS:\t2048 kB\nVmData:\t1024 kB\n";
        assert_eq!(
            parse_linux_proc_status_memory(fallback),
            Some((2048 * 1024, 1024 * 1024))
        );
        assert_eq!(parse_linux_proc_status_memory("Name:\tvox\n"), None);
    }

    #[test]
    fn test_tracing_memory_concurrent_stress() {
        let pool = Arc::new(MemoryShadowPool::new());
        let mut handles = Vec::with_capacity(STRESS_THREAD_COUNT);
        for worker_index in 0..STRESS_THREAD_COUNT {
            let shared_pool = Arc::clone(&pool);
            handles.push(thread::spawn(move || {
                let base_address = (worker_index + 1) * 0x10_0000;
                for iteration in 0..STRESS_ITERATIONS_PER_THREAD {
                    let pointer = base_address + iteration * 64;
                    shared_pool.record_alloc(pointer, 64 + (iteration % 128));
                    let freed = shared_pool.record_free(pointer);
                    assert!(freed.is_some());
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker thread must finish cleanly");
        }
        let snapshot = pool.snapshot();
        assert_eq!(snapshot.live_bytes, 0);
        assert_eq!(snapshot.live_count, 0);
        assert_eq!(snapshot.untracked_frees, 0);
        assert_eq!(snapshot.tracked_entries, 0);
    }

    #[test]
    fn test_vram_and_block_pool_parity() {
        let pointer_vram = 0x7000_0001usize;
        let pointer_block = 0x8000_0001usize;
        vram_alloc(pointer_vram, 4096);
        vram_block_alloc(pointer_block, 1_048_576);
        vram_free(pointer_vram);
        vram_block_free(pointer_block);
        let (_, vram_untracked, block_untracked) = untracked_frees_counts();
        assert_eq!(vram_untracked, 0);
        assert_eq!(block_untracked, 0);
    }

    #[test]
    fn test_vram_category_tracking_and_overwrite() {
        let pool = MemoryShadowPool::new();
        pool.record_alloc_categorized(0x100, 1024, VramCategory::ChunksFull);
        pool.record_alloc_categorized(0x200, 2048, VramCategory::RayTracing);
        pool.record_alloc_categorized(0x100, 4096, VramCategory::Fluids);
        let categories = pool.category_snapshots();
        assert_eq!(categories[VramCategory::ChunksFull as usize].1.live_bytes, 0);
        assert_eq!(categories[VramCategory::RayTracing as usize].1.live_bytes, 2048);
        assert_eq!(categories[VramCategory::Fluids as usize].1.live_bytes, 4096);
        assert_eq!(pool.snapshot().live_bytes, 6144);
        assert_eq!(pool.record_free(0x100), Some(4096));
        assert_eq!(pool.record_free(0x200), Some(2048));
        assert_eq!(pool.snapshot().live_bytes, 0);
        assert_eq!(pool.snapshot().untracked_frees, 0);
    }
}
