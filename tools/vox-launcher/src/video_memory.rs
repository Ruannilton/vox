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

#[cfg(not(windows))]
pub(crate) fn dedicated_video_memory() -> Option<u64> {
    None
}
