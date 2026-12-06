use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use ash::vk;
use tracing::{info, warn};

use crate::vulkan::GpuContext;

pub const TELEMETRY_GFX_QUERY_COUNT: u32 = 16;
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
    last_times_us: [f64; TELEMETRY_OPERATION_COUNT],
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

        let mut telemetry = Self {
            enabled: true,
            times_available,
            timestamp_period_ns,
            gfx_pools,
            gfx_slot_submitted: vec![false; frames_in_flight as usize],
            last_times_us: [0.0; TELEMETRY_OPERATION_COUNT],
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
            "VS-05: telemetria {}",
            if self.enabled { "ATIVADA" } else { "DESATIVADA" }
        );
    }

    pub fn last_frame_total_ms(&self) -> Option<f64> {
        if !self.enabled || !self.times_available {
            return None;
        }
        Some(self.last_times_us[TelemetryOperation::FrameTotal as usize] / 1000.0)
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
        &self,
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
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    pool,
                    query_index,
                );
            }
        }
    }

    pub fn timestamp_end(
        &self,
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
        if !self.gfx_slot_submitted.get(frame_index).copied().unwrap_or(false) {
            return;
        }
        let Some(&pool) = self.gfx_pools.get(frame_index) else {
            return;
        };
        let mappings = [
            (TelemetryOperation::FrameTotal, 0u32),
            (TelemetryOperation::ApplyEdits, 2u32),
            (TelemetryOperation::BuildWorkQueue, 4u32),
            (TelemetryOperation::FinalizeWorkQueue, 6u32),
            (TelemetryOperation::MeshDraw, 8u32),
        ];
        for (operation, first_query) in mappings {
            let mut values = [[0u64; 2]; 2];
            let result = unsafe {
                gpu.device.get_query_pool_results(
                    pool,
                    first_query,
                    &mut values,
                    vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WITH_AVAILABILITY,
                )
            };
            if result.is_ok()
                && values[0][1] != 0
                && values[1][1] != 0
                && values[1][0] > values[0][0]
            {
                self.last_times_us[operation as usize] =
                    ((values[1][0] - values[0][0]) as f64) * self.timestamp_period_ns / 1000.0;
            }
        }
    }

    pub fn service(&mut self, gpu: &GpuContext, tick: u64) {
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
        );
        if let Some(file) = self.csv_file.as_mut() {
            let _ = file.write_all(line.as_bytes());
        }
    }

    pub fn snapshot(&mut self, gpu: &GpuContext, tick: u64) {
        if !self.enabled {
            return;
        }
        self.collect_vram(gpu);
        let timestamp = timestamp_string();
        let json = format_snapshot_json(
            &timestamp,
            tick,
            self.times_available,
            &self.last_times_us,
            &self.heaps[..self.heap_count],
        );
        let _ = fs::create_dir_all(&self.telemetry_dir);
        let path = self
            .telemetry_dir
            .join(format!("telemetry_{}_snapshot.json", timestamp));
        match File::create(&path).and_then(|mut file| file.write_all(json.as_bytes())) {
            Ok(()) => info!("VS-05: snapshot de telemetria em {}", path.display()),
            Err(err) => warn!(
                "VS-05: nao foi possivel salvar snapshot em {}: {}",
                path.display(),
                err
            ),
        }
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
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
            for (heap_index, budget) in budgets.iter().take(self.heap_count).enumerate() {
                self.heaps[heap_index] = TelemetryHeapSample {
                    used_bytes: budget.usage,
                    budget_bytes: budget.budget,
                    block_bytes: budget.statistics.blockBytes,
                    allocation_bytes: budget.statistics.allocationBytes,
                    block_count: budget.statistics.blockCount,
                    allocation_count: budget.statistics.allocationCount,
                };
            }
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
                info!("VS-05: serie temporal de telemetria em {}", path.display());
            }
            Err(err) => {
                warn!(
                    "VS-05: nao foi possivel abrir CSV de telemetria em {}: {}",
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
    header.push('\n');
    header
}

fn format_csv_row(
    timestamp_ms: i64,
    tick: u64,
    times_us: &[f64; TELEMETRY_OPERATION_COUNT],
    heaps: &[TelemetryHeapSample],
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
    row.push('\n');
    row
}

fn format_snapshot_json(
    timestamp: &str,
    tick: u64,
    times_available: bool,
    times_us: &[f64; TELEMETRY_OPERATION_COUNT],
    heaps: &[TelemetryHeapSample],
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
        let comma = if heap_index + 1 < heaps.len() { "," } else { "" };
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
    out.push_str("  \"vma_detailed_map\": {}\n");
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
        let heaps = [TelemetryHeapSample {
            used_bytes: 10 * 1_048_576,
            budget_bytes: 100 * 1_048_576,
            block_bytes: 16 * 1_048_576,
            allocation_bytes: 10 * 1_048_576,
            block_count: 1,
            allocation_count: 4,
        }];
        let json = format_snapshot_json("12345", 42, true, &[1.0; 7], &heaps);
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("json valido");
        assert!(parsed.get("times_us").is_some());
        assert_eq!(parsed["heaps"].as_array().unwrap().len(), 1);
    }
}
