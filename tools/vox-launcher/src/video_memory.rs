#[cfg(windows)]
pub(crate) fn dedicated_video_memory() -> Option<u64> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
    };

    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    (0u32..)
        .map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok())
        .filter_map(|adapter| unsafe { adapter.GetDesc1() }.ok())
        .filter(|description| description.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
        .map(|description| description.DedicatedVideoMemory as u64)
        .max()
        .filter(|bytes| *bytes > 0)
}

#[cfg(target_os = "linux")]
pub(crate) fn dedicated_video_memory() -> Option<u64> {
    dedicated_video_memory_from_vulkan().or_else(dedicated_video_memory_from_sysfs)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn dedicated_video_memory() -> Option<u64> {
    None
}

#[cfg(target_os = "linux")]
fn dedicated_video_memory_from_vulkan() -> Option<u64> {
    use ash::vk;

    let entry = unsafe { ash::Entry::load() }.ok()?;
    let create_info = vk::InstanceCreateInfo::default();
    let instance = unsafe { entry.create_instance(&create_info, None) }.ok()?;
    let physical_devices = unsafe { instance.enumerate_physical_devices() }.ok();
    let best = physical_devices.and_then(|devices| {
        devices
            .into_iter()
            .filter_map(|device| {
                let properties = unsafe { instance.get_physical_device_properties(device) };
                if properties.device_type == vk::PhysicalDeviceType::CPU {
                    return None;
                }
                let memory_properties =
                    unsafe { instance.get_physical_device_memory_properties(device) };
                let heap_count = memory_properties.memory_heap_count as usize;
                let device_local_bytes: u64 = memory_properties.memory_heaps[..heap_count]
                    .iter()
                    .filter(|heap| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
                    .map(|heap| heap.size)
                    .sum();
                (device_local_bytes > 0).then_some(device_local_bytes)
            })
            .max()
    });
    unsafe { instance.destroy_instance(None) };
    best
}

#[cfg(target_os = "linux")]
fn dedicated_video_memory_from_sysfs() -> Option<u64> {
    let entries = std::fs::read_dir("/sys/class/drm").ok()?;
    entries
        .flatten()
        .filter_map(|entry| {
            let content =
                std::fs::read_to_string(entry.path().join("device/mem_info_vram_total")).ok()?;
            parse_vram_total_bytes(&content)
        })
        .max()
        .filter(|bytes| *bytes > 0)
}

#[cfg(any(test, target_os = "linux"))]
fn parse_vram_total_bytes(content: &str) -> Option<u64> {
    content.trim().parse::<u64>().ok().filter(|bytes| *bytes > 0)
}

#[cfg(test)]
mod tests {
    use super::parse_vram_total_bytes;

    #[test]
    fn parse_vram_total_bytes_accepts_valid_value() {
        assert_eq!(parse_vram_total_bytes("8589934592\n"), Some(8_589_934_592));
        assert_eq!(parse_vram_total_bytes("0\n"), None);
        assert_eq!(parse_vram_total_bytes("invalid"), None);
    }
}
