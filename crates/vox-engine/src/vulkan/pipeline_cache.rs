use std::fs;
use std::path::PathBuf;

use ash::vk;
use parking_lot::Mutex;
use tracing::{info, warn};

const PIPELINE_CACHE_PATH: &str = "cache/pipelines.vkcache";
const MAX_STORED_BYTES: usize = 256 * 1024 * 1024;

pub struct PipelineCache {
    pub(crate) handle: vk::PipelineCache,
    path: PathBuf,
    stored_byte_count: Mutex<usize>,
}

impl PipelineCache {
    pub(crate) fn load(device: &ash::Device) -> ash::prelude::VkResult<Self> {
        let path = PathBuf::from(PIPELINE_CACHE_PATH);
        let mut stored_data = fs::read(&path).unwrap_or_default();
        if stored_data.len() > MAX_STORED_BYTES {
            stored_data.clear();
        }
        let create_info = vk::PipelineCacheCreateInfo::default().initial_data(&stored_data);
        let handle = unsafe { device.create_pipeline_cache(&create_info, None)? };
        Ok(Self {
            handle,
            path,
            stored_byte_count: Mutex::new(stored_data.len()),
        })
    }

    pub(crate) fn save(&self, device: &ash::Device) {
        let _zone = vox_tracy::zone_span("pipeline_cache_save");
        let mut stored_byte_count = self.stored_byte_count.lock();
        let data = match unsafe { device.get_pipeline_cache_data(self.handle) } {
            Ok(data) if data.len() != *stored_byte_count => data,
            Ok(_) => return,
            Err(read_error) => {
                warn!("cache de pipelines ilegivel: {read_error}");
                return;
            }
        };
        let temporary_path = self.path.with_extension("vkcache.tmp");
        let saved = self
            .path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&temporary_path, &data))
            .and_then(|()| fs::rename(&temporary_path, &self.path));
        match saved {
            Ok(()) => {
                *stored_byte_count = data.len();
                info!("cache de pipelines gravado ({} bytes)", data.len());
            }
            Err(save_error) => warn!("cache de pipelines nao gravado: {save_error}"),
        }
    }

    pub(crate) fn destroy(&self, device: &ash::Device) {
        unsafe { device.destroy_pipeline_cache(self.handle, None) };
    }
}
