use std::collections::BTreeMap;

use glam::Vec3;
use vox_save::{PlayerState, SimulationState};

use crate::chunk_ticker::ChunkTickerRegistry;
use crate::ecs::{CameraRig, EcsWorld, PlayerController};
use crate::mob::MobSpawnerState;
use crate::player::{PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH};
use crate::tick_schedule::SimulationClock;
use crate::wasm_ecs_runtime::WasmFrameContext;
use crate::world_save::RestoredState;

const MOBS_ARE_PERSISTED: bool = false;
const MAXIMUM_PLAYER_COORDINATE: f32 = 1_000_000.0;

#[derive(Clone, Debug, Default)]
pub(crate) struct EcsCapture {
    pub(crate) player: Option<PlayerState>,
    pub(crate) simulation: SimulationState,
    pub(crate) chunk_ticks: BTreeMap<[i32; 3], u64>,
}

pub fn restore_ecs_state(ecs: &mut EcsWorld, restored: &RestoredState, block_names: &[String]) {
    if let Some(simulation) = restored.simulation {
        restore_simulation(ecs, simulation);
    }
    ecs.world
        .resource_mut::<ChunkTickerRegistry>()
        .restore_chunk_ticks(&restored.chunk_ticks);
    let Some(player) = &restored.player else {
        return;
    };
    if is_valid_pose(player) {
        ecs.restore_player_pose(
            Vec3::from_array(player.position),
            Vec3::from_array(player.rotation),
        );
    }
    if let Some(block_id) = player
        .selected_block
        .as_ref()
        .and_then(|selected| block_names.iter().position(|name| name == selected))
    {
        ecs.set_selected_block(block_id as u32);
    }
    if let Some(species_id) = player.selected_mob.as_ref().and_then(|selected| {
        ecs.mob_species_catalog()
            .species()
            .iter()
            .find(|species| &species.name == selected)
            .map(|species| species.id)
    }) {
        ecs.set_selected_mob_species(species_id);
    }
}

pub(crate) fn capture_ecs_state(ecs: &mut EcsWorld, block_names: &[String]) -> Option<EcsCapture> {
    let _zone = vox_tracy::zone_span("save_capture_ecs");
    let entity = ecs.player_entity?;
    let body_min = ecs.world.get::<PlayerController>(entity)?.body_min;
    let rotation = ecs.world.get::<CameraRig>(entity)?.camera.rotation;
    let eye = body_min + Vec3::new(PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH);
    let selected_block = block_names
        .get(ecs.selected_block() as usize)
        .filter(|name| !name.is_empty())
        .cloned();
    let selected_mob = ecs
        .mob_species_catalog()
        .get(ecs.selected_mob_species())
        .map(|species| species.name.clone());
    let player = PlayerState {
        position: eye.to_array(),
        rotation: rotation.to_array(),
        selected_block,
        selected_mob,
    };
    let tick = ecs.world.resource::<SimulationClock>().tick;
    let elapsed_seconds = ecs.world.resource::<WasmFrameContext>().elapsed_seconds;
    let spawner = ecs.world.resource::<MobSpawnerState>();
    let simulation = SimulationState {
        tick,
        elapsed_seconds: finite_or_zero(elapsed_seconds),
        mobs_seeded: spawner.seeded_once && MOBS_ARE_PERSISTED,
        next_mob_phase: spawner.next_phase,
    };
    Some(EcsCapture {
        player: is_valid_pose(&player).then_some(player),
        simulation,
        chunk_ticks: ecs
            .world
            .resource::<ChunkTickerRegistry>()
            .chunk_ticks_at(tick),
    })
}

fn restore_simulation(ecs: &mut EcsWorld, simulation: SimulationState) {
    ecs.world.resource_mut::<SimulationClock>().tick = simulation.tick;
    {
        let mut frame_context = ecs.world.resource_mut::<WasmFrameContext>();
        frame_context.tick = simulation.tick;
        frame_context.elapsed_seconds = finite_or_zero(simulation.elapsed_seconds);
    }
    let mut spawner = ecs.world.resource_mut::<MobSpawnerState>();
    spawner.seeded_once = simulation.mobs_seeded;
    spawner.next_phase = simulation.next_mob_phase;
}

fn finite_or_zero(seconds: f64) -> f64 {
    if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    }
}

fn is_valid_pose(player: &PlayerState) -> bool {
    player
        .position
        .iter()
        .all(|axis| axis.is_finite() && axis.abs() <= MAXIMUM_PLAYER_COORDINATE)
        && player.rotation.iter().all(|axis| axis.is_finite())
}
