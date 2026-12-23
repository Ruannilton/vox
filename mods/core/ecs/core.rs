use vox_mod_sdk::{App, BlockBrokenMessage, Commands, Component, DynamicVoxelLight, EntityId, INVALID_BLOCK_ID, LastSimulatedTick, MessageReader, MessageWriter, MobAnimationIntent, MobLocomotion, Pod, Query, Res, Stage, StructureVoxelBrokenMessage, Time, Transform, VoxelCoordBatchEntry, VoxelPosition, WorldInfo, Zeroable, export_mod, log, voxel};

const CACTO_STRUCTURE_NAME: &str = "core:cacto";
const CACTUS_BOTTOM_BLOCK_NAME: &str = "core:cactus_bottom";
const CACTUS_TOP_BLOCK_NAME: &str = "core:cactus_top";
const AIR_BLOCK_ID: u32 = 0;
const MAX_CACTUS_COLUMN_HEIGHT: i32 = 64;
const TNT_RADIUS: i32 = 3;
const TNT_RADIUS_SQ: i32 = TNT_RADIUS * TNT_RADIUS;
const TNT_SPHERE_MAX_VOXELS: usize = 123;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Component)]
#[component(name = "core:torch_fuel")]
pub struct TorchFuel {
    pub remaining: f32,
    pub capacity: f32,
    pub burn_rate_per_tick: f32,
    pub low_fuel_threshold: f32,
    pub min_light_scale: f32,
    pub depleted_block_id: u32,
}

