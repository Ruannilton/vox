use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use ash::vk;
use tracing::{info, warn};
use vox_framegraph::TransientMemoryReport;
use vox_tracy::{TracyGpuContext, TracyGpuSpan, upload_monotonic_gpu_spans};

use crate::gpu_perf_counters::GpuPerfCounters;
use crate::vulkan::GpuContext;

pub const TELEMETRY_GFX_QUERY_COUNT: u32 = 128;
const TELEMETRY_CSV_INTERVAL_MS: f64 = 500.0;
const TELEMETRY_OPERATION_COUNT: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TelemetryOperation {
    Generate = 0,
    Pack = 1,
    ApplyEdits = 2,
    BuildWorkQueue = 3,
    FinalizeWorkQueue = 4,
    MeshDraw = 5,
    FrameTotal = 6,
}

impl TelemetryOperation {
    const ALL: [Self; TELEMETRY_OPERATION_COUNT] = [
        Self::Generate,
        Self::Pack,
        Self::ApplyEdits,
        Self::BuildWorkQueue,
        Self::FinalizeWorkQueue,
        Self::MeshDraw,
        Self::FrameTotal,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Generate => "Generate",
            Self::Pack => "Pack",
            Self::ApplyEdits => "ApplyEdits",
            Self::BuildWorkQueue => "BuildWorkQueue",
            Self::FinalizeWorkQueue => "FinalizeWorkQueue",
            Self::MeshDraw => "MeshDraw",
            Self::FrameTotal => "FrameTotal",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TelemetryHeapSample {
    pub used_bytes: u64,
    pub budget_bytes: u64,
    pub block_bytes: u64,
    pub allocation_bytes: u64,
    pub block_count: u32,
    pub allocation_count: u32,
}

pub struct Telemetry {
    pub enabled: bool,
    pub times_available: bool,
    timestamp_period_ns: f64,
    pub gfx_pools: Vec<vk::QueryPool>,
    gfx_slot_submitted: Vec<bool>,
    tracy_gpu: Option<TracyGpuContext>,
    pending_gpu_spans: Vec<Vec<(u32, u32, &'static str, TracyGpuSpan)>>,
    perf_counters: GpuPerfCounters,
    last_times_us: [f64; TELEMETRY_OPERATION_COUNT],
    last_pass_times_us: BTreeMap<&'static str, f64>,
    last_transient_report: Option<TransientMemoryReport>,
    heap_count: usize,
    heaps: [TelemetryHeapSample; vk::MAX_MEMORY_HEAPS],
    telemetry_dir: PathBuf,
    csv_file: Option<File>,
    session_start: Instant,
    last_csv_instant: Instant,
}

impl Telemetry {
    pub fn create(
        gpu: &GpuContext,
        frames_in_flight: u32,
        telemetry_dir: PathBuf,
        enable_hardware_counters: bool,
    ) -> ash::prelude::VkResult<Self> {
        let now = Instant::now();
        let memory_properties = unsafe {
            gpu.instance
                .get_physical_device_memory_properties(gpu.physical_device)
        };
        let heap_count = (memory_properties.memory_heap_count as usize).min(vk::MAX_MEMORY_HEAPS);

        let device_properties = unsafe {
            gpu.instance
                .get_physical_device_properties(gpu.physical_device)
        };
        let timestamp_period_ns = device_properties.limits.timestamp_period as f64;
        let queue_families = unsafe {
            gpu.instance
                .get_physical_device_queue_family_properties(gpu.physical_device)
        };
        let graphics_bits =
            queue_families[gpu.queues.graphics.family_index as usize].timestamp_valid_bits;
        let times_available = timestamp_period_ns > 0.0
            && device_properties.limits.timestamp_compute_and_graphics == vk::TRUE
            && graphics_bits > 0;

        let mut gfx_pools = Vec::with_capacity(frames_in_flight as usize);
        if times_available {
            let pool_info = vk::QueryPoolCreateInfo::default()
                .query_type(vk::QueryType::TIMESTAMP)
                .query_count(TELEMETRY_GFX_QUERY_COUNT);
            for _ in 0..frames_in_flight {
                let pool = unsafe { gpu.device.create_query_pool(&pool_info, None)? };
                gfx_pools.push(pool);
            }
        }

        let tracy_gpu = if times_available {
            let initial_ts = gpu.sample_initial_gpu_timestamp().unwrap_or(0);
            Some(TracyGpuContext::new_vulkan(
                "VulkanGraphics",
                initial_ts,
                timestamp_period_ns as f32,
            ))
        } else {
            None
        };
        let mut pending_gpu_spans = Vec::with_capacity(frames_in_flight as usize);
        for _ in 0..frames_in_flight {
            pending_gpu_spans.push(Vec::with_capacity(32));
        }

        let perf_counters = GpuPerfCounters::create(gpu, enable_hardware_counters);

        let mut telemetry = Self {
            enabled: true,
            times_available,
            timestamp_period_ns,
            gfx_pools,
            gfx_slot_submitted: vec![false; frames_in_flight as usize],
            tracy_gpu,
            pending_gpu_spans,
            perf_counters,
            last_times_us: [0.0; TELEMETRY_OPERATION_COUNT],
            last_pass_times_us: BTreeMap::new(),
            last_transient_report: None,
            heap_count,
            heaps: [TelemetryHeapSample::default(); vk::MAX_MEMORY_HEAPS],
            telemetry_dir,
            csv_file: None,
            session_start: now,
            last_csv_instant: now,
        };
        telemetry.open_csv();
        Ok(telemetry)
    }

    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
        info!(
            "Telemetria {}",
            if self.enabled {
                "ATIVADA"
            } else {
                "DESATIVADA"
            }
        );
    }

    pub fn set_compute_times_us(&mut self, generate_us: f64, pack_us: f64) {
        if generate_us > 0.0 {
            self.last_times_us[TelemetryOperation::Generate as usize] = generate_us;
        }
        if pack_us > 0.0 {
            self.last_times_us[TelemetryOperation::Pack as usize] = pack_us;
        }
    }

    pub fn last_frame_total_ms(&self) -> Option<f64> {
        if !self.enabled || !self.times_available {
            return None;
        }
        Some(self.last_times_us[TelemetryOperation::FrameTotal as usize] / 1000.0)
    }

    pub fn last_pass_times_us(&self) -> &BTreeMap<&'static str, f64> {
        &self.last_pass_times_us
    }

    pub fn set_transient_memory_report(&mut self, report: TransientMemoryReport) {
        self.last_transient_report = Some(report);
    }

    pub fn last_transient_report(&self) -> Option<&TransientMemoryReport> {
        self.last_transient_report.as_ref()
    }

    pub fn reset_pool(
        &self,
        device: &ash::Device,
        command_buffer: vk::CommandBuffer,
        frame_index: usize,
    ) {
        if !self.enabled || !self.times_available {
            return;
        }
        if let Some(&pool) = self.gfx_pools.get(frame_index) {
            unsafe {
                device.cmd_reset_query_pool(command_buffer, pool, 0, TELEMETRY_GFX_QUERY_COUNT);
            }
        }
    }

    pub fn timestamp_begin(
        &mut self,
        device: &ash::Device,
        command_buffer: vk::CommandBuffer,
        frame_index: usize,
        query_index: u32,
        end_query_index: u32,
        label: &'static str,
    ) {
        if !self.enabled || !self.times_available {
            return;
        }
        if let Some(&pool) = self.gfx_pools.get(frame_index) {
            unsafe {
                device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::BOTTOM_OF_PIPE,
                    pool,
                    query_index,
                );
            }
            if let Some(frame_spans) = self.pending_gpu_spans.get_mut(frame_index) {
                let span = self
                    .tracy_gpu
                    .as_ref()
                    .map(|tracy_gpu| tracy_gpu.begin_span(label))
                    .unwrap_or_else(TracyGpuSpan::empty);
                frame_spans.push((query_index, end_query_index, label, span));
            }
        }
    }

