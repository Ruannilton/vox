use ash::vk;
use parking_lot::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueType {
    Graphics,
    Compute,
}

pub struct QueueTuple {
    pub family_index: u32,
    pub queue: Mutex<vk::Queue>,
}

pub struct GpuQueues {
    pub graphics: QueueTuple,
    pub compute: QueueTuple,
    pub same_queue_handle: bool,
    pub async_frame_graph_enabled: bool,
}

impl GpuQueues {
    pub fn new(
        graphics_family: u32,
        graphics_queue: vk::Queue,
        compute_family: u32,
        compute_queue: vk::Queue,
        disable_async_compute: bool,
    ) -> Self {
        let same_queue_handle = graphics_queue == compute_queue;
        let async_frame_graph_enabled =
            !disable_async_compute && !same_queue_handle && graphics_family != compute_family;
        Self {
            graphics: QueueTuple {
                family_index: graphics_family,
                queue: Mutex::new(graphics_queue),
            },
            compute: QueueTuple {
                family_index: compute_family,
                queue: Mutex::new(compute_queue),
            },
            same_queue_handle,
            async_frame_graph_enabled,
        }
    }

    pub fn submit_graphics(
        &self,
        device: &ash::Device,
        submits: &[vk::SubmitInfo2<'_>],
        fence: vk::Fence,
    ) -> ash::prelude::VkResult<()> {
        let queue_guard = self.graphics.queue.lock();
        unsafe { device.queue_submit2(*queue_guard, submits, fence) }
    }

    pub(crate) fn wait_device_idle(&self, device: &ash::Device) -> ash::prelude::VkResult<()> {
        let _graphics_guard = self.graphics.queue.lock();
        let _compute_guard = self.compute.queue.lock();
        unsafe { device.device_wait_idle() }
    }

    pub fn submit_compute(
        &self,
        device: &ash::Device,
        submits: &[vk::SubmitInfo2<'_>],
        fence: vk::Fence,
    ) -> ash::prelude::VkResult<()> {
        let queue_guard = if self.same_queue_handle {
            self.graphics.queue.lock()
        } else {
            self.compute.queue.lock()
        };
        unsafe { device.queue_submit2(*queue_guard, submits, fence) }
    }
}