impl Default for TorchFuel {
    fn default() -> Self {
        Self {
            remaining: 3600.0f32,
            capacity: 3600.0f32,
            burn_rate_per_tick: 1.0f32,
            low_fuel_threshold: 0.25f32,
            min_light_scale: 0.2f32,
            depleted_block_id: 0u32,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Component)]
#[component(name = "core:bat_flight_ai")]
pub struct FlightAi {
    pub target_altitude: f32,
    pub heading_yaw: f32,
    pub retarget_timer: f32,
    pub cruise_speed: f32,
    pub min_height: f32,
    pub max_height: f32,
    pub flap_phase: f32,
    pub mode: i32,
}

impl Default for FlightAi {
    fn default() -> Self {
        Self {
            target_altitude: 148.0f32,
            heading_yaw: 0.0f32,
            retarget_timer: 0.0f32,
            cruise_speed: 3.6f32,
            min_height: 3.0f32,
            max_height: 10.0f32,
            flap_phase: 0.0f32,
            mode: 1i32,
        }
    }
}

fn cacto_block_break_system(
    mut query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<BlockBrokenMessage>,
    mut writer: MessageWriter<BlockBrokenMessage>,
    time: Res<Time>,
) {
    let _ = (&mut query, &mut writer, &time);
    let cactus_bottom_block_id =
        voxel::resolve_block(CACTUS_BOTTOM_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);
    let cactus_top_block_id =
        voxel::resolve_block(CACTUS_TOP_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);
    for message in reader.iter() {
        let event = message.0;
        break_cactus_column_above(
            event.x,
            event.y,
            event.z,
            cactus_bottom_block_id,
            cactus_top_block_id,
            &mut commands,
        );
    }
}

fn cacto_structure_break_system(
    mut query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<StructureVoxelBrokenMessage>,
    mut writer: MessageWriter<StructureVoxelBrokenMessage>,
    time: Res<Time>,
) {
    let _ = (&mut query, &mut writer, &time);
    let cactus_bottom_block_id =
        voxel::resolve_block(CACTUS_BOTTOM_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);
    let cactus_top_block_id =
        voxel::resolve_block(CACTUS_TOP_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);
    for message in reader.iter() {
        let event = message.0;
        break_cactus_column_above(
            event.voxel_x,
            event.voxel_y,
            event.voxel_z,
            cactus_bottom_block_id,
            cactus_top_block_id,
            &mut commands,
        );
    }
}

fn print_torch_value(
    mut query: Query<'_, &'static TorchFuel>,
    mut commands: Commands,
    time: Res<Time>,
    world: Res<WorldInfo>,
) {
    let _ = (&mut commands, &time, &world);
    for torch_fuel in query.iter() {
        log::info(&format!(
            "core: torch_fuel remaining={:.1}/{:.1}",
            torch_fuel.remaining, torch_fuel.capacity
        ));
    }
}

fn torch_fuel_tick_system(
    mut query: Query<
        '_,
        (
            EntityId,
            &'static VoxelPosition,
            &'static mut TorchFuel,
            &'static mut LastSimulatedTick,
            &'static mut DynamicVoxelLight,
        ),
    >,
    mut commands: Commands,
    time: Res<Time>,
    world: Res<WorldInfo>,
) {
    let _ = &world;
    let current_tick = time.tick();
    for (entity, position, fuel, last_tick, light) in query.iter_mut() {
        let elapsed_ticks = current_tick.saturating_sub(last_tick.tick);
        if elapsed_ticks == 0 {
            continue;
        }
        fuel.remaining =
            (fuel.remaining - fuel.burn_rate_per_tick * (elapsed_ticks as f32)).max(0.0);
        last_tick.tick = current_tick;

        if fuel.remaining <= 0.0 {
            light.intensity_scale = 0.0;
            light.range_scale = 0.0;
            light.flicker_boost = 0.0;
            light.active = 0;
            if fuel.depleted_block_id != INVALID_BLOCK_ID {
                commands.queue_set_block(position.coord, fuel.depleted_block_id);
            }
            commands.despawn(entity);
            continue;
        }

        let fuel_ratio = (fuel.remaining / fuel.capacity.max(1e-5)).clamp(0.0, 1.0);
        let light_scale =
            compute_fuel_light_scale(fuel_ratio, fuel.low_fuel_threshold, fuel.min_light_scale);
        let flicker_boost =
            if fuel.low_fuel_threshold > 1e-5 && fuel_ratio < fuel.low_fuel_threshold {
                let deficit = 1.0 - (fuel_ratio / fuel.low_fuel_threshold).clamp(0.0, 1.0);
                0.15 * deficit
            } else {
                0.0
            };
        light.intensity_scale = light_scale;
        light.range_scale = 0.65 + 0.35 * light_scale;
        light.flicker_boost = flicker_boost;
        light.active = 1;
    }
}

fn tnt_event_system(
    mut query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<BlockBrokenMessage>,
    mut writer: MessageWriter<BlockBrokenMessage>,
    time: Res<Time>,
) {
    let _ = (&mut commands, &reader, &mut writer, &time);
    let _ = &mut query;
}




fn tnt_explosion_system(
    mut query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<BlockBrokenMessage>,
    mut writer: MessageWriter<BlockBrokenMessage>,
    time: Res<Time>,
) {
    let _ = (&mut commands, &reader, &mut writer, &time);
    let _ = &mut query;
    
     let bedrock_id = voxel::resolve_block("core:bedrock").unwrap_or(INVALID_BLOCK_ID);

    for message in reader.iter() {
        let mut coords = [VoxelCoordBatchEntry { x: 0, y: 0, z: 0, padding: 0 }; TNT_SPHERE_MAX_VOXELS];
        let mut count = 0usize;

        for dx in -TNT_RADIUS..=TNT_RADIUS {
            for dy in -TNT_RADIUS..=TNT_RADIUS {
                for dz in -TNT_RADIUS..=TNT_RADIUS {
                    if dx * dx + dy * dy + dz * dz > TNT_RADIUS_SQ { continue; }
                    if dx == 0 && dy == 0 && dz == 0 { continue; }
                    coords[count] = VoxelCoordBatchEntry {
                        x: message.0.x + dx,
                        y: message.0.y + dy,
                        z: message.0.z + dz,
                        padding: 0,
                    };
                    count += 1;
                }
            }
        }

        let mut ids = [AIR_BLOCK_ID; TNT_SPHERE_MAX_VOXELS];
        let read_count = voxel::get_blocks_batch(&coords[..count], &mut ids[..count]);

        for index in 0..read_count {
            if ids[index] == AIR_BLOCK_ID || ids[index] == bedrock_id { continue; }
            let target = coords[index];
            commands.queue_set_block([target.x, target.y, target.z], AIR_BLOCK_ID);
        }
        log::info("meu_mod: TNT detonada (raio 3)");
      }
}


const PHYSICS_GRAVITY_COMPENSATION: f32 = 24.0;
const BAT_MODE_HOVER: i32 = 0;
const BAT_MODE_CRUISE: i32 = 1;
const BAT_MODE_DART: i32 = 2;

fn next_rand01(seed: &mut u64) -> f32 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *seed = x.max(1);
    ((x & 0xFFFF) as f32) / 65535.0
}

