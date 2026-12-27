use ash::vk;

use crate::atmosphere::AtmosphereFrame;
use crate::config::{Config, SurfaceCacheFilterMode};
use crate::voxel_entity_light::VoxelEntityLight;
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_types::{
    CHUNK_SIZE, ChunkCoordinate, DISTANCE_FOG_BORDER_CHUNKS, DISTANCE_FOG_START_FRACTION,
    ENTITY_LIGHT_GRID_CELL_COUNT, ENTITY_LIGHT_GRID_CELL_SIZE, ENTITY_LIGHT_GRID_DIM_X,
    ENTITY_LIGHT_GRID_DIM_Y, ENTITY_LIGHT_GRID_DIM_Z, GRID_SLOT_INVALID, LIGHT_GRID_DIM_X,
    LIGHT_GRID_DIM_Y, LIGHT_GRID_DIM_Z, LightGlobals, LightInstance,
};
use crate::world_clock::SkyState;

const LIGHT_AO_STRENGTH: f32 = 1.0;
const LIGHT_BLOCK_LIGHT_STRENGTH: f32 = 1.0;
const LIGHT_TORCH_RADIUS: f32 = 14.0;
const LIGHT_TORCH_COLOR: [f32; 3] = [1.0, 0.75, 0.45];
const LIGHT_TYPE_POINT: u32 = 0;
const LIGHT_FLAG_CAST_SHADOWS: u32 = 1 << 4;
// bits 0..4 = entity_light (enabled, direct_restir, legacy_block_light, di_history_valid, di_ping_pong) | bits 5..13 = render_features (lit, sun_shadows, entity_shadows, voxel_ao, direct_grid, gi_bounce_shadows, gi_surface_cache, sc_filter_nearest, sky_exposure)
const ENTITY_LIGHT_GLOBAL_FLAG_ENABLED: u32 = 1 << 0;
const ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR: u32 = 1 << 1;
const ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT: u32 = 1 << 2;
const ENTITY_LIGHT_GLOBAL_FLAG_DI_HISTORY_VALID: u32 = 1 << 3;
const ENTITY_LIGHT_GLOBAL_FLAG_DI_PING_PONG: u32 = 1 << 4;
const RENDER_FLAG_LIT: u32 = 1 << 5;
const RENDER_FLAG_SUN_SHADOWS: u32 = 1 << 6;
const RENDER_FLAG_ENTITY_SHADOWS: u32 = 1 << 7;
const RENDER_FLAG_VOXEL_AO: u32 = 1 << 8;
const RENDER_FLAG_DIRECT_GRID: u32 = 1 << 9;
const RENDER_FLAG_GI_BOUNCE_SHADOWS: u32 = 1 << 10;
const RENDER_FLAG_GI_SURFACE_CACHE: u32 = 1 << 11;
const RENDER_FLAG_SC_FILTER_NEAREST: u32 = 1 << 12;
const RENDER_FLAG_SKY_EXPOSURE: u32 = 1 << 13;

