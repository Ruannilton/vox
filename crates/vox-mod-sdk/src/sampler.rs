use crate::{EntityId, fnv1a_64_hash};

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "engine")]
unsafe extern "C" {
    fn sampler_pick_surface_in_chunk(
        chunk_x: i32,
        chunk_y: i32,
        chunk_z: i32,
        seed: u64,
        out_coord_and_block_ptr: u32,
    ) -> u32;
    fn sampler_pick_entity_in_chunk(
        chunk_x: i32,
        chunk_y: i32,
        chunk_z: i32,
        filter_kind: u32,
        filter_value: u64,
        seed: u64,
    ) -> u64;
    fn sampler_pick_voxel_with_tag(
        chunk_x: i32,
        chunk_y: i32,
        chunk_z: i32,
        tag_hash: u64,
        max_tries: u32,
        seed: u64,
        out_coord_ptr: u32,
    ) -> u32;
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn sampler_pick_surface_in_chunk(
    _chunk_x: i32,
    _chunk_y: i32,
    _chunk_z: i32,
    _seed: u64,
    _out_coord_and_block_ptr: u32,
) -> u32 {
    0
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn sampler_pick_entity_in_chunk(
    _chunk_x: i32,
    _chunk_y: i32,
    _chunk_z: i32,
    _filter_kind: u32,
    _filter_value: u64,
    _seed: u64,
) -> u64 {
    0
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn sampler_pick_voxel_with_tag(
    _chunk_x: i32,
    _chunk_y: i32,
    _chunk_z: i32,
    _tag_hash: u64,
    _max_tries: u32,
    _seed: u64,
    _out_coord_ptr: u32,
) -> u32 {
    0
}

pub fn pick_surface_in_chunk(chunk: [i32; 3], seed: u64) -> Option<([i32; 3], u32)> {
    let mut out = [0i32; 4];
    let ok = unsafe {
        sampler_pick_surface_in_chunk(
            chunk[0],
            chunk[1],
            chunk[2],
            seed,
            out.as_mut_ptr() as u32,
        )
    };
    if ok != 0 {
        Some(([out[0], out[1], out[2]], out[3] as u32))
    } else {
        None
    }
}

pub fn pick_entity_in_chunk(
    chunk: [i32; 3],
    filter_kind: u32,
    filter_value: u64,
    seed: u64,
) -> Option<EntityId> {
    let bits = unsafe {
        sampler_pick_entity_in_chunk(
            chunk[0],
            chunk[1],
            chunk[2],
            filter_kind,
            filter_value,
            seed,
        )
    };
    if bits != 0 {
        Some(EntityId(bits))
    } else {
        None
    }
}

pub fn pick_voxel_with_tag(
    chunk: [i32; 3],
    tag: &str,
    max_tries: u32,
    seed: u64,
) -> Option<[i32; 3]> {
    let mut out = [0i32; 3];
    let ok = unsafe {
        sampler_pick_voxel_with_tag(
            chunk[0],
            chunk[1],
            chunk[2],
            fnv1a_64_hash(tag.as_bytes()),
            max_tries,
            seed,
            out.as_mut_ptr() as u32,
        )
    };
    if ok != 0 { Some(out) } else { None }
}