    pub fn timestamp_end(
        &mut self,
        device: &ash::Device,
        command_buffer: vk::CommandBuffer,
        frame_index: usize,
        query_index: u32,
    ) {
        if !self.enabled || !self.times_available {
            return;
        }
        if let Some(&pool) = self.gfx_pools.get(frame_index) {
            unsafe {
                device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::BOTTOM_OF_PIPE,
                    pool,
                    query_index,
                );
            }
            if let Some(frame_spans) = self.pending_gpu_spans.get_mut(frame_index) {
                for (_, end_query, _, span) in frame_spans.iter_mut().rev() {
                    if *end_query == query_index {
                        span.end_zone();
                        break;
                    }
                }
            }
        }
    }

    pub fn mark_graphics_submitted(&mut self, frame_index: usize) {
        if let Some(slot) = self.gfx_slot_submitted.get_mut(frame_index) {
            *slot = true;
        }
    }

    pub fn collect_graphics(&mut self, gpu: &GpuContext, frame_index: usize) {
        if !self.enabled || !self.times_available {
            return;
        }
        if !self
            .gfx_slot_submitted
            .get(frame_index)
            .copied()
            .unwrap_or(false)
        {
            return;
        }
        let Some(&pool) = self.gfx_pools.get(frame_index) else {
            return;
        };
        let mut raw_values = [[0u64; 2]; TELEMETRY_GFX_QUERY_COUNT as usize];
        let query_res = unsafe {
            gpu.device.get_query_pool_results(
                pool,
                0,
                &mut raw_values,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WITH_AVAILABILITY,
            )
        };
        let query_ok = matches!(query_res, Ok(()) | Err(vk::Result::NOT_READY));
        if query_ok {
            let mappings = [
                (TelemetryOperation::FrameTotal, 0u32),
                (TelemetryOperation::ApplyEdits, 2u32),
                (TelemetryOperation::BuildWorkQueue, 4u32),
                (TelemetryOperation::FinalizeWorkQueue, 6u32),
                (TelemetryOperation::MeshDraw, 8u32),
            ];
            for (operation, first_query) in mappings {
                let start = raw_values[first_query as usize];
                let end = raw_values[(first_query + 1) as usize];
                if start[1] != 0 && end[1] != 0 && end[0] > start[0] {
                    self.last_times_us[operation as usize] =
                        ((end[0] - start[0]) as f64) * self.timestamp_period_ns / 1000.0;
                }
            }
        }

        if let Some(frame_spans) = self.pending_gpu_spans.get_mut(frame_index) {
            let drained: Vec<(u32, u32, &'static str, TracyGpuSpan)> = std::mem::take(frame_spans);
            if query_ok && !drained.is_empty() {
                let mut completed = Vec::with_capacity(drained.len());
                let mut latest_ts: Option<i64> = None;
                for (start_query, end_query, label, span) in drained {
                    let start = raw_values[start_query as usize];
                    let end = raw_values[end_query as usize];
                    if start[1] != 0 && end[1] != 0 && end[0] >= start[0] {
                        let start_ts = start[0] as i64;
                        let end_ts = end[0] as i64;
                        let duration_us =
                            ((end[0] - start[0]) as f64) * self.timestamp_period_ns / 1000.0;
                        self.last_pass_times_us.insert(label, duration_us);
                        latest_ts = Some(latest_ts.map_or(end_ts, |prev| prev.max(end_ts)));
                        completed.push((span, start_ts, end_ts));
                    }
                }
                if !completed.is_empty() {
                    upload_monotonic_gpu_spans(&completed);
                }
                if let (Some(tracy_gpu), Some(ts)) = (self.tracy_gpu.as_ref(), latest_ts) {
                    tracy_gpu.sync_gpu_time(ts);
                }
            }
        }
    }

    pub fn service(
        &mut self,
        gpu: &GpuContext,
        tick: u64,
        empty_chunks_active: u32,
        slots_saved_total: u64,
    ) {
        if !self.enabled || self.csv_file.is_none() {
            return;
        }
        if self.last_csv_instant.elapsed().as_secs_f64() * 1000.0 < TELEMETRY_CSV_INTERVAL_MS {
            return;
        }
        self.last_csv_instant = Instant::now();
        self.collect_vram(gpu);
        let elapsed_ms = self.session_start.elapsed().as_millis() as i64;
        let line = format_csv_row(
            elapsed_ms,
            tick,
            &self.last_times_us,
            &self.heaps[..self.heap_count],
            empty_chunks_active,
            slots_saved_total,
        );
        if let Some(file) = self.csv_file.as_mut() {
            let _ = file.write_all(line.as_bytes());
        }
    }

    pub fn snapshot(
        &mut self,
        gpu: &GpuContext,
        tick: u64,
        empty_chunks_active: u32,
        slots_saved_total: u64,
    ) {
        if !self.enabled {
            return;
        }
        self.collect_vram(gpu);
        let timestamp = timestamp_string();
        let vma_detailed_json = collect_vma_detailed_json(gpu, self.heap_count);
        let json = format_snapshot_json(
            &timestamp,
            tick,
            self.times_available,
            &self.last_times_us,
            &self.heaps[..self.heap_count],
            empty_chunks_active,
            slots_saved_total,
            &self.perf_counters.summary_json(),
            &vma_detailed_json,
        );
        let _ = fs::create_dir_all(&self.telemetry_dir);
        let path = self
            .telemetry_dir
            .join(format!("telemetry_{}_snapshot.json", timestamp));
        match File::create(&path).and_then(|mut file| file.write_all(json.as_bytes())) {
            Ok(()) => info!("Snapshot de telemetria em {}", path.display()),
            Err(err) => warn!(
                "Nao foi possivel salvar snapshot em {}: {}",
                path.display(),
                err
            ),
        }
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        self.perf_counters.destroy();
        for pool in self.gfx_pools.drain(..) {
            if pool != vk::QueryPool::null() {
                unsafe { gpu.device.destroy_query_pool(pool, None) };
            }
        }
        self.csv_file = None;
    }

    fn collect_vram(&mut self, gpu: &GpuContext) {
        let allocator_guard = gpu.allocator.lock();
        let Some(allocator) = allocator_guard.as_ref() else {
            return;
        };
        if let Ok(budgets) = allocator.get_heap_budgets() {
            let mut total_alloc_bytes = 0u64;
            let mut total_block_bytes = 0u64;
            for (heap_index, budget) in budgets.iter().take(self.heap_count).enumerate() {
                self.heaps[heap_index] = TelemetryHeapSample {
                    used_bytes: budget.usage,
                    budget_bytes: budget.budget,
                    block_bytes: budget.statistics.blockBytes,
                    allocation_bytes: budget.statistics.allocationBytes,
                    block_count: budget.statistics.blockCount,
                    allocation_count: budget.statistics.allocationCount,
                };
                total_alloc_bytes =
                    total_alloc_bytes.saturating_add(budget.statistics.allocationBytes);
                total_block_bytes = total_block_bytes.saturating_add(budget.statistics.blockBytes);
            }
            let tracked = vox_tracy::memory_summary().vram.live_bytes;
            vox_tracy::plot_f64("VRAM/TrackedMiB", (tracked as f64) / 1_048_576.0);
            vox_tracy::plot_f64(
                "VRAM/VmaAllocatedMiB",
                (total_alloc_bytes as f64) / 1_048_576.0,
            );
            vox_tracy::plot_f64(
                "VRAM/VmaBlocksMiB",
                (total_block_bytes as f64) / 1_048_576.0,
            );
            if self.heap_count > 0 {
                vox_tracy::plot_f64(
                    "VRAM/Heap0UsedMiB",
                    (self.heaps[0].used_bytes as f64) / 1_048_576.0,
                );
                vox_tracy::plot_f64(
                    "VRAM/Heap0BudgetMiB",
                    (self.heaps[0].budget_bytes as f64) / 1_048_576.0,
                );
            }
            vox_tracy::plot_vram_categories();
            let _ = vox_tracy::sample_process_memory_bytes();
        }
    }

    fn open_csv(&mut self) {
        let _ = fs::create_dir_all(&self.telemetry_dir);
        let path = self
            .telemetry_dir
            .join(format!("telemetry_{}.csv", timestamp_string()));
        match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(mut file) => {
                let header = format_csv_header(self.heap_count);
                let _ = file.write_all(header.as_bytes());
                self.csv_file = Some(file);
                info!("Serie temporal de telemetria em {}", path.display());
            }
            Err(err) => {
                warn!(
                    "Nao foi possivel abrir CSV de telemetria em {}: {}",
                    path.display(),
                    err
                );
            }
        }
    }
}

fn format_csv_header(heap_count: usize) -> String {
    let mut header = String::from(
        "timestamp_ms,tick,generate_us,pack_us,apply_edits_us,build_work_queue_us,finalize_work_queue_us,mesh_draw_us,frame_total_us",
    );
    for heap_index in 0..heap_count {
        header.push_str(&format!(
            ",heap{}_used_mib,heap{}_budget_mib",
            heap_index, heap_index
        ));
    }
    header.push_str(",empty_chunks_active,slots_saved_total\n");
    header
}

fn format_csv_row(
    timestamp_ms: i64,
    tick: u64,
    times_us: &[f64; TELEMETRY_OPERATION_COUNT],
    heaps: &[TelemetryHeapSample],
    empty_chunks_active: u32,
    slots_saved_total: u64,
) -> String {
    let mut row = format!("{},{}", timestamp_ms, tick);
    for &time_us in times_us {
        row.push_str(&format!(",{:.2}", time_us));
    }
    for sample in heaps {
        row.push_str(&format!(
            ",{:.1},{:.1}",
            (sample.used_bytes as f64) / 1_048_576.0,
            (sample.budget_bytes as f64) / 1_048_576.0
        ));
    }
    row.push_str(&format!(",{},{}\n", empty_chunks_active, slots_saved_total));
    row
}