pub fn update_light_globals(
    voxel_gpu: &VoxelGpu,
    entity_light: &mut VoxelEntityLight,
    config: &Config,
    frame_slot: u32,
    camera_position: [f32; 3],
    debug_mode: u32,
    torch_enabled: bool,
    published_light_grid_min: ChunkCoordinate,
    has_published: bool,
    extent: vk::Extent2D,
    tick: u64,
    current_time_seconds: f32,
    sky_state: SkyState,
    sky_change_rate: f32,
    dynamic_voxel_lights: &[LightInstance],
    atmosphere: &AtmosphereFrame,
) {
    let _zone = vox_tracy::zone_span("light.globals_update");
    let grid_min = if has_published {
        published_light_grid_min
    } else {
        [i32::MAX, i32::MAX, i32::MAX]
    };

    entity_light.begin_frame(frame_slot, camera_position);
    if config.render_features.needs_light_grid() {
        if torch_enabled {
            // bits 0..3 = light_type | bits 4..11 = flags | bits 12..31 = stable_id
            let torch_meta = LIGHT_TYPE_POINT | LIGHT_FLAG_CAST_SHADOWS | (1u32 << 12);
            entity_light.submit_entity(
                frame_slot,
                LightInstance {
                    position: [
                        camera_position[0],
                        camera_position[1] - 0.25,
                        camera_position[2],
                    ],
                    range: LIGHT_TORCH_RADIUS,
                    color_intensity: [
                        LIGHT_TORCH_COLOR[0] * 4.5,
                        LIGHT_TORCH_COLOR[1] * 4.5,
                        LIGHT_TORCH_COLOR[2] * 4.5,
                    ],
                    packed_meta: torch_meta,
                    param_vec: [0.0, 1.0, 0.0],
                    param_scalar: 0.35,
                    emitter_voxel: [i32::MIN, i32::MIN, i32::MIN],
                    packed_extra: 0,
                },
            );
        }
        for &instance in dynamic_voxel_lights {
            entity_light.submit_entity(frame_slot, instance);
        }
    }

    let features = config.render_features;
    let mut entity_light_flags = 0u32;
    if features.needs_light_grid() {
        entity_light_flags |= ENTITY_LIGHT_GLOBAL_FLAG_ENABLED;
    }
    if features.direct_restir_active() {
        entity_light_flags |= ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR;
    }
    if features.is_lit() && config.legacy_block_light {
        entity_light_flags |= ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT;
    }
    if entity_light.history_valid {
        entity_light_flags |= ENTITY_LIGHT_GLOBAL_FLAG_DI_HISTORY_VALID;
    }
    if entity_light.history_index != 0 {
        entity_light_flags |= ENTITY_LIGHT_GLOBAL_FLAG_DI_PING_PONG;
    }
    if features.is_lit() {
        entity_light_flags |= RENDER_FLAG_LIT;
    }
    if features.sun_shadows_active() {
        entity_light_flags |= RENDER_FLAG_SUN_SHADOWS;
    }
    if features.entity_shadows_active() {
        entity_light_flags |= RENDER_FLAG_ENTITY_SHADOWS;
    }
    if features.voxel_ao_active() {
        entity_light_flags |= RENDER_FLAG_VOXEL_AO;
    }
    if features.direct_grid_active() {
        entity_light_flags |= RENDER_FLAG_DIRECT_GRID;
    }
    if features.gi_bounce_shadows_active() {
        entity_light_flags |= RENDER_FLAG_GI_BOUNCE_SHADOWS;
    }
    if features.gi_surface_cache_active() {
        entity_light_flags |= RENDER_FLAG_GI_SURFACE_CACHE;
    }
    if features.surface_cache_filter == SurfaceCacheFilterMode::Nearest {
        entity_light_flags |= RENDER_FLAG_SC_FILTER_NEAREST;
    }
    if features.sky_exposure_active() {
        entity_light_flags |= RENDER_FLAG_SKY_EXPOSURE;
    }

    let origin_cell = [
        floor_div_i32(
            camera_position[0].floor() as i32,
            ENTITY_LIGHT_GRID_CELL_SIZE,
        ) - (ENTITY_LIGHT_GRID_DIM_X as i32) / 2,
        floor_div_i32(
            camera_position[1].floor() as i32,
            ENTITY_LIGHT_GRID_CELL_SIZE,
        ) - (ENTITY_LIGHT_GRID_DIM_Y as i32) / 2,
        floor_div_i32(
            camera_position[2].floor() as i32,
            ENTITY_LIGHT_GRID_CELL_SIZE,
        ) - (ENTITY_LIGHT_GRID_DIM_Z as i32) / 2,
        ENTITY_LIGHT_GRID_CELL_SIZE,
    ];

    let globals = LightGlobals {
        sun_direction: [
            sky_state.primary_light_direction[0],
            sky_state.primary_light_direction[1],
            sky_state.primary_light_direction[2],
            sky_state.exposure,
        ],
        sun_color: [
            sky_state.primary_light_color[0],
            sky_state.primary_light_color[1],
            sky_state.primary_light_color[2],
            sky_state.sun_elevation,
        ],
        sky_zenith: [
            sky_state.sky_zenith[0],
            sky_state.sky_zenith[1],
            sky_state.sky_zenith[2],
            sky_state.star_intensity,
        ],
        sky_horizon: [
            sky_state.sky_horizon[0],
            sky_state.sky_horizon[1],
            sky_state.sky_horizon[2],
            sky_state.moon_phase,
        ],
        grid_min_chunk: [grid_min[0], grid_min[1], grid_min[2], 0],
        grid_dim_chunks: [LIGHT_GRID_DIM_X, LIGHT_GRID_DIM_Y, LIGHT_GRID_DIM_Z, 0],
        params: [
            (config.shadow_distance as f32) * (CHUNK_SIZE as f32),
            LIGHT_AO_STRENGTH,
            LIGHT_BLOCK_LIGHT_STRENGTH,
            current_time_seconds,
        ],
        counts: [
            entity_light.submitted_entity_count(frame_slot),
            debug_mode,
            entity_light_flags,
            config.max_light_instances,
        ],
        entity_grid_origin_cell: origin_cell,
        entity_grid_dims: [
            ENTITY_LIGHT_GRID_DIM_X,
            ENTITY_LIGHT_GRID_DIM_Y,
            ENTITY_LIGHT_GRID_DIM_Z,
            ENTITY_LIGHT_GRID_CELL_COUNT as u32,
        ],
        viewport_and_frame: [
            extent.width.max(1),
            extent.height.max(1),
            tick as u32,
            frame_slot,
        ],
        distance_fog: distance_fog_range(config.lod_radius_coarse),
        celestial_sun_direction: [
            sky_state.sun_direction[0],
            sky_state.sun_direction[1],
            sky_state.sun_direction[2],
            sky_state.day_fraction,
        ],
        celestial_moon_direction: [
            sky_state.moon_direction[0],
            sky_state.moon_direction[1],
            sky_state.moon_direction[2],
            sky_state.moon_illumination,
        ],
        sky_glow_color: [
            sky_state.sky_glow_color[0],
            sky_state.sky_glow_color[1],
            sky_state.sky_glow_color[2],
            sky_state.sky_glow_strength,
        ],
        ambient_ground: [
            sky_state.ambient_ground[0],
            sky_state.ambient_ground[1],
            sky_state.ambient_ground[2],
            sky_change_rate.clamp(0.0, 1.0),
        ],
        atmosphere: atmosphere.globals,
    };

    unsafe {
        let dst = voxel_gpu
            .light_globals_ubo
            .mapped_ptr
            .add((frame_slot as usize) * (voxel_gpu.light_globals_alignment as usize))
            as *mut LightGlobals;
        *dst = globals;
    }
}

