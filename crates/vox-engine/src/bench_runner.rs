use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

use serde_json::{Map, Value, json};
use vox_framegraph::TransientMemoryReport;
use vox_tracy::{memory_summary, untracked_frees_counts};

#[derive(Clone, Debug)]
struct DistributionStats {
    count: usize,
    total: f64,
    mean: f64,
    median: f64,
    min: f64,
    p75: f64,
    p90: f64,
    p95: f64,
    p99: f64,
    p99_9: f64,
    max: f64,
}

pub struct BenchRunner {
    output_path: PathBuf,
    graphics_card: String,
    engine_version: String,
    width: u32,
    height: u32,
    warmup_target: u32,
    warmup_remaining: u32,
    target_frames: u32,
    current_phase: String,
    frame_cpu_ms: Vec<f64>,
    frame_gpu_ms: Vec<f64>,
    phase_frames_ms: BTreeMap<String, Vec<f64>>,
    pass_samples_ms: BTreeMap<String, Vec<f64>>,
    peak_vram_bytes: u64,
    peak_ram_bytes: u64,
}

impl BenchRunner {
    pub fn new(
        output_path: PathBuf,
        graphics_card: String,
        engine_version: String,
        width: u32,
        height: u32,
        warmup_frames: u32,
        target_frames: u32,
    ) -> Self {
        Self {
            output_path,
            graphics_card,
            engine_version,
            width,
            height,
            warmup_target: warmup_frames,
            warmup_remaining: warmup_frames,
            target_frames: target_frames.max(1),
            current_phase: "default".to_owned(),
            frame_cpu_ms: Vec::with_capacity(target_frames as usize),
            frame_gpu_ms: Vec::with_capacity(target_frames as usize),
            phase_frames_ms: BTreeMap::new(),
            pass_samples_ms: BTreeMap::new(),
            peak_vram_bytes: 0,
            peak_ram_bytes: 0,
        }
    }

    pub fn set_phase(&mut self, name: &str) {
        if !name.is_empty() {
            self.current_phase = name.to_owned();
        }
    }

    pub fn observe(
        &mut self,
        cpu_ms: f64,
        gpu_ms: Option<f64>,
        pass_times_us: &BTreeMap<&'static str, f64>,
    ) {
        if self.warmup_remaining > 0 {
            self.warmup_remaining -= 1;
            return;
        }
        if self.is_finished() {
            return;
        }
        let sample_cpu = cpu_ms.max(0.0);
        self.frame_cpu_ms.push(sample_cpu);
        let frame_metric_ms = gpu_ms.filter(|value| value.is_finite() && *value > 0.0);
        if let Some(gpu_value) = frame_metric_ms {
            self.frame_gpu_ms.push(gpu_value);
        }
        self.phase_frames_ms
            .entry(self.current_phase.clone())
            .or_default()
            .push(frame_metric_ms.unwrap_or(sample_cpu));

        for (&pass_name, &time_us) in pass_times_us {
            if time_us.is_finite() && time_us > 0.0 {
                self.pass_samples_ms
                    .entry(pass_name.to_owned())
                    .or_default()
                    .push(time_us / 1000.0);
            }
        }

        let summary = memory_summary();
        self.peak_vram_bytes = self.peak_vram_bytes.max(summary.vram.live_bytes);
        self.peak_ram_bytes = self.peak_ram_bytes.max(summary.ram.live_bytes);
    }

    pub fn is_finished(&self) -> bool {
        self.frame_cpu_ms.len() as u32 >= self.target_frames
    }

    pub fn write_summary(
        &self,
        transient_report: Option<&TransientMemoryReport>,
    ) -> io::Result<()> {
        let payload = self.build_summary_json(transient_report);
        if let Some(parent) = self.output_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(&payload)
            .map_err(|error| io::Error::other(error.to_string()))?;
        fs::write(&self.output_path, text)
    }