fn collect_vma_detailed_json(gpu: &GpuContext, heap_count: usize) -> String {
    let allocator_guard = gpu.allocator.lock();
    let Some(allocator) = allocator_guard.as_ref() else {
        return "{}".to_owned();
    };
    let Ok(stats) = allocator.calculate_statistics() else {
        return "{}".to_owned();
    };
    let total = &stats.total;
    let total_frag = if total.statistics.blockBytes > 0 {
        total.statistics.blockBytes.saturating_sub(total.statistics.allocationBytes) as f64
            / total.statistics.blockBytes as f64
    } else {
        0.0
    };
    let mut heaps_json = String::from("[");
    for heap_index in 0..heap_count.min(stats.memoryHeap.len()) {
        if heap_index > 0 {
            heaps_json.push_str(", ");
        }
        let heap = &stats.memoryHeap[heap_index];
        heaps_json.push_str(&format!(
            "{{\"heap\": {}, \"blocks\": {}, \"allocations\": {}, \"block_bytes\": {}, \"allocation_bytes\": {}, \"unused_ranges\": {}, \"unused_range_max_bytes\": {}}}",
            heap_index,
            heap.statistics.blockCount,
            heap.statistics.allocationCount,
            heap.statistics.blockBytes,
            heap.statistics.allocationBytes,
            heap.unusedRangeCount,
            heap.unusedRangeSizeMax,
        ));
    }
    heaps_json.push(']');
    format!(
        "{{\"blocks\": {}, \"allocations\": {}, \"block_bytes\": {}, \"allocation_bytes\": {}, \"unused_ranges\": {}, \"fragmentation_ratio\": {:.4}, \"heaps\": {}}}",
        total.statistics.blockCount,
        total.statistics.allocationCount,
        total.statistics.blockBytes,
        total.statistics.allocationBytes,
        total.unusedRangeCount,
        total_frag,
        heaps_json,
    )
}

