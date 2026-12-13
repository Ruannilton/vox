use ash::vk;
use tracing::{info, warn};

use crate::vulkan::GpuContext;

pub struct GpuPerfCounters {
    pub enabled: bool,
    pub available: bool,
    pub lock_acquired: bool,
    pub counter_count: usize,
    device_loader: Option<ash::khr::performance_query::Device>,
}

impl GpuPerfCounters {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            available: false,
            lock_acquired: false,
            counter_count: 0,
            device_loader: None,
        }
    }

    pub fn create(gpu: &GpuContext, requested: bool) -> Self {
        if !requested {
            return Self::disabled();
        }
        if !gpu.device_performance_query_supported {
            info!(
                "BLK-23: VK_KHR_performance_query indisponivel neste dispositivo; fallback ativo"
            );
            return Self::disabled();
        }

        let instance_loader = ash::khr::performance_query::Instance::new(&gpu.entry, &gpu.instance);
        let device_loader = ash::khr::performance_query::Device::new(&gpu.instance, &gpu.device);

        let counter_count = unsafe {
            instance_loader
                .enumerate_physical_device_queue_family_performance_query_counters_len(
                    gpu.physical_device,
                    gpu.queues.graphics.family_index,
                )
                .unwrap_or(0)
        };

        let lock_info = vk::AcquireProfilingLockInfoKHR::default().timeout(10_000_000);
        let lock_acquired = unsafe { device_loader.acquire_profiling_lock(&lock_info).is_ok() };
        if lock_acquired {
            info!(
                "BLK-23: VK_KHR_performance_query ativo ({} contadores disponiveis na fila grafica)",
                counter_count
            );
        } else {
            warn!(
                "BLK-23: VK_KHR_performance_query suportado ({} contadores), mas profiling lock negado pelo SO/driver; fallback ativo",
                counter_count
            );
        }

        Self {
            enabled: true,
            available: counter_count > 0,
            lock_acquired,
            counter_count,
            device_loader: Some(device_loader),
        }
    }

    pub fn summary_json(&self) -> String {
        format!(
            "{{\"enabled\": {}, \"available\": {}, \"lock_acquired\": {}, \"counter_count\": {}}}",
            self.enabled, self.available, self.lock_acquired, self.counter_count
        )
    }

    pub fn destroy(&mut self) {
        if self.lock_acquired {
            if let Some(loader) = self.device_loader.as_ref() {
                unsafe {
                    loader.release_profiling_lock();
                }
            }
            self.lock_acquired = false;
        }
        self.device_loader = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gpu_perf_counters_disabled_fallback_json() {
        let mut counters = GpuPerfCounters::disabled();
        assert!(!counters.enabled);
        assert!(!counters.available);
        assert_eq!(counters.counter_count, 0);
        let parsed: serde_json::Value =
            serde_json::from_str(&counters.summary_json()).expect("json valido");
        assert_eq!(parsed["enabled"], false);
        assert_eq!(parsed["counter_count"], 0);
        counters.destroy();
    }
}