    fn build_summary_json(&self, transient_report: Option<&TransientMemoryReport>) -> Value {
        let global_source = if !self.frame_gpu_ms.is_empty() {
            &self.frame_gpu_ms
        } else {
            &self.frame_cpu_ms
        };
        let global_frames = compute_distribution(global_source).map(|stats| stats.to_json());
        let cpu_frames = compute_distribution(&self.frame_cpu_ms).map(|stats| stats.to_json());

        let mut phases = Map::new();
        for (phase_name, samples) in &self.phase_frames_ms {
            phases.insert(
                phase_name.clone(),
                json!({
                    "frames": compute_distribution(samples).map(|stats| stats.to_json()),
                }),
            );
        }

        let mut gpu_zones = Vec::new();
        for (pass_name, samples) in &self.pass_samples_ms {
            if let Some(stats) = compute_distribution(samples) {
                gpu_zones.push(json!({
                    "name": pass_name,
                    "count": stats.count,
                    "total_ms": stats.total,
                    "mean_ms": stats.mean,
                    "median_ms": stats.median,
                    "p95_ms": stats.p95,
                    "max_ms": stats.max,
                }));
            }
        }
        gpu_zones.sort_by(|left, right| {
            let l_total = left.get("total_ms").and_then(Value::as_f64).unwrap_or(0.0);
            let r_total = right.get("total_ms").and_then(Value::as_f64).unwrap_or(0.0);
            r_total.total_cmp(&l_total)
        });

        let summary = memory_summary();
        let mut vram_by_stage = Map::new();
        for (category, snapshot) in summary.vram_by_category {
            let mib = snapshot.live_bytes as f64 / (1024.0 * 1024.0);
            vram_by_stage.insert(
                category.name().to_owned(),
                json!({
                    "live_bytes": snapshot.live_bytes,
                    "live_count": snapshot.live_count,
                    "max_mib": mib,
                    "median_mib": mib,
                }),
            );
        }

        let transient_json = transient_report.map(|report| {
            json!({
                "total_logical_bytes": report.total_logical_bytes,
                "total_allocated_bytes": report.total_allocated_bytes,
                "aliased_saved_bytes": report.aliased_saved_bytes,
                "block_count": report.block_count,
                "peak_pass_index": report.peak_pass_index,
                "peak_pass_name": report.peak_pass_name,
                "peak_live_bytes": report.peak_live_bytes,
            })
        });

        let (untracked_ram, untracked_vram, untracked_blocks) = untracked_frees_counts();
        json!({
            "schema_version": 1,
            "source": "native_bench",
            "meta": {
                "version": self.engine_version,
                "graphics_card": self.graphics_card,
                "build_profile": if cfg!(debug_assertions) { "dev" } else { "release" },
                "width": self.width,
                "height": self.height,
                "warmup_frames": self.warmup_target,
                "measured_frames": self.frame_cpu_ms.len(),
            },
            "global_frames": global_frames,
            "cpu_frames": cpu_frames,
            "phases": phases,
            "gpu_zones": gpu_zones,
            "vram_by_stage": vram_by_stage,
            "plots": {
                "VRAM/TrackedMiB": {
                    "max": self.peak_vram_bytes as f64 / (1024.0 * 1024.0),
                },
                "RAM/TrackedMiB": {
                    "max": self.peak_ram_bytes as f64 / (1024.0 * 1024.0),
                }
            },
            "transient_memory": transient_json,
            "untracked_frees": {
                "ram": untracked_ram,
                "vram": untracked_vram,
                "vram_blocks": untracked_blocks,
            },
        })
    }
}

impl DistributionStats {
    fn to_json(&self) -> Value {
        json!({
            "count": self.count,
            "total": self.total,
            "mean": self.mean,
            "median": self.median,
            "min": self.min,
            "p75": self.p75,
            "p90": self.p90,
            "p95": self.p95,
            "p99": self.p99,
            "p99_9": self.p99_9,
            "max": self.max,
            "fps_median": if self.median > 0.0 { 1000.0 / self.median } else { 0.0 },
        })
    }
}

fn compute_distribution(values: &[f64]) -> Option<DistributionStats> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(f64::total_cmp);
    let count = sorted.len();
    let total: f64 = sorted.iter().sum();
    let mean = total / count as f64;
    let median = percentile(&sorted, 0.50);
    Some(DistributionStats {
        count,
        total,
        mean,
        median,
        min: sorted[0],
        p75: percentile(&sorted, 0.75),
        p90: percentile(&sorted, 0.90),
        p95: percentile(&sorted, 0.95),
        p99: percentile(&sorted, 0.99),
        p99_9: percentile(&sorted, 0.999),
        max: sorted[count - 1],
    })
}

fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    if sorted.len() == 1 {
        return sorted[0];
    }
    let position = (sorted.len() - 1) as f64 * fraction;
    let lower = position.floor() as usize;
    let upper = position.ceil() as usize;
    if lower == upper {
        sorted[lower]
    } else {
        let weight = position - lower as f64;
        sorted[lower] * (1.0 - weight) + sorted[upper] * weight
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bench_runner_respects_warmup_phases_and_exports_json() {
        let path = std::env::temp_dir().join("vox_bench_runner_test.json");
        let _ = fs::remove_file(&path);
        let mut runner = BenchRunner::new(
            path.clone(),
            "RTX 3050".to_owned(),
            "0.1.0".to_owned(),
            1280,
            720,
            2,
            4,
        );
        let mut passes = BTreeMap::new();
        passes.insert("MeshDraw", 2500.0);

        runner.observe(50.0, Some(40.0), &passes);
        runner.observe(45.0, Some(35.0), &passes);
        assert!(!runner.is_finished());

        runner.set_phase("look_around");
        runner.observe(4.0, Some(8.0), &passes);
        runner.observe(5.0, Some(10.0), &passes);
        runner.set_phase("walk_sprint");
        runner.observe(6.0, Some(12.0), &passes);
        runner.observe(7.0, Some(14.0), &passes);
        assert!(runner.is_finished());

        runner.write_summary(None).expect("gravar resumo");
        let parsed: Value =
            serde_json::from_str(&fs::read_to_string(&path).expect("ler resumo")).expect("json");
        assert_eq!(parsed["schema_version"], 1);
        assert_eq!(parsed["source"], "native_bench");
        assert_eq!(parsed["global_frames"]["count"], 4);
        assert!(parsed["phases"].get("look_around").is_some());
        assert!(parsed["phases"].get("walk_sprint").is_some());
        assert_eq!(parsed["gpu_zones"][0]["name"], "MeshDraw");
        let _ = fs::remove_file(&path);
    }
}