fn distance_fog_range(coarse_radius: u32) -> [f32; 4] {
    let border_chunks = (coarse_radius as f32 - DISTANCE_FOG_BORDER_CHUNKS).max(1.0);
    let end = border_chunks * (CHUNK_SIZE as f32);
    [end * DISTANCE_FOG_START_FRACTION, end, 0.0, 0.0]
}

pub fn light_grid_cell_index(
    grid_min: ChunkCoordinate,
    coordinate: ChunkCoordinate,
) -> Option<u32> {
    let relative_x = coordinate[0] - grid_min[0];
    let relative_y = coordinate[1] - grid_min[1];
    let relative_z = coordinate[2] - grid_min[2];
    if relative_x < 0
        || relative_y < 0
        || relative_z < 0
        || relative_x >= LIGHT_GRID_DIM_X
        || relative_y >= LIGHT_GRID_DIM_Y
        || relative_z >= LIGHT_GRID_DIM_Z
    {
        return None;
    }
    let dim_x = LIGHT_GRID_DIM_X as u32;
    let dim_z = LIGHT_GRID_DIM_Z as u32;
    Some((relative_x as u32) + dim_x * ((relative_z as u32) + dim_z * (relative_y as u32)))
}

pub fn light_pack_grid_slots(storage_slot_index: u32, light_slot_index: u32) -> u32 {
    let packed_storage = if storage_slot_index < GRID_SLOT_INVALID {
        storage_slot_index
    } else {
        GRID_SLOT_INVALID
    };
    let packed_light = if light_slot_index < GRID_SLOT_INVALID {
        light_slot_index
    } else {
        GRID_SLOT_INVALID
    };
    packed_storage | (packed_light << 16)
}

fn floor_div_i32(value: i32, divisor: i32) -> i32 {
    value.div_euclid(divisor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_fog_ends_before_the_coarse_border() {
        let [start, end, ..] = distance_fog_range(24);
        assert_eq!(end, 704.0);
        assert!(start > 256.0 && start < end);
        let [start, end, ..] = distance_fog_range(1);
        assert!(start > 0.0 && start < end);
    }

    #[test]
    fn light_grid_index_and_pack() {
        assert_eq!(
            light_grid_cell_index([0, 0, 0], [1, 2, 3]),
            Some(1 + 64 * (3 + 64 * 2))
        );
        assert_eq!(light_grid_cell_index([0, 0, 0], [-1, 0, 0]), None);
        assert_eq!(light_pack_grid_slots(42, 7), 42 | (7 << 16));
        assert_eq!(
            light_pack_grid_slots(u32::MAX, u32::MAX),
            GRID_SLOT_INVALID | (GRID_SLOT_INVALID << 16)
        );

        let camera_position = [2048.0f32, 145.0f32, -1024.0f32];
        let origin_cell = [
            floor_div_i32(camera_position[0].floor() as i32, ENTITY_LIGHT_GRID_CELL_SIZE)
                - (ENTITY_LIGHT_GRID_DIM_X as i32) / 2,
            floor_div_i32(camera_position[1].floor() as i32, ENTITY_LIGHT_GRID_CELL_SIZE)
                - (ENTITY_LIGHT_GRID_DIM_Y as i32) / 2,
            floor_div_i32(camera_position[2].floor() as i32, ENTITY_LIGHT_GRID_CELL_SIZE)
                - (ENTITY_LIGHT_GRID_DIM_Z as i32) / 2,
            ENTITY_LIGHT_GRID_CELL_SIZE,
        ];
        assert_eq!(origin_cell[3], 8);
        let cell_x = floor_div_i32(camera_position[0].floor() as i32, origin_cell[3]) - origin_cell[0];
        let cell_y = floor_div_i32(camera_position[1].floor() as i32, origin_cell[3]) - origin_cell[1];
        let cell_z = floor_div_i32(camera_position[2].floor() as i32, origin_cell[3]) - origin_cell[2];
        assert_eq!([cell_x, cell_y, cell_z], [32, 16, 32]);
    }
}