fn morcego_voo_system(
    mut query: Query<'_, (EntityId, &'static mut FlightAi, &'static mut MobAnimationIntent, &'static mut MobLocomotion, &'static Transform)>,
    mut commands: Commands,
    time: Res<Time>,
    world: Res<WorldInfo>,
) {
    let _ = &mut commands;
    let dt = time.fixed_delta_seconds().max(1.0 / 120.0);

    for (entity,ai, anim_intent,locomotion,transform) in query.iter_mut() {
        if locomotion.frozen != 0 { continue; }
        ai.retarget_timer -= dt;
        ai.flap_phase += dt * 7.5;

        if ai.retarget_timer <= 0.0 {
            let mut rng = entity.0 ^ time.tick().wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 1;
            let roll = next_rand01(&mut rng);
            ai.mode = if roll < 0.15 { BAT_MODE_HOVER } else if roll < 0.80 { BAT_MODE_CRUISE } else { BAT_MODE_DART };
            ai.heading_yaw += (next_rand01(&mut rng) - 0.5) * 3.14;
            ai.retarget_timer = 1.2 + next_rand01(&mut rng) * 2.6;

            let px = transform.position[0] as i32;
            let py = transform.position[1] as i32;
            let pz = transform.position[2] as i32;
            let ground_y = voxel::get_surface_y(px, pz, py + 12).unwrap_or(py - 4) as f32;
            ai.target_altitude = ground_y + ai.min_height + next_rand01(&mut rng) * (ai.max_height - ai.min_height).max(1.0);
        }

        let speed = match ai.mode { BAT_MODE_HOVER => 0.0, BAT_MODE_DART => ai.cruise_speed * 1.7, _ => ai.cruise_speed };
        locomotion.yaw_radians = ai.heading_yaw;
        locomotion.desired_velocity_xz = [ai.heading_yaw.sin() * speed, ai.heading_yaw.cos() * speed];
        let altitude_error = (ai.target_altitude - transform.position[1]).clamp(-3.0, 3.0);
        locomotion.velocity[1] = altitude_error * 1.4 + ai.flap_phase.sin() * 0.45 + PHYSICS_GRAVITY_COMPENSATION * dt;

        anim_intent.action_id = match ai.mode { BAT_MODE_HOVER => 0, BAT_MODE_DART => 3, _ => 1 };
        anim_intent.speed_ratio = match ai.mode { BAT_MODE_HOVER => 0.2, BAT_MODE_DART => 1.6, _ => 1.0 };
        anim_intent.grounded = 0;
    }
}

fn init(app: &mut App) {
    app.register_component::<FlightAi>();
    app.register_component::<MobAnimationIntent>();
    app.register_component::<MobLocomotion>();
    app.register_component::<Transform>();
    app.register_component::<DynamicVoxelLight>();
    app.register_component::<LastSimulatedTick>();
    app.register_component::<TorchFuel>();
    app.register_component::<VoxelPosition>();
    app.register_message::<BlockBrokenMessage>();
    app.register_message::<StructureVoxelBrokenMessage>();
    app.on_event::<BlockBrokenMessage>().for_blocks(&["core:cactus_bottom", "core:cactus_top"]).run(cacto_block_break_system);
    app.on_event::<StructureVoxelBrokenMessage>().for_structure("core:cacto").run(cacto_structure_break_system);
    app.add_system(Stage::FixedVerySlow, print_torch_value);
    app.add_system(Stage::FixedSlow, torch_fuel_tick_system);
    app.on_event::<BlockBrokenMessage>().for_block("core:tnt").run(tnt_event_system);
    app.on_event::<BlockBrokenMessage>().for_block("core:tnt").run(tnt_explosion_system);
    app.add_system(Stage::FixedEveryTick, morcego_voo_system);
    log::info("core: modulo ECS inicializado");
}

fn compute_fuel_light_scale(fuel_ratio: f32, low_fuel_threshold: f32, min_light_scale: f32) -> f32 {
    let ratio = fuel_ratio.clamp(0.0, 1.0);
    let min_scale = min_light_scale.clamp(0.0, 1.0);
    if low_fuel_threshold <= 1e-5 || ratio >= low_fuel_threshold {
        return 1.0;
    }
    let normalized = (ratio / low_fuel_threshold).clamp(0.0, 1.0);
    let smooth = normalized * normalized * (3.0 - 2.0 * normalized);
    min_scale + (1.0 - min_scale) * smooth
}

fn break_cactus_column_above(
    x: i32,
    y: i32,
    z: i32,
    cactus_bottom_block_id: u32,
    cactus_top_block_id: u32,
    commands: &mut Commands,
) {
    for offset in 1..=MAX_CACTUS_COLUMN_HEIGHT {
        let current_y = y + offset;
        let Some(block_id) = voxel::get_block(x, current_y, z) else {
            break;
        };
        if block_id == AIR_BLOCK_ID
            || (block_id != cactus_bottom_block_id && block_id != cactus_top_block_id)
        {
            break;
        }
        commands.queue_set_block([x, current_y, z], AIR_BLOCK_ID);
    }
}

export_mod!(init);

