#[link(wasm_import_module = "env")]
extern "C" {
    fn host_block_id(name_ptr: *const u8, name_len: i32) -> u32;
    fn host_get_voxel(world_x: i32, world_y: i32, world_z: i32) -> u32;
    fn host_set_world_voxel(world_x: i32, world_y: i32, world_z: i32, block_id: u32);
}

#[no_mangle]
pub extern "C" fn mod_on_event(
    event_kind: u32,
    x: i32,
    y: i32,
    z: i32,
    _old_block_id: u32,
    _new_block_id: u32,
) {
    if event_kind != 1 {
        return;
    }

    let cactus_bottom =
        unsafe { host_block_id("cactus_bottom".as_ptr(), "cactus_bottom".len() as i32) };
    let cactus_top =
        unsafe { host_block_id("cactus_top".as_ptr(), "cactus_top".len() as i32) };

    let mut current_y = y + 1;
    loop {
        let block_id = unsafe { host_get_voxel(x, current_y, z) };
        if block_id == 0 || (block_id != cactus_bottom && block_id != cactus_top) {
            break;
        }
        unsafe { host_set_world_voxel(x, current_y, z, 0) };
        current_y += 1;
    }
}