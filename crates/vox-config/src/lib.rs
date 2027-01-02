mod catalog;
mod config;
mod ini_writer;
mod machine_profile;
mod performance_log;
mod resource_cost;

pub use catalog::*;
pub use config::*;
pub use ini_writer::*;
pub use machine_profile::*;
pub use performance_log::*;
pub use resource_cost::*;

pub const SKY_EXPOSURE_BYTES: u64 = 256 * 128 * 256 / 2;
pub const BIOME_TINT_MAP_BYTES: u64 = 512 * 512 * 8;
pub const CLOUD_MAP_BYTES: u64 = 256 * 256;
pub const WIND_FIELD_BYTES: u64 = 64 * 32 * 64 * 4;
pub const PARTICLE_CAPACITY: u32 = 32_768;
pub const PARTICLE_POOL_BYTES: u64 = PARTICLE_CAPACITY as u64 * 32;
pub const GEOMETRY_LIST_BYTES: u64 = 4_194_304 * 8 + 1_048_576 * 4 + 2_097_152 * 4;
pub const HYDROLOGY_REGION_COLUMNS: u32 = 512;
pub const HYDROLOGY_CHUNK_REACH: u32 = 576;
const HYDROLOGY_TILE_BYTES: u64 = 128 * 128 * 8;
const HYDROLOGY_ENTRY_BYTES: u64 = 16;
const HYDROLOGY_MIN_RADIUS: u32 = 24;
const HYDROLOGY_RADIUS_MARGIN: u32 = 2;
const CHUNK_COLUMNS: u32 = 32;

pub fn hydrology_window_reach(radius_in_chunks: u32) -> u32 {
    (radius_in_chunks.max(HYDROLOGY_MIN_RADIUS) + HYDROLOGY_RADIUS_MARGIN) * CHUNK_COLUMNS
        + HYDROLOGY_CHUNK_REACH
}

pub fn hydrology_window_side(reach: u32) -> u32 {
    (2 * reach + CHUNK_COLUMNS).div_ceil(HYDROLOGY_REGION_COLUMNS) + 1
}

pub fn hydrology_tiles_bytes(side: u32) -> u64 {
    u64::from(side * side) * HYDROLOGY_TILE_BYTES
}

pub fn hydrology_entries_bytes(side: u32) -> u64 {
    u64::from(side * side) * HYDROLOGY_ENTRY_BYTES
}

pub fn settled_surfaces_bytes(side: u32) -> u64 {
    let region_columns = u64::from(HYDROLOGY_REGION_COLUMNS * HYDROLOGY_REGION_COLUMNS);
    hydrology_entries_bytes(side) + u64::from(side * side) * region_columns * 2
}
