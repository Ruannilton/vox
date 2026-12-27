use bytemuck::{Pod, Zeroable};
pub use vox_vpack::hydrology::*;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct HydrologyTableSlot {
    pub region_x: i32,
    pub region_z: i32,
    pub tile_index: u32,
    pub reserved: u32,
}

const _: () = assert!(std::mem::size_of::<HydrologyTableSlot>() == 16);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct HydrologyTableHeader {
    pub slots_address: u64,
    pub tiles_address: u64,
    pub window_side: u32,
    pub tile_capacity: u32,
    pub region_size: u32,
    pub tile_res: u32,
}

const _: () = assert!(std::mem::size_of::<HydrologyTableHeader>() == 32);
