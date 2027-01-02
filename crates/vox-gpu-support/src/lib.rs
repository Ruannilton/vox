mod capabilities;
mod device_report;
mod geometry_support;
mod selection;

pub use capabilities::{
    DESCRIPTOR_SET_BINDING_COUNT, DeviceCapabilities, MINIMUM_VIDEO_MEMORY_GIBIBYTES,
    PUSH_CONSTANTS_SIZE, VULKAN_API_VERSION, is_below_minimum_video_memory,
    required_device_extensions, supports_unformatted_storage,
};
pub use device_report::{DeviceRejection, rejected_devices, unsupported_message};
pub use geometry_support::{GeometrySupport, query_geometry_support};
pub use selection::{DeviceSelection, choose_device};
pub use vox_framegraph::GeometryPipelineKind;