#[allow(clippy::too_many_arguments)]
fn format_snapshot_json(
    timestamp: &str,
    tick: u64,
    times_available: bool,
    times_us: &[f64; TELEMETRY_OPERATION_COUNT],
    heaps: &[TelemetryHeapSample],
    empty_chunks_active: u32,
    slots_saved_total: u64,
    hardware_counters_json: &str,
    vma_detailed_json: &str,
) -> String {
    let mut out = String::from("{\n");
    out.push_str(&format!("  \"captured_at\": \"{}\",\n", timestamp));
    out.push_str(&format!("  \"tick\": {},\n", tick));
    out.push_str(&format!("  \"times_available\": {},\n", times_available));
    out.push_str("  \"times_us\": {");
    for (index, operation) in TelemetryOperation::ALL.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!(
            "\"{}\": {:.2}",
            operation.name(),
            times_us[*operation as usize]
        ));
    }
    out.push_str("},\n");
    out.push_str("  \"heaps\": [\n");
    for (heap_index, sample) in heaps.iter().enumerate() {
        let comma = if heap_index + 1 < heaps.len() {
            ","
        } else {
            ""
        };
        out.push_str(&format!(
            "    {{\"heap\": {}, \"used_mib\": {:.1}, \"budget_mib\": {:.1}, \"block_mib\": {:.1}, \"allocation_mib\": {:.1}, \"blocks\": {}, \"allocations\": {}}}{}\n",
            heap_index,
            (sample.used_bytes as f64) / 1_048_576.0,
            (sample.budget_bytes as f64) / 1_048_576.0,
            (sample.block_bytes as f64) / 1_048_576.0,
            (sample.allocation_bytes as f64) / 1_048_576.0,
            sample.block_count,
            sample.allocation_count,
            comma
        ));
    }
    out.push_str("  ],\n");
    out.push_str(&format!(
        "  \"empty_chunks_active\": {},\n",
        empty_chunks_active
    ));
    out.push_str(&format!(
        "  \"slots_saved_total\": {},\n",
        slots_saved_total
    ));
    out.push_str(&format!(
        "  \"hardware_counters\": {},\n",
        hardware_counters_json
    ));
    let memory = vox_tracy::memory_summary();
    out.push_str("  \"vram_by_category\": {");
    for (index, (category, snapshot)) in memory.vram_by_category.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!(
            "\"{}\": {{\"live_bytes\": {}, \"live_count\": {}}}",
            category.name(),
            snapshot.live_bytes,
            snapshot.live_count
        ));
    }
    out.push_str("},\n");
    out.push_str(&format!("  \"vma_detailed_map\": {}\n", vma_detailed_json));
    out.push_str("}\n");
    out
}

