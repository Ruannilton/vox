pub const VOX_LOG_INFO: u32 = 0;
pub const VOX_LOG_WARN: u32 = 1;
pub const VOX_LOG_ERROR: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct EmittedVoxel {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block_id: u16,
    pub padding: u16,
}

#[link(wasm_import_module = "env")]
extern "C" {
    fn host_palette_block(key_ptr: *const u8, key_len: i32) -> u32;
    fn host_block_id(name_ptr: *const u8, name_len: i32) -> u32;
    fn host_param(key_ptr: *const u8, key_len: i32, default_value: f32) -> f32;
    fn host_emit_voxel(rel_x: i32, rel_y: i32, rel_z: i32, block_id: u32);
    fn host_emit_voxels_batch(ptr: *const EmittedVoxel, count: i32);
    fn host_log(level: u32, msg_ptr: *const u8, msg_len: i32);
}

pub fn palette_block(key: &str) -> u16 {
    unsafe { host_palette_block(key.as_ptr(), key.len() as i32) as u16 }
}

pub fn block_id(name: &str) -> u16 {
    unsafe { host_block_id(name.as_ptr(), name.len() as i32) as u16 }
}

pub fn param(key: &str, default_value: f32) -> f32 {
    unsafe { host_param(key.as_ptr(), key.len() as i32, default_value) }
}

pub fn emit_voxel(relative_position: [i32; 3], block_id: u16) {
    unsafe {
        host_emit_voxel(
            relative_position[0],
            relative_position[1],
            relative_position[2],
            block_id as u32,
        );
    }
}

pub fn emit_voxels_batch(voxels: &[EmittedVoxel]) {
    if voxels.is_empty() {
        return;
    }
    unsafe {
        host_emit_voxels_batch(voxels.as_ptr(), voxels.len() as i32);
    }
}

pub fn log(level: u32, message: &str) {
    unsafe {
        host_log(level, message.as_ptr(), message.len() as i32);
    }
}