fn timestamp_string() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format!("{}", seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_csv_and_json_format() {
        let header = format_csv_header(2);
        assert!(header.starts_with("timestamp_ms,tick,generate_us,pack_us"));
        assert!(header.contains("heap0_used_mib,heap0_budget_mib"));
        assert!(header.ends_with(",empty_chunks_active,slots_saved_total\n"));
        let heaps = [TelemetryHeapSample {
            used_bytes: 10 * 1_048_576,
            budget_bytes: 100 * 1_048_576,
            block_bytes: 16 * 1_048_576,
            allocation_bytes: 10 * 1_048_576,
            block_count: 1,
            allocation_count: 4,
        }];
        let row = format_csv_row(100, 42, &[1.0; 7], &heaps, 12, 345);
        assert!(row.ends_with(",12,345\n"));
        let json = format_snapshot_json(
            "12345",
            42,
            true,
            &[1.0; 7],
            &heaps,
            12,
            345,
            "{\"enabled\": false, \"available\": false, \"lock_acquired\": false, \"counter_count\": 0}",
            "{}",
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("json valido");
        assert!(parsed.get("times_us").is_some());
        assert_eq!(parsed["heaps"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["empty_chunks_active"], 12);
        assert_eq!(parsed["slots_saved_total"], 345);
    }
}
