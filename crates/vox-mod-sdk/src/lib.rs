use core::marker::PhantomData;
use core::mem::{align_of, size_of};

pub mod sampler;
pub mod sim;

pub use bytemuck::{Pod, Zeroable};
pub use vox_mod_abi::*;
pub use vox_mod_macros::{Component, ModMessage};

pub const SCRATCH_CAPACITY_BYTES: usize = 256 * 1024;
pub const CMD_CAPACITY_BYTES: usize = 64 * 1024;
pub const EVENT_CAPACITY_BYTES: usize = 64 * 1024;

#[repr(C, align(16))]
pub struct AlignedScratchBuffer {
    pub data: [u8; SCRATCH_CAPACITY_BYTES],
}

#[repr(C, align(8))]
pub struct AlignedCommandBuffer {
    pub data: [u8; CMD_CAPACITY_BYTES],
}

#[repr(C, align(8))]
pub struct AlignedEventBuffer {
    pub data: [u8; EVENT_CAPACITY_BYTES],
}

struct SdkCell<T> {
    inner: core::cell::UnsafeCell<T>,
    locked: core::sync::atomic::AtomicBool,
}

struct SdkCellGuard<'a>(&'a core::sync::atomic::AtomicBool);

impl Drop for SdkCellGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, core::sync::atomic::Ordering::Release);
    }
}

// SAFETY: Em wasm32-unknown-unknown a execucao do convidado e single-threaded; em alvos nativos de teste, o AtomicBool impede acesso mutavel concorrente ou reentrante.
unsafe impl<T> Sync for SdkCell<T> {}

impl<T> SdkCell<T> {
    const fn new(value: T) -> Self {
        Self {
            inner: core::cell::UnsafeCell::new(value),
            locked: core::sync::atomic::AtomicBool::new(false),
        }
    }

    fn with_mut<R>(&self, operation: impl FnOnce(&mut T) -> R) -> R {
        if self
            .locked
            .compare_exchange(
                false,
                true,
                core::sync::atomic::Ordering::Acquire,
                core::sync::atomic::Ordering::Relaxed,
            )
            .is_err()
        {
            panic!("acesso mutavel concorrente ou reentrante a SdkCell");
        }
        let _guard = SdkCellGuard(&self.locked);
        // SAFETY: O AtomicBool garante exclusividade de acesso durante o escopo de `operation`.
        let value = unsafe { &mut *self.inner.get() };
        operation(value)
    }

    fn with_ref<R>(&self, operation: impl FnOnce(&T) -> R) -> R {
        assert!(
            !self.locked.load(core::sync::atomic::Ordering::Acquire),
            "leitura concorrente ou reentrante durante acesso mutavel a SdkCell"
        );
        // SAFETY: Nenhum acesso mutavel esta ativo enquanto `locked` for falso.
        let value = unsafe { &*self.inner.get() };
        operation(value)
    }

    fn as_ptr(&self) -> *mut T {
        self.inner.get()
    }
}

static SCRATCH_BUF: SdkCell<AlignedScratchBuffer> = SdkCell::new(AlignedScratchBuffer {
    data: [0; SCRATCH_CAPACITY_BYTES],
});

static CMD_BUF: SdkCell<AlignedCommandBuffer> = SdkCell::new(AlignedCommandBuffer {
    data: [0; CMD_CAPACITY_BYTES],
});

static EVENT_BUF: SdkCell<AlignedEventBuffer> = SdkCell::new(AlignedEventBuffer {
    data: [0; EVENT_CAPACITY_BYTES],
});

static FRAME_HEADER: SdkCell<FrameHeader> = SdkCell::new(FrameHeader {
    dt: 0.0,
    fixed_delta_seconds: 0.0,
    elapsed_seconds: 0.0,
    tick: 0,
    world_seed: 0,
});

static CMD_CURSOR: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
static NEXT_TEMP_ENTITY_ID: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);
type SystemRunner = Box<dyn FnMut(&BatchHeader, *mut u8)>;
type EditGuardRunner = Box<dyn FnMut(&[u8]) -> EditGuardVerdict>;

static SYSTEMS: SdkCell<Vec<SystemRunner>> = SdkCell::new(Vec::new());
static GUARDS: SdkCell<Vec<EditGuardRunner>> = SdkCell::new(Vec::new());
static REFLECT_BLOB: SdkCell<Vec<u8>> = SdkCell::new(Vec::new());

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "engine")]
unsafe extern "C" {
    fn register_component(name_ptr: u32, name_len: u32, size: u32, align: u32) -> u32;
    fn register_system(
        system_id: u32,
        stage_id: u32,
        tick_period: u32,
        tick_phase: u32,
        wants_entity: u32,
        cols_ptr: u32,
        cols_len: u32,
        msg_reads_ptr: u32,
        msg_reads_len: u32,
    );
    fn register_event_routes(system_id: u32, flags: u32, rules_ptr: u32, rules_len: u32);
    fn register_message(name_ptr: u32, name_len: u32, size: u32, align: u32) -> u32;
    fn resolve_block_id(name_ptr: u32, name_len: u32) -> u32;
    fn resolve_structure_id(name_ptr: u32, name_len: u32) -> u32;
    fn flush_commands(cmd_len: u32) -> u32;
    fn voxel_get_block(x: i32, y: i32, z: i32) -> u32;
    fn voxel_get_blocks_batch(coords_ptr: u32, out_ids_ptr: u32, count: u32) -> u32;
    fn voxel_get_surface_y(x: i32, z: i32, y_from: i32) -> i32;
    fn voxel_get_entity(x: i32, y: i32, z: i32) -> u64;
    fn structure_get_entity(instance_index: u32, instance_generation: u32) -> u64;
    fn voxel_queue_set_block(x: i32, y: i32, z: i32, block_id: u32) -> u32;
    fn voxel_block_has_tag(block_id: u32, tag_hash: u64) -> u32;
    fn voxel_find_nearest_with_tag(
        x: i32,
        y: i32,
        z: i32,
        radius_xz: i32,
        radius_y: i32,
        tag_hash: u64,
        clearance_height: i32,
        out_coord_ptr: u32,
    ) -> u32;
    fn voxel_count_with_tag_in_box(
        min_x: i32,
        min_y: i32,
        min_z: i32,
        max_x: i32,
        max_y: i32,
        max_z: i32,
        tag_hash: u64,
    ) -> u32;
    fn voxel_check_clearance(
        x: i32,
        y: i32,
        z: i32,
        size_x: i32,
        size_y: i32,
        size_z: i32,
        replaceable_tag_hash: u64,
    ) -> u32;
    fn voxel_raycast(
        origin_ptr: u32,
        dir_ptr: u32,
        max_distance: f32,
        out_hit_ptr: u32,
    ) -> u32;
    fn voxel_bfs_connected(
        x: i32,
        y: i32,
        z: i32,
        max_nodes: u32,
        filter_kind: u32,
        filter_value: u64,
        out_coords_ptr: u32,
        out_capacity: u32,
    ) -> u32;
    fn spatial_query_entities_in_sphere(
        center_ptr: u32,
        radius: f32,
        filter_kind: u32,
        filter_value: u64,
        out_hits_ptr: u32,
        out_capacity: u32,
    ) -> u32;
    fn spatial_find_nearest_entity(
        center_ptr: u32,
        radius: f32,
        filter_kind: u32,
        filter_value: u64,
        out_hit_ptr: u32,
    ) -> u32;
    fn spatial_apply_radial_impulse(
        center_ptr: u32,
        radius: f32,
        impulse: f32,
        damage: f32,
    ) -> u32;
    pub fn world_detonate(
        params_ptr: u32,
    ) -> u32;
    fn audio_play(
        name_ptr: u32,
        name_len: u32,
        position_x: f32,
        position_y: f32,
        position_z: f32,
        intensity: f32,
    ) -> u32;
    fn audio_trigger_event(
        name_ptr: u32,
        name_len: u32,
        target: u32,
        position_x: f32,
        position_y: f32,
        position_z: f32,
        intensity: f32,
    ) -> u32;
    fn audio_sound_id(name_ptr: u32, name_len: u32) -> u32;
    fn audio_zone_id(name_ptr: u32, name_len: u32) -> u32;
    fn particles_emit(
        name_ptr: u32,
        name_len: u32,
        position_x: f32,
        position_y: f32,
        position_z: f32,
        velocity_x: f32,
        velocity_y: f32,
        velocity_z: f32,
        count: u32,
    ) -> u32;
    fn world_spawn_structure(
        structure_id: u32,
        anchor_x: i32,
        anchor_y: i32,
        anchor_z: i32,
        rotation_yaw: u32,
        replaceable_tag_hash: u64,
    ) -> u32;
    fn nav_request_path(
        entity_bits: u64,
        goal_x: i32,
        goal_y: i32,
        goal_z: i32,
        max_step_up: i32,
        max_safe_drop: i32,
    ) -> u32;
    fn nav_compute_context_flee(
        origin_ptr: u32,
        threat_ptr: u32,
        max_safe_drop: i32,
        out_dir_ptr: u32,
    ) -> u32;
    fn nav_reserve_voxel(
        entity_bits: u64,
        x: i32,
        y: i32,
        z: i32,
        ttl_ticks: u64,
    ) -> u32;
    fn nav_release_reservations(entity_bits: u64);
    fn world_eval_condition(x: i32, y: i32, z: i32, condition_id: u32) -> u32;
    fn register_edit_guard(guard_id: u32, event_kind: u32, rules_ptr: u32, rules_len: u32);
    fn register_chunk_ticker(desc_ptr: u32);
    fn world_fluid_get(x: i32, y: i32, z: i32, out_ptr: u32) -> u32;
    fn world_fluid_add_mass(x: i32, y: i32, z: i32, fluid_id: u32, delta_mass: i32) -> i32;
    fn world_wind_sample(x: f32, y: f32, z: f32, out_ptr: u32) -> u32;
    fn world_time_of_day() -> f32;
    fn voxel_get_provenance(x: i32, y: i32, z: i32) -> u32;
    fn log_message(level: u32, msg_ptr: u32, msg_len: u32);
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn register_component(_name_ptr: u32, _name_len: u32, _size: u32, _align: u32) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn register_system(
    _system_id: u32,
    _stage_id: u32,
    _tick_period: u32,
    _tick_phase: u32,
    _wants_entity: u32,
    _cols_ptr: u32,
    _cols_len: u32,
    _msg_reads_ptr: u32,
    _msg_reads_len: u32,
) {
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn register_event_routes(_system_id: u32, _flags: u32, _rules_ptr: u32, _rules_len: u32) {}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn register_message(_name_ptr: u32, _name_len: u32, _size: u32, _align: u32) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn resolve_block_id(_name_ptr: u32, _name_len: u32) -> u32 {
    INVALID_BLOCK_ID
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn resolve_structure_id(_name_ptr: u32, _name_len: u32) -> u32 {
    INVALID_STRUCTURE_ID
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn flush_commands(_cmd_len: u32) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_get_block(_x: i32, _y: i32, _z: i32) -> u32 {
    INVALID_BLOCK_ID
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_get_blocks_batch(_coords_ptr: u32, _out_ids_ptr: u32, _count: u32) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_get_surface_y(_x: i32, _z: i32, _y_from: i32) -> i32 {
    INVALID_SURFACE_Y
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_get_entity(_x: i32, _y: i32, _z: i32) -> u64 {
    INVALID_ENTITY_BITS
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn structure_get_entity(_instance_index: u32, _instance_generation: u32) -> u64 {
    INVALID_ENTITY_BITS
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_queue_set_block(_x: i32, _y: i32, _z: i32, _block_id: u32) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_block_has_tag(_block_id: u32, _tag_hash: u64) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_find_nearest_with_tag(
    _x: i32,
    _y: i32,
    _z: i32,
    _radius_xz: i32,
    _radius_y: i32,
    _tag_hash: u64,
    _clearance_height: i32,
    _out_coord_ptr: u32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_count_with_tag_in_box(
    _min_x: i32,
    _min_y: i32,
    _min_z: i32,
    _max_x: i32,
    _max_y: i32,
    _max_z: i32,
    _tag_hash: u64,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_check_clearance(
    _x: i32,
    _y: i32,
    _z: i32,
    _size_x: i32,
    _size_y: i32,
    _size_z: i32,
    _replaceable_tag_hash: u64,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_raycast(
    _origin_ptr: u32,
    _dir_ptr: u32,
    _max_distance: f32,
    _out_hit_ptr: u32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_bfs_connected(
    _x: i32,
    _y: i32,
    _z: i32,
    _max_nodes: u32,
    _filter_kind: u32,
    _filter_value: u64,
    _out_coords_ptr: u32,
    _out_capacity: u32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn spatial_query_entities_in_sphere(
    _center_ptr: u32,
    _radius: f32,
    _filter_kind: u32,
    _filter_value: u64,
    _out_hits_ptr: u32,
    _out_capacity: u32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn spatial_find_nearest_entity(
    _center_ptr: u32,
    _radius: f32,
    _filter_kind: u32,
    _filter_value: u64,
    _out_hit_ptr: u32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn spatial_apply_radial_impulse(
    _center_ptr: u32,
    _radius: f32,
    _impulse: f32,
    _damage: f32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn world_detonate(_params_ptr: u32) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn audio_play(
    _name_ptr: u32,
    _name_len: u32,
    _position_x: f32,
    _position_y: f32,
    _position_z: f32,
    _intensity: f32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn audio_trigger_event(
    _name_ptr: u32,
    _name_len: u32,
    _target: u32,
    _position_x: f32,
    _position_y: f32,
    _position_z: f32,
    _intensity: f32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn audio_sound_id(_name_ptr: u32, _name_len: u32) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn audio_zone_id(_name_ptr: u32, _name_len: u32) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
unsafe fn particles_emit(
    _name_ptr: u32,
    _name_len: u32,
    _position_x: f32,
    _position_y: f32,
    _position_z: f32,
    _velocity_x: f32,
    _velocity_y: f32,
    _velocity_z: f32,
    _count: u32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn world_spawn_structure(
    _structure_id: u32,
    _anchor_x: i32,
    _anchor_y: i32,
    _anchor_z: i32,
    _rotation_yaw: u32,
    _replaceable_tag_hash: u64,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn nav_request_path(
    _entity_bits: u64,
    _goal_x: i32,
    _goal_y: i32,
    _goal_z: i32,
    _max_step_up: i32,
    _max_safe_drop: i32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn nav_compute_context_flee(
    _origin_ptr: u32,
    _threat_ptr: u32,
    _max_safe_drop: i32,
    _out_dir_ptr: u32,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn nav_reserve_voxel(
    _entity_bits: u64,
    _x: i32,
    _y: i32,
    _z: i32,
    _ttl_ticks: u64,
) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn nav_release_reservations(_entity_bits: u64) {}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn world_eval_condition(_x: i32, _y: i32, _z: i32, _condition_id: u32) -> u32 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn register_edit_guard(_guard_id: u32, _event_kind: u32, _rules_ptr: u32, _rules_len: u32) {}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn register_chunk_ticker(_desc_ptr: u32) {}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn log_message(_level: u32, _msg_ptr: u32, _msg_len: u32) {}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn world_time_of_day() -> f32 {
    0.375
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn voxel_get_provenance(_x: i32, _y: i32, _z: i32) -> u32 {
    VOXEL_PROVENANCE_NATURAL
}

pub fn voxel_provenance(x: i32, y: i32, z: i32) -> u32 {
    unsafe { voxel_get_provenance(x, y, z) }
}

pub fn is_player_built(x: i32, y: i32, z: i32) -> bool {
    (voxel_provenance(x, y, z) & VOXEL_PROVENANCE_PLAYER_BUILT) != 0
}

pub fn is_structure_voxel(x: i32, y: i32, z: i32) -> bool {
    (voxel_provenance(x, y, z) & VOXEL_PROVENANCE_STRUCTURE) != 0
}

pub fn is_protected_from_nature(x: i32, y: i32, z: i32) -> bool {
    let flags = voxel_provenance(x, y, z);
    (flags & VOXEL_PROVENANCE_PLAYER_BUILT) != 0
        || ((flags & VOXEL_PROVENANCE_STRUCTURE) != 0
            && (flags & VOXEL_PROVENANCE_STRUCTURE_WEATHERING) == 0)
}

pub trait PodField: Copy + 'static {}
impl PodField for u8 {}
impl PodField for i8 {}
impl PodField for u16 {}
impl PodField for i16 {}
impl PodField for u32 {}
impl PodField for i32 {}
impl PodField for u64 {}
impl PodField for i64 {}
impl PodField for f32 {}
impl PodField for f64 {}
impl PodField for bool {}
impl PodField for VoxBool {}
impl PodField for [f32; 2] {}
impl PodField for [f32; 3] {}
impl PodField for [f32; 4] {}
impl PodField for [i32; 3] {}
impl<const N: usize> PodField for [u8; N] {}

#[derive(Clone, Copy, Debug)]
pub struct ReflectFieldEntry {
    pub name: &'static str,
    pub kind: u8,
    pub offset: u16,
    pub size: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct ReflectComponentEntry {
    pub name: &'static str,
    pub size: u32,
    pub align: u32,
    pub fields: &'static [ReflectFieldEntry],
}

pub trait Component: Sized + 'static {
    const NAME: &'static str;
    const IS_ZST: bool = size_of::<Self>() == 0;

    fn reflect_entry() -> ReflectComponentEntry {
        ReflectComponentEntry {
            name: Self::NAME,
            size: size_of::<Self>() as u32,
            align: align_of::<Self>() as u32,
            fields: &[],
        }
    }
}

pub trait ModMessage: Pod + 'static {
    const NAME: &'static str;
}

pub trait HasBlockTarget: ModMessage {
    const BLOCK_ID_OFFSET: u16;
}

pub trait HasStructureTarget: ModMessage {
    const STRUCTURE_ID_OFFSET: u16;
}

pub trait HasMobSpeciesTarget: ModMessage {
    const SPECIES_ID_OFFSET: u16;
}

pub trait HasEntityTarget: ModMessage {
    const ENTITY_BITS_OFFSET: u16;
}

impl Component for AbiTransform {
    const NAME: &'static str = COMPONENT_TRANSFORM;
}
impl Component for AbiVelocity {
    const NAME: &'static str = COMPONENT_VELOCITY;
}
impl Component for AbiVoxelPosition {
    const NAME: &'static str = COMPONENT_VOXEL_POSITION;
}
impl Component for AbiVoxelBlockId {
    const NAME: &'static str = COMPONENT_VOXEL_BLOCK_ID;
}
impl Component for AbiLastSimulatedTick {
    const NAME: &'static str = COMPONENT_LAST_SIMULATED_TICK;
}
impl Component for AbiDynamicVoxelLight {
    const NAME: &'static str = COMPONENT_DYNAMIC_VOXEL_LIGHT;
}
impl Component for AbiPlayerTag {
    const NAME: &'static str = COMPONENT_PLAYER_TAG;
    const IS_ZST: bool = true;
}
impl Component for AbiMobSpeciesId {
    const NAME: &'static str = COMPONENT_MOB_SPECIES_ID;
}
impl Component for AbiMobVitals {
    const NAME: &'static str = COMPONENT_MOB_VITALS;
}
impl Component for AbiMobBrainState {
    const NAME: &'static str = COMPONENT_MOB_BRAIN_STATE;
}
impl Component for AbiMobAnimationIntent {
    const NAME: &'static str = COMPONENT_MOB_ANIMATION_INTENT;
}
impl Component for AbiMobLocomotion {
    const NAME: &'static str = COMPONENT_MOB_LOCOMOTION;
}
impl Component for AbiMobMovementConfig {
    const NAME: &'static str = COMPONENT_MOB_MOVEMENT_CONFIG;
}
impl Component for AbiMobHerbivoreAi {
    const NAME: &'static str = COMPONENT_MOB_HERBIVORE_AI;
}
impl Component for AbiMobPerception {
    const NAME: &'static str = COMPONENT_MOB_PERCEPTION;
}
impl Component for AbiMobDiet {
    const NAME: &'static str = COMPONENT_MOB_DIET;
}
impl Component for AbiMobFear {
    const NAME: &'static str = COMPONENT_MOB_FEAR;
}
impl Component for AbiMobGroundLocomotion {
    const NAME: &'static str = COMPONENT_MOB_GROUND_LOCOMOTION;
}
impl Component for AbiMobAerialLocomotion {
    const NAME: &'static str = COMPONENT_MOB_AERIAL_LOCOMOTION;
}
impl Component for AbiMobBrainOverride {
    const NAME: &'static str = COMPONENT_MOB_BRAIN_OVERRIDE;
}
impl Component for AbiMobLifecycle {
    const NAME: &'static str = COMPONENT_MOB_LIFECYCLE;
}
impl Component for AbiMobPredation {
    const NAME: &'static str = COMPONENT_MOB_PREDATION;
}
impl Component for AbiMobHerd {
    const NAME: &'static str = COMPONENT_MOB_HERD;
}
impl Component for AbiMobNeeds {
    const NAME: &'static str = COMPONENT_MOB_NEEDS;
}
impl Component for AbiMobHome {
    const NAME: &'static str = COMPONENT_MOB_HOME;
}
impl Component for AbiMobAquaticLocomotion {
    const NAME: &'static str = COMPONENT_MOB_AQUATIC_LOCOMOTION;
}
impl Component for AbiExplosiveFuse {
    const NAME: &'static str = COMPONENT_EXPLOSIVE_FUSE;
}
impl Component for AbiFuelBurner {
    const NAME: &'static str = COMPONENT_FUEL_BURNER;
}
impl Component for AbiLightAnimator {
    const NAME: &'static str = COMPONENT_LIGHT_ANIMATOR;
}
impl Component for AbiAudioTriggerBox {
    const NAME: &'static str = COMPONENT_AUDIO_TRIGGER_BOX;
}
impl Component for AbiWindSource {
    const NAME: &'static str = COMPONENT_WIND_SOURCE;
}
impl Component for AbiWindResistance {
    const NAME: &'static str = COMPONENT_WIND_RESISTANCE;
}
impl Component for AbiStructureInstance {
    const NAME: &'static str = COMPONENT_STRUCTURE_INSTANCE;
}
impl Component for AbiSubvoxelRecipe {
    const NAME: &'static str = COMPONENT_SUBVOXEL_RECIPE;
}

pub type Transform = AbiTransform;
pub type Velocity = AbiVelocity;
pub type VoxelPosition = AbiVoxelPosition;
pub type VoxelBlockId = AbiVoxelBlockId;
pub type LastSimulatedTick = AbiLastSimulatedTick;
pub type DynamicVoxelLight = AbiDynamicVoxelLight;
pub type PlayerTag = AbiPlayerTag;
pub type MobSpeciesId = AbiMobSpeciesId;
pub type MobVitals = AbiMobVitals;
pub type MobBrainState = AbiMobBrainState;
pub type MobAnimationIntent = AbiMobAnimationIntent;
pub type MobLocomotion = AbiMobLocomotion;
pub type MobMovementConfig = AbiMobMovementConfig;
pub type MobHerbivoreAi = AbiMobHerbivoreAi;
pub type MobPerception = AbiMobPerception;
pub type MobDiet = AbiMobDiet;
pub type MobFear = AbiMobFear;
pub type MobGroundLocomotion = AbiMobGroundLocomotion;
pub type MobAerialLocomotion = AbiMobAerialLocomotion;
pub type MobBrainOverride = AbiMobBrainOverride;
pub type MobLifecycle = AbiMobLifecycle;
pub type MobPredation = AbiMobPredation;
pub type MobHerd = AbiMobHerd;
pub type MobNeeds = AbiMobNeeds;
pub type MobHome = AbiMobHome;
pub type MobAquaticLocomotion = AbiMobAquaticLocomotion;
pub type ExplosiveFuse = AbiExplosiveFuse;
pub type FuelBurner = AbiFuelBurner;
pub type LightAnimator = AbiLightAnimator;
pub type AudioTriggerBox = AbiAudioTriggerBox;
pub type WindSource = AbiWindSource;
pub type WindResistance = AbiWindResistance;
pub type StructureInstance = AbiStructureInstance;
pub type SubvoxelRecipe = AbiSubvoxelRecipe;

pub mod nav {
    use super::*;

    pub fn request_path(
        entity: EntityId,
        goal: [i32; 3],
        max_step_up: i32,
        max_safe_drop: i32,
    ) -> bool {
        unsafe {
            nav_request_path(
                entity.0,
                goal[0],
                goal[1],
                goal[2],
                max_step_up,
                max_safe_drop,
            ) != 0
        }
    }

    pub fn compute_context_flee(origin: [f32; 3], threat: [f32; 3], max_safe_drop: i32) -> [f32; 2] {
        let mut out_dir = [0.0f32; 2];
        unsafe {
            nav_compute_context_flee(
                origin.as_ptr() as u32,
                threat.as_ptr() as u32,
                max_safe_drop,
                out_dir.as_mut_ptr() as u32,
            );
        }
        out_dir
    }

    pub fn reserve_voxel(entity: EntityId, voxel: [i32; 3], ttl_ticks: u64) -> bool {
        unsafe { nav_reserve_voxel(entity.0, voxel[0], voxel[1], voxel[2], ttl_ticks) != 0 }
    }

    pub fn release_reservations(entity: EntityId) {
        unsafe {
            nav_release_reservations(entity.0);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct BlockPlacedMessage(pub BlockChangedMessage);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct BlockBrokenMessage(pub BlockChangedMessage);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ChunkLoadedMessage(pub ChunkLifecycleMessage);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ChunkUnloadedMessage(pub ChunkLifecycleMessage);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct StructureSpawnedMessage(pub StructureLifecycleMessage);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct StructureUnloadedMessage(pub StructureLifecycleMessage);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct StructureVoxelBrokenMessage(pub StructureVoxelEventMessage);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct StructureVoxelReplacedMessage(pub StructureVoxelEventMessage);

impl ModMessage for StructureSpawnedMessage {
    const NAME: &'static str = MESSAGE_STRUCTURE_SPAWNED;
}
impl ModMessage for StructureUnloadedMessage {
    const NAME: &'static str = MESSAGE_STRUCTURE_UNLOADED;
}
impl ModMessage for StructureVoxelBrokenMessage {
    const NAME: &'static str = MESSAGE_STRUCTURE_VOXEL_BROKEN;
}
impl ModMessage for StructureVoxelReplacedMessage {
    const NAME: &'static str = MESSAGE_STRUCTURE_VOXEL_REPLACED;
}

impl ModMessage for BlockPlacedMessage {
    const NAME: &'static str = MESSAGE_BLOCK_PLACED;
}
impl ModMessage for BlockBrokenMessage {
    const NAME: &'static str = MESSAGE_BLOCK_BROKEN;
}
impl ModMessage for NeighborChangedMessage {
    const NAME: &'static str = MESSAGE_NEIGHBOR_CHANGED;
}
impl HasBlockTarget for NeighborChangedMessage {
    const BLOCK_ID_OFFSET: u16 = core::mem::offset_of!(NeighborChangedMessage, block_id) as u16;
}
impl ModMessage for RandomVoxelTickMessage {
    const NAME: &'static str = MESSAGE_RANDOM_VOXEL_TICK;
}
impl HasBlockTarget for RandomVoxelTickMessage {
    const BLOCK_ID_OFFSET: u16 = core::mem::offset_of!(RandomVoxelTickMessage, block_id) as u16;
}
impl ModMessage for RandomSurfaceTickMessage {
    const NAME: &'static str = MESSAGE_RANDOM_SURFACE_TICK;
}
impl HasBlockTarget for RandomSurfaceTickMessage {
    const BLOCK_ID_OFFSET: u16 = core::mem::offset_of!(RandomSurfaceTickMessage, block_id) as u16;
}
impl ModMessage for RandomMobTickMessage {
    const NAME: &'static str = MESSAGE_RANDOM_MOB_TICK;
}
impl HasMobSpeciesTarget for RandomMobTickMessage {
    const SPECIES_ID_OFFSET: u16 = core::mem::offset_of!(RandomMobTickMessage, species_id) as u16;
}
impl HasEntityTarget for RandomMobTickMessage {
    const ENTITY_BITS_OFFSET: u16 = core::mem::offset_of!(RandomMobTickMessage, entity_bits) as u16;
}
impl ModMessage for RandomStructureTickMessage {
    const NAME: &'static str = MESSAGE_RANDOM_STRUCTURE_TICK;
}
impl HasStructureTarget for RandomStructureTickMessage {
    const STRUCTURE_ID_OFFSET: u16 =
        core::mem::offset_of!(RandomStructureTickMessage, structure_id) as u16;
}
impl HasEntityTarget for RandomStructureTickMessage {
    const ENTITY_BITS_OFFSET: u16 =
        core::mem::offset_of!(RandomStructureTickMessage, entity_bits) as u16;
}
impl ModMessage for RandomChunkTickMessage {
    const NAME: &'static str = MESSAGE_RANDOM_CHUNK_TICK;
}
impl ModMessage for MobSpawnedMessage {
    const NAME: &'static str = MESSAGE_MOB_SPAWNED;
}
impl HasMobSpeciesTarget for MobSpawnedMessage {
    const SPECIES_ID_OFFSET: u16 = core::mem::offset_of!(MobSpawnedMessage, species_id) as u16;
}
impl HasEntityTarget for MobSpawnedMessage {
    const ENTITY_BITS_OFFSET: u16 = core::mem::offset_of!(MobSpawnedMessage, entity_bits) as u16;
}
impl ModMessage for MobSpawnRefusedMessage {
    const NAME: &'static str = MESSAGE_MOB_SPAWN_REFUSED;
}
impl ModMessage for MobGrewUpMessage {
    const NAME: &'static str = MESSAGE_MOB_GREW_UP;
}
impl HasMobSpeciesTarget for MobGrewUpMessage {
    const SPECIES_ID_OFFSET: u16 = core::mem::offset_of!(MobGrewUpMessage, species_id) as u16;
}
impl HasEntityTarget for MobGrewUpMessage {
    const ENTITY_BITS_OFFSET: u16 = core::mem::offset_of!(MobGrewUpMessage, entity_bits) as u16;
}
impl ModMessage for MobDiedMessage {
    const NAME: &'static str = MESSAGE_MOB_DIED;
}
impl HasMobSpeciesTarget for MobDiedMessage {
    const SPECIES_ID_OFFSET: u16 = core::mem::offset_of!(MobDiedMessage, species_id) as u16;
}
impl HasEntityTarget for MobDiedMessage {
    const ENTITY_BITS_OFFSET: u16 = core::mem::offset_of!(MobDiedMessage, entity_bits) as u16;
}
impl ModMessage for MobAttackedMessage {
    const NAME: &'static str = MESSAGE_MOB_ATTACKED;
}
impl HasMobSpeciesTarget for MobAttackedMessage {
    const SPECIES_ID_OFFSET: u16 = core::mem::offset_of!(MobAttackedMessage, target_species_id) as u16;
}
impl HasEntityTarget for MobAttackedMessage {
    const ENTITY_BITS_OFFSET: u16 = core::mem::offset_of!(MobAttackedMessage, target_entity_bits) as u16;
}
impl ModMessage for MobAlertedMessage {
    const NAME: &'static str = MESSAGE_MOB_ALERTED;
}
impl HasMobSpeciesTarget for MobAlertedMessage {
    const SPECIES_ID_OFFSET: u16 = core::mem::offset_of!(MobAlertedMessage, species_id) as u16;
}
impl HasEntityTarget for MobAlertedMessage {
    const ENTITY_BITS_OFFSET: u16 = core::mem::offset_of!(MobAlertedMessage, entity_bits) as u16;
}
pub fn world_time_of_day_now() -> f32 {
    unsafe { world_time_of_day() }
}

impl ModMessage for WindChangedMessage {
    const NAME: &'static str = MESSAGE_WIND_CHANGED;
}

impl ModMessage for DayPhaseChangedMessage {
    const NAME: &'static str = MESSAGE_DAY_PHASE_CHANGED;
}

impl ModMessage for ChunkLoadedMessage {
    const NAME: &'static str = MESSAGE_CHUNK_LOADED;
}
impl ModMessage for ChunkUnloadedMessage {
    const NAME: &'static str = MESSAGE_CHUNK_UNLOADED;
}

impl HasBlockTarget for BlockBrokenMessage {
    const BLOCK_ID_OFFSET: u16 = core::mem::offset_of!(BlockChangedMessage, old_block_id) as u16;
}

impl HasBlockTarget for BlockPlacedMessage {
    const BLOCK_ID_OFFSET: u16 = core::mem::offset_of!(BlockChangedMessage, new_block_id) as u16;
}

impl HasStructureTarget for StructureSpawnedMessage {
    const STRUCTURE_ID_OFFSET: u16 =
        core::mem::offset_of!(StructureLifecycleMessage, structure_id) as u16;
}

impl HasStructureTarget for StructureUnloadedMessage {
    const STRUCTURE_ID_OFFSET: u16 =
        core::mem::offset_of!(StructureLifecycleMessage, structure_id) as u16;
}

impl HasStructureTarget for StructureVoxelBrokenMessage {
    const STRUCTURE_ID_OFFSET: u16 =
        core::mem::offset_of!(StructureVoxelEventMessage, structure_id) as u16;
}

impl HasBlockTarget for StructureVoxelBrokenMessage {
    const BLOCK_ID_OFFSET: u16 =
        core::mem::offset_of!(StructureVoxelEventMessage, old_block_id) as u16;
}

impl HasStructureTarget for StructureVoxelReplacedMessage {
    const STRUCTURE_ID_OFFSET: u16 =
        core::mem::offset_of!(StructureVoxelEventMessage, structure_id) as u16;
}

impl HasBlockTarget for StructureVoxelReplacedMessage {
    const BLOCK_ID_OFFSET: u16 =
        core::mem::offset_of!(StructureVoxelEventMessage, new_block_id) as u16;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    FixedEveryTick,
    FixedFast,
    FixedMedium,
    FixedSlow,
    FixedVerySlow,
    FixedCustomInterval { period: u32, phase: u32 },
    PostFixed,
}

impl Stage {
    fn to_abi(self) -> (u32, u32, u32) {
        match self {
            Self::FixedEveryTick => (STAGE_FIXED_EVERY_TICK, 1, 0),
            Self::FixedFast => (STAGE_FIXED_FAST, 3, 1),
            Self::FixedMedium => (STAGE_FIXED_MEDIUM, 10, 2),
            Self::FixedSlow => (STAGE_FIXED_SLOW, 30, 0),
            Self::FixedVerySlow => (STAGE_FIXED_VERY_SLOW, 60, 15),
            Self::FixedCustomInterval { period, phase } => {
                (STAGE_FIXED_CUSTOM_INTERVAL, period.max(1), phase)
            }
            Self::PostFixed => (STAGE_POST_FIXED, 1, 0),
        }
    }
}

pub struct With<T: Component>(PhantomData<T>);
pub struct Without<T: Component>(PhantomData<T>);

pub trait QueryFilter {
    fn collect_access(out: &mut Vec<ColumnAccess>);
}

impl QueryFilter for () {
    fn collect_access(_out: &mut Vec<ColumnAccess>) {}
}

impl<T: Component> QueryFilter for With<T> {
    fn collect_access(out: &mut Vec<ColumnAccess>) {
        out.push(ColumnAccess {
            component_handle: component_handle::<T>(),
            mode: COLUMN_ACCESS_WITH,
        });
    }
}

impl<T: Component> QueryFilter for Without<T> {
    fn collect_access(out: &mut Vec<ColumnAccess>) {
        out.push(ColumnAccess {
            component_handle: component_handle::<T>(),
            mode: COLUMN_ACCESS_WITHOUT,
        });
    }
}

macro_rules! impl_filter_tuple {
    ($($name:ident),+) => {
        impl<$($name: QueryFilter),+> QueryFilter for ($($name,)+) {
            fn collect_access(out: &mut Vec<ColumnAccess>) {
                $($name::collect_access(out);)+
            }
        }
    };
}

impl_filter_tuple!(F0);
impl_filter_tuple!(F0, F1);
impl_filter_tuple!(F0, F1, F2);
impl_filter_tuple!(F0, F1, F2, F3);

pub trait QueryItem<'a> {
    type Item;
    fn describe(wants_entity: &mut bool, cols: &mut Vec<ColumnAccess>);
    unsafe fn fetch(
        batch: &BatchHeader,
        base: *mut u8,
        row: usize,
        col_cursor: &mut usize,
    ) -> Self::Item;
}

pub trait ReadOnlyQueryItem<'a>: QueryItem<'a> {}

impl<'a> QueryItem<'a> for EntityId {
    type Item = EntityId;

    fn describe(wants_entity: &mut bool, _cols: &mut Vec<ColumnAccess>) {
        *wants_entity = true;
    }

    unsafe fn fetch(
        batch: &BatchHeader,
        base: *mut u8,
        row: usize,
        _col_cursor: &mut usize,
    ) -> Self::Item {
        let ptr = unsafe { base.add(batch.entities_offset as usize) as *const EntityId };
        unsafe { *ptr.add(row) }
    }
}

impl<'a> ReadOnlyQueryItem<'a> for EntityId {}

impl<'a, 'b, T: Component> QueryItem<'a> for &'b T {
    type Item = &'a T;

    fn describe(_wants_entity: &mut bool, cols: &mut Vec<ColumnAccess>) {
        cols.push(ColumnAccess {
            component_handle: component_handle::<T>(),
            mode: COLUMN_ACCESS_READ,
        });
    }

    unsafe fn fetch(
        batch: &BatchHeader,
        base: *mut u8,
        row: usize,
        col_cursor: &mut usize,
    ) -> Self::Item {
        let col = batch.columns[*col_cursor];
        *col_cursor += 1;
        if size_of::<T>() == 0 {
            return unsafe { &*core::ptr::NonNull::<T>::dangling().as_ptr() };
        }
        let ptr = unsafe { base.add(col.offset as usize + row * col.stride as usize) as *const T };
        unsafe { &*ptr }
    }
}

impl<'a, 'b, T: Component> ReadOnlyQueryItem<'a> for &'b T {}

impl<'a, 'b, T: Component> QueryItem<'a> for &'b mut T {
    type Item = &'a mut T;

    fn describe(_wants_entity: &mut bool, cols: &mut Vec<ColumnAccess>) {
        cols.push(ColumnAccess {
            component_handle: component_handle::<T>(),
            mode: COLUMN_ACCESS_WRITE,
        });
    }

    unsafe fn fetch(
        batch: &BatchHeader,
        base: *mut u8,
        row: usize,
        col_cursor: &mut usize,
    ) -> Self::Item {
        let col = batch.columns[*col_cursor];
        *col_cursor += 1;
        if size_of::<T>() == 0 {
            return unsafe { &mut *core::ptr::NonNull::<T>::dangling().as_ptr() };
        }
        let ptr = unsafe { base.add(col.offset as usize + row * col.stride as usize) as *mut T };
        unsafe { &mut *ptr }
    }
}

pub trait QueryTuple: for<'a> QueryTupleItem<'a> {
    fn describe(wants_entity: &mut bool, cols: &mut Vec<ColumnAccess>);
    fn row_count(batch: &BatchHeader) -> usize {
        batch.entity_count as usize
    }
    unsafe fn fetch_row<'a>(
        batch: &'a BatchHeader,
        base: *mut u8,
        row: usize,
    ) -> <Self as QueryTupleItem<'a>>::Item;
}

pub trait QueryTupleItem<'a> {
    type Item;
}

pub trait ReadOnlyQueryTuple {}

impl QueryTuple for () {
    fn describe(_wants_entity: &mut bool, _cols: &mut Vec<ColumnAccess>) {}
    unsafe fn fetch_row<'a>(_batch: &'a BatchHeader, _base: *mut u8, _row: usize) {}
}
impl<'a> QueryTupleItem<'a> for () {
    type Item = ();
}
impl ReadOnlyQueryTuple for () {}

impl<'a, T: QueryItem<'a>> QueryTupleItem<'a> for T {
    type Item = T::Item;
}

impl<T: for<'a> QueryItem<'a>> QueryTuple for T {
    fn describe(wants_entity: &mut bool, cols: &mut Vec<ColumnAccess>) {
        T::describe(wants_entity, cols);
    }

    unsafe fn fetch_row<'a>(
        batch: &'a BatchHeader,
        base: *mut u8,
        row: usize,
    ) -> <Self as QueryTupleItem<'a>>::Item {
        let mut cursor = 0usize;
        unsafe { T::fetch(batch, base, row, &mut cursor) }
    }
}

impl<T: for<'a> ReadOnlyQueryItem<'a>> ReadOnlyQueryTuple for T {}

macro_rules! impl_query_tuple {
    ($($name:ident),+) => {
        impl<'a, $($name: QueryItem<'a>),+> QueryTupleItem<'a> for ($($name,)+) {
            type Item = ($($name::Item,)+);
        }

        impl<$($name: for<'a> QueryItem<'a>),+> QueryTuple for ($($name,)+) {
            fn describe(wants_entity: &mut bool, cols: &mut Vec<ColumnAccess>) {
                $($name::describe(wants_entity, cols);)+
            }

            unsafe fn fetch_row<'a>(
                batch: &'a BatchHeader,
                base: *mut u8,
                row: usize,
            ) -> <Self as QueryTupleItem<'a>>::Item {
                let mut cursor = 0usize;
                ($(unsafe { $name::fetch(batch, base, row, &mut cursor) },)+)
            }
        }

        impl<$($name: for<'a> ReadOnlyQueryItem<'a>),+> ReadOnlyQueryTuple for ($($name,)+) {}
    };
}

impl_query_tuple!(Q0);
impl_query_tuple!(Q0, Q1);
impl_query_tuple!(Q0, Q1, Q2);
impl_query_tuple!(Q0, Q1, Q2, Q3);
impl_query_tuple!(Q0, Q1, Q2, Q3, Q4);
impl_query_tuple!(Q0, Q1, Q2, Q3, Q4, Q5);
impl_query_tuple!(Q0, Q1, Q2, Q3, Q4, Q5, Q6);
impl_query_tuple!(Q0, Q1, Q2, Q3, Q4, Q5, Q6, Q7);
impl_query_tuple!(Q0, Q1, Q2, Q3, Q4, Q5, Q6, Q7, Q8);
impl_query_tuple!(Q0, Q1, Q2, Q3, Q4, Q5, Q6, Q7, Q8, Q9);
impl_query_tuple!(Q0, Q1, Q2, Q3, Q4, Q5, Q6, Q7, Q8, Q9, Q10);
impl_query_tuple!(Q0, Q1, Q2, Q3, Q4, Q5, Q6, Q7, Q8, Q9, Q10, Q11);
impl_query_tuple!(Q0, Q1, Q2, Q3, Q4, Q5, Q6, Q7, Q8, Q9, Q10, Q11, Q12);
impl_query_tuple!(Q0, Q1, Q2, Q3, Q4, Q5, Q6, Q7, Q8, Q9, Q10, Q11, Q12, Q13);
impl_query_tuple!(
    Q0, Q1, Q2, Q3, Q4, Q5, Q6, Q7, Q8, Q9, Q10, Q11, Q12, Q13, Q14
);
impl_query_tuple!(
    Q0, Q1, Q2, Q3, Q4, Q5, Q6, Q7, Q8, Q9, Q10, Q11, Q12, Q13, Q14, Q15
);

pub struct Query<'a, Q: QueryTuple, F: QueryFilter = ()> {
    batch: &'a BatchHeader,
    base: *mut u8,
    _marker: PhantomData<(Q, F)>,
}

impl<'a, Q: QueryTuple, F: QueryFilter> Query<'a, Q, F> {
    pub fn iter(&self) -> QueryIter<'a, Q>
    where
        Q: ReadOnlyQueryTuple,
    {
        QueryIter {
            batch: self.batch,
            base: self.base,
            index: 0,
            len: self.batch.entity_count as usize,
            _marker: PhantomData,
        }
    }

    pub fn iter_mut(&mut self) -> QueryIter<'a, Q> {
        QueryIter {
            batch: self.batch,
            base: self.base,
            index: 0,
            len: self.batch.entity_count as usize,
            _marker: PhantomData,
        }
    }
}

pub struct QueryIter<'a, Q: QueryTuple> {
    batch: &'a BatchHeader,
    base: *mut u8,
    index: usize,
    len: usize,
    _marker: PhantomData<Q>,
}

impl<'a, Q: QueryTuple> Iterator for QueryIter<'a, Q> {
    type Item = <Q as QueryTupleItem<'a>>::Item;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.len {
            return None;
        }
        let row = self.index;
        self.index += 1;
        Some(unsafe { Q::fetch_row(self.batch, self.base, row) })
    }
}

pub struct Commands;

pub struct EntityCommands {
    target_kind: u8,
    target_id: u64,
}

impl Commands {
    pub fn spawn(&mut self) -> EntityCommands {
        let temp_id = next_temp_entity_id();
        push_command(
            CommandHeader {
                opcode: CMD_OP_SPAWN,
                target_kind: ENTITY_TARGET_TEMP,
                reserved: 0,
                component_or_message_handle: 0,
                target_entity: temp_id,
                payload_len: 0,
                padding: 0,
            },
            &[],
        );
        EntityCommands {
            target_kind: ENTITY_TARGET_TEMP,
            target_id: temp_id,
        }
    }

    pub fn spawn_mob(
        &mut self,
        species_name: &str,
        position: [f32; 3],
        yaw_radians: f32,
        age_seconds: f32,
    ) -> EntityCommands {
        let temp_id = next_temp_entity_id();
        let payload = AbiSpawnMobParams {
            species_name_hash: fnv1a_64_hash(species_name.as_bytes()),
            position,
            yaw_radians,
            age_seconds,
            reserved: 0,
        };
        push_command(
            CommandHeader {
                opcode: CMD_OP_SPAWN_MOB,
                target_kind: ENTITY_TARGET_TEMP,
                reserved: 0,
                component_or_message_handle: 0,
                target_entity: temp_id,
                payload_len: size_of::<AbiSpawnMobParams>() as u32,
                padding: 0,
            },
            bytemuck::bytes_of(&payload),
        );
        EntityCommands {
            target_kind: ENTITY_TARGET_TEMP,
            target_id: temp_id,
        }
    }

    pub fn spawn_adult_mob(
        &mut self,
        species_name: &str,
        position: [f32; 3],
        yaw_radians: f32,
    ) -> EntityCommands {
        self.spawn_mob(species_name, position, yaw_radians, -1.0)
    }

    pub fn entity(&mut self, entity: EntityId) -> EntityCommands {
        EntityCommands {
            target_kind: ENTITY_TARGET_REAL,
            target_id: entity.0,
        }
    }

    pub fn despawn(&mut self, entity: EntityId) {
        push_command(
            CommandHeader {
                opcode: CMD_OP_DESPAWN,
                target_kind: ENTITY_TARGET_REAL,
                reserved: 0,
                component_or_message_handle: 0,
                target_entity: entity.0,
                payload_len: 0,
                padding: 0,
            },
            &[],
        );
    }

    pub fn emit_message<M: ModMessage>(&mut self, message: M) {
        let handle = message_handle::<M>();
        let bytes = bytemuck::bytes_of(&message);
        push_command(
            CommandHeader {
                opcode: CMD_OP_EMIT_MESSAGE,
                target_kind: ENTITY_TARGET_REAL,
                reserved: 0,
                component_or_message_handle: handle,
                target_entity: 0,
                payload_len: bytes.len() as u32,
                padding: 0,
            },
            bytes,
        );
    }

    pub fn queue_set_block(&mut self, world_voxel: [i32; 3], block_id: u32) {
        let payload = VoxelCoordBatchEntry {
            x: world_voxel[0],
            y: world_voxel[1],
            z: world_voxel[2],
            padding: block_id as i32,
        };
        push_command(
            CommandHeader {
                opcode: CMD_OP_QUEUE_VOXEL_EDIT,
                target_kind: ENTITY_TARGET_REAL,
                reserved: 0,
                component_or_message_handle: block_id,
                target_entity: 0,
                payload_len: size_of::<VoxelCoordBatchEntry>() as u32,
                padding: 0,
            },
            bytemuck::bytes_of(&payload),
        );
    }
}

impl EntityCommands {
    pub fn insert<C: Component + Pod>(&mut self, component: C) -> &mut Self {
        let handle = component_handle::<C>();
        let bytes = if size_of::<C>() == 0 {
            &[]
        } else {
            bytemuck::bytes_of(&component)
        };
        push_command(
            CommandHeader {
                opcode: CMD_OP_INSERT,
                target_kind: self.target_kind,
                reserved: 0,
                component_or_message_handle: handle,
                target_entity: self.target_id,
                payload_len: bytes.len() as u32,
                padding: 0,
            },
            bytes,
        );
        self
    }

    pub fn remove<C: Component>(&mut self) -> &mut Self {
        let handle = component_handle::<C>();
        push_command(
            CommandHeader {
                opcode: CMD_OP_REMOVE,
                target_kind: self.target_kind,
                reserved: 0,
                component_or_message_handle: handle,
                target_entity: self.target_id,
                payload_len: 0,
                padding: 0,
            },
            &[],
        );
        self
    }
}

pub struct Time;
pub struct WorldInfo;

pub struct Res<T> {
    _marker: PhantomData<T>,
}

impl Res<Time> {
    pub fn dt(&self) -> f32 {
        FRAME_HEADER.with_ref(|header| header.dt)
    }

    pub fn fixed_delta_seconds(&self) -> f32 {
        FRAME_HEADER.with_ref(|header| header.fixed_delta_seconds)
    }

    pub fn elapsed_seconds(&self) -> f64 {
        FRAME_HEADER.with_ref(|header| header.elapsed_seconds)
    }

    pub fn tick(&self) -> u64 {
        FRAME_HEADER.with_ref(|header| header.tick)
    }
}

impl Res<WorldInfo> {
    pub fn seed(&self) -> u64 {
        FRAME_HEADER.with_ref(|header| header.world_seed)
    }
}

pub struct MessageReader<M: ModMessage> {
    event_bytes_len: usize,
    _marker: PhantomData<M>,
}

impl<M: ModMessage> MessageReader<M> {
    pub fn iter(&self) -> MessageIter<M> {
        MessageIter {
            handle: message_handle::<M>(),
            cursor: 0,
            end: self.event_bytes_len.min(EVENT_CAPACITY_BYTES),
            _marker: PhantomData,
        }
    }
}

pub struct MessageIter<M: ModMessage> {
    handle: u32,
    cursor: usize,
    end: usize,
    _marker: PhantomData<M>,
}

impl<M: ModMessage> Iterator for MessageIter<M> {
    type Item = M;

    fn next(&mut self) -> Option<Self::Item> {
        let header_size = size_of::<EventRecordHeader>();
        EVENT_BUF.with_ref(|event_buf| {
            let buf = &event_buf.data;
            while self.cursor + header_size <= self.end {
                let header: EventRecordHeader =
                    bytemuck::pod_read_unaligned(&buf[self.cursor..self.cursor + header_size]);
                let payload_start = self.cursor + header_size;
                let aligned_len = align_up(header.payload_len as usize, 8);
                let next_cursor = payload_start.saturating_add(aligned_len);
                if next_cursor > self.end {
                    self.cursor = self.end;
                    return None;
                }
                self.cursor = next_cursor;
                if header.message_handle == self.handle
                    && header.payload_len as usize == size_of::<M>()
                {
                    return Some(bytemuck::pod_read_unaligned(
                        &buf[payload_start..payload_start + size_of::<M>()],
                    ));
                }
            }
            None
        })
    }
}

pub struct MessageWriter<M: ModMessage> {
    _marker: PhantomData<M>,
}

impl<M: ModMessage> MessageWriter<M> {
    pub fn write(&mut self, message: M) {
        let mut commands = Commands;
        commands.emit_message(message);
    }
}

pub mod voxel {
    use super::*;

    pub fn resolve_block(name: &str) -> Option<u32> {
        let id = unsafe { resolve_block_id(name.as_ptr() as u32, name.len() as u32) };
        if id == INVALID_BLOCK_ID {
            None
        } else {
            Some(id)
        }
    }

    pub fn resolve_structure(name: &str) -> Option<u32> {
        let id = unsafe { resolve_structure_id(name.as_ptr() as u32, name.len() as u32) };
        if id == INVALID_STRUCTURE_ID {
            None
        } else {
            Some(id)
        }
    }

    pub fn get_block(x: i32, y: i32, z: i32) -> Option<u32> {
        let id = unsafe { voxel_get_block(x, y, z) };
        if id == INVALID_BLOCK_ID {
            None
        } else {
            Some(id)
        }
    }

    pub fn get_blocks_batch(coords: &[VoxelCoordBatchEntry], out_ids: &mut [u32]) -> usize {
        let count = coords.len().min(out_ids.len());
        if count == 0 {
            return 0;
        }
        unsafe {
            voxel_get_blocks_batch(
                coords.as_ptr() as u32,
                out_ids.as_mut_ptr() as u32,
                count as u32,
            ) as usize
        }
    }

    pub fn get_surface_y(x: i32, z: i32, y_from: i32) -> Option<i32> {
        let y = unsafe { voxel_get_surface_y(x, z, y_from) };
        if y == INVALID_SURFACE_Y {
            None
        } else {
            Some(y)
        }
    }

    pub fn get_entity(x: i32, y: i32, z: i32) -> Option<EntityId> {
        let bits = unsafe { voxel_get_entity(x, y, z) };
        if bits == INVALID_ENTITY_BITS {
            None
        } else {
            Some(EntityId(bits))
        }
    }

    pub fn get_structure_entity(instance_index: u32, instance_generation: u32) -> Option<EntityId> {
        let bits = unsafe { structure_get_entity(instance_index, instance_generation) };
        if bits == INVALID_ENTITY_BITS {
            None
        } else {
            Some(EntityId(bits))
        }
    }

    pub fn queue_set_block(x: i32, y: i32, z: i32, block_id: u32) -> bool {
        unsafe { voxel_queue_set_block(x, y, z, block_id) != 0 }
    }

    pub fn block_has_tag(block_id: u32, tag: &str) -> bool {
        unsafe { voxel_block_has_tag(block_id, fnv1a_64_hash(tag.as_bytes())) != 0 }
    }

    pub fn find_nearest_with_tag(
        origin: [i32; 3],
        radius_xz: i32,
        radius_y: i32,
        tag: &str,
        clearance_height: i32,
    ) -> Option<[i32; 3]> {
        let mut out = [0i32; 3];
        let found = unsafe {
            voxel_find_nearest_with_tag(
                origin[0],
                origin[1],
                origin[2],
                radius_xz,
                radius_y,
                fnv1a_64_hash(tag.as_bytes()),
                clearance_height,
                out.as_mut_ptr() as u32,
            )
        };
        if found != 0 { Some(out) } else { None }
    }

    pub fn count_with_tag_in_box(min_coord: [i32; 3], max_coord: [i32; 3], tag: &str) -> u32 {
        unsafe {
            voxel_count_with_tag_in_box(
                min_coord[0],
                min_coord[1],
                min_coord[2],
                max_coord[0],
                max_coord[1],
                max_coord[2],
                fnv1a_64_hash(tag.as_bytes()),
            )
        }
    }

    pub fn check_clearance(
        origin: [i32; 3],
        size: [i32; 3],
        replaceable_tag: Option<&str>,
    ) -> bool {
        let tag_hash = replaceable_tag
            .map(|tag| fnv1a_64_hash(tag.as_bytes()))
            .unwrap_or(0);
        unsafe {
            voxel_check_clearance(
                origin[0], origin[1], origin[2], size[0], size[1], size[2], tag_hash,
            ) != 0
        }
    }

    pub fn raycast(
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Option<VoxelRaycastHit> {
        let mut hit = VoxelRaycastHit::default();
        let found = unsafe {
            voxel_raycast(
                origin.as_ptr() as u32,
                direction.as_ptr() as u32,
                max_distance,
                (&mut hit as *mut VoxelRaycastHit) as u32,
            )
        };
        if found != 0 && hit.hit != 0 {
            Some(hit)
        } else {
            None
        }
    }

    pub fn bfs_connected(
        origin: [i32; 3],
        max_nodes: u32,
        filter_kind: u32,
        filter_value: u64,
        out_coords: &mut [VoxelCoordBatchEntry],
    ) -> usize {
        if out_coords.is_empty() {
            return 0;
        }
        unsafe {
            voxel_bfs_connected(
                origin[0],
                origin[1],
                origin[2],
                max_nodes,
                filter_kind,
                filter_value,
                out_coords.as_mut_ptr() as u32,
                out_coords.len() as u32,
            ) as usize
        }
    }
}

pub mod spatial {
    use super::*;

    pub fn query_entities_in_sphere(
        center: [f32; 3],
        radius: f32,
        filter_kind: u32,
        filter_value: u64,
        out_hits: &mut [SpatialEntityHit],
    ) -> usize {
        if out_hits.is_empty() {
            return 0;
        }
        unsafe {
            spatial_query_entities_in_sphere(
                center.as_ptr() as u32,
                radius,
                filter_kind,
                filter_value,
                out_hits.as_mut_ptr() as u32,
                out_hits.len() as u32,
            ) as usize
        }
    }

    pub fn find_nearest_entity(
        center: [f32; 3],
        radius: f32,
        filter_kind: u32,
        filter_value: u64,
    ) -> Option<SpatialEntityHit> {
        let mut hit = SpatialEntityHit::default();
        let found = unsafe {
            spatial_find_nearest_entity(
                center.as_ptr() as u32,
                radius,
                filter_kind,
                filter_value,
                (&mut hit as *mut SpatialEntityHit) as u32,
            )
        };
        if found != 0 { Some(hit) } else { None }
    }

    pub fn apply_radial_impulse(
        center: [f32; 3],
        radius: f32,
        impulse: f32,
        damage: f32,
    ) -> u32 {
        unsafe { spatial_apply_radial_impulse(center.as_ptr() as u32, radius, impulse, damage) }
    }
}

pub mod world {
    use super::*;

    pub fn eval_condition(coord: [i32; 3], condition_id: u32) -> bool {
        unsafe { world_eval_condition(coord[0], coord[1], coord[2], condition_id) != 0 }
    }

    pub fn detonate(
        center: [i32; 3],
        power: f32,
        radius: f32,
        knockback_impulse: f32,
        entity_damage: f32,
    ) -> bool {
        let params = AbiExplosiveParams {
            center,
            power,
            radius,
            knockback_impulse,
            entity_damage,
        };
        unsafe { world_detonate(&params as *const AbiExplosiveParams as u32) != 0 }
    }

    pub fn spawn_structure(
        structure_id: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        replaceable_tag_hash: u64,
    ) -> bool {
        unsafe {
            world_spawn_structure(
                structure_id,
                anchor[0],
                anchor[1],
                anchor[2],
                rotation_yaw,
                replaceable_tag_hash,
            ) != 0
        }
    }
}

pub mod audio {
    use super::*;

    pub const ANY_TARGET: u32 = u32::MAX;

    pub fn play(sound_name: &str, position: [f32; 3], intensity: f32) -> bool {
        unsafe {
            audio_play(
                sound_name.as_ptr() as u32,
                sound_name.len() as u32,
                position[0],
                position[1],
                position[2],
                intensity,
            ) != 0
        }
    }

    pub fn trigger_event(
        event_name: &str,
        target: u32,
        position: [f32; 3],
        intensity: f32,
    ) -> bool {
        unsafe {
            audio_trigger_event(
                event_name.as_ptr() as u32,
                event_name.len() as u32,
                target,
                position[0],
                position[1],
                position[2],
                intensity,
            ) != 0
        }
    }

    pub fn sound_id(sound_name: &str) -> u32 {
        unsafe { audio_sound_id(sound_name.as_ptr() as u32, sound_name.len() as u32) }
    }

    pub fn zone_id(zone_name: &str) -> u32 {
        unsafe { audio_zone_id(zone_name.as_ptr() as u32, zone_name.len() as u32) }
    }
}

pub mod particles {
    use super::*;

    pub fn emit(effect_name: &str, position: [f32; 3], velocity: [f32; 3], count: u32) -> u32 {
        unsafe {
            particles_emit(
                effect_name.as_ptr() as u32,
                effect_name.len() as u32,
                position[0],
                position[1],
                position[2],
                velocity[0],
                velocity[1],
                velocity[2],
                count,
            )
        }
    }
}

pub mod log {
    use super::log_message;

    pub fn info(message: &str) {
        unsafe { log_message(0, message.as_ptr() as u32, message.len() as u32) };
    }

    pub fn warn(message: &str) {
        unsafe { log_message(1, message.as_ptr() as u32, message.len() as u32) };
    }

    pub fn error(message: &str) {
        unsafe { log_message(2, message.as_ptr() as u32, message.len() as u32) };
    }
}

pub struct App;

pub struct EventSystemBuilder<'a, M: ModMessage> {
    app: &'a mut App,
    stage: Stage,
    flags: u32,
    message_handle: u32,
    rules: Vec<EventRouteRule>,
    _marker: PhantomData<M>,
}

impl<'a, M: ModMessage> EventSystemBuilder<'a, M> {
    pub fn in_stage(mut self, stage: Stage) -> Self {
        self.stage = stage;
        self
    }

    pub fn always_run(mut self) -> Self {
        self.flags &= !EVENT_ROUTE_FLAG_REACTIVE_ONLY;
        self
    }

    pub fn for_block(mut self, block_name: &str) -> Self
    where
        M: HasBlockTarget,
    {
        let block_id = match voxel::resolve_block(block_name) {
            Some(id) => id,
            None => {
                log::warn(block_name);
                INVALID_BLOCK_ID
            }
        };
        self.rules.push(EventRouteRule {
            message_handle: self.message_handle,
            match_kind: EVENT_MATCH_FIELD_U32,
            field_offset: M::BLOCK_ID_OFFSET,
            match_value: block_id as u64,
        });
        self
    }

    pub fn for_blocks(mut self, block_names: &[&str]) -> Self
    where
        M: HasBlockTarget,
    {
        for block_name in block_names {
            self = self.for_block(block_name);
        }
        self
    }

    pub fn for_block_tag(mut self, tag: &str) -> Self
    where
        M: HasBlockTarget,
    {
        self.rules.push(EventRouteRule {
            message_handle: self.message_handle,
            match_kind: EVENT_MATCH_BLOCK_TAG_AT_U32,
            field_offset: M::BLOCK_ID_OFFSET,
            match_value: fnv1a_64_hash(tag.as_bytes()),
        });
        self
    }

    pub fn for_block_tags(mut self, tags: &[&str]) -> Self
    where
        M: HasBlockTarget,
    {
        for tag in tags {
            self = self.for_block_tag(tag);
        }
        self
    }

    pub fn for_structure(mut self, structure_name: &str) -> Self
    where
        M: HasStructureTarget,
    {
        let structure_id = match voxel::resolve_structure(structure_name) {
            Some(id) => id,
            None => {
                log::warn(structure_name);
                INVALID_STRUCTURE_ID
            }
        };
        self.rules.push(EventRouteRule {
            message_handle: self.message_handle,
            match_kind: EVENT_MATCH_FIELD_U32,
            field_offset: M::STRUCTURE_ID_OFFSET,
            match_value: structure_id as u64,
        });
        self
    }

    pub fn for_structures(mut self, structure_names: &[&str]) -> Self
    where
        M: HasStructureTarget,
    {
        for structure_name in structure_names {
            self = self.for_structure(structure_name);
        }
        self
    }

    pub fn for_mob_tag(mut self, tag: &str) -> Self
    where
        M: HasMobSpeciesTarget,
    {
        self.rules.push(EventRouteRule {
            message_handle: self.message_handle,
            match_kind: EVENT_MATCH_MOB_TAG_AT_U32,
            field_offset: M::SPECIES_ID_OFFSET,
            match_value: fnv1a_64_hash(tag.as_bytes()),
        });
        self
    }

    pub fn for_structure_tag(mut self, tag: &str) -> Self
    where
        M: HasStructureTarget,
    {
        self.rules.push(EventRouteRule {
            message_handle: self.message_handle,
            match_kind: EVENT_MATCH_STRUCTURE_TAG_AT_U32,
            field_offset: M::STRUCTURE_ID_OFFSET,
            match_value: fnv1a_64_hash(tag.as_bytes()),
        });
        self
    }

    pub fn for_entity_with<C: Component>(mut self) -> Self
    where
        M: HasEntityTarget,
    {
        self.rules.push(EventRouteRule {
            message_handle: self.message_handle,
            match_kind: EVENT_MATCH_ENTITY_HAS_COMPONENT_AT_U64,
            field_offset: M::ENTITY_BITS_OFFSET,
            match_value: component_handle::<C>() as u64,
        });
        self
    }

    pub fn where_field_u32(mut self, field_offset: u16, value: u32) -> Self {
        self.rules.push(EventRouteRule {
            message_handle: self.message_handle,
            match_kind: EVENT_MATCH_FIELD_U32,
            field_offset,
            match_value: value as u64,
        });
        self
    }

    pub fn where_field_u64(mut self, field_offset: u16, value: u64) -> Self {
        self.rules.push(EventRouteRule {
            message_handle: self.message_handle,
            match_kind: EVENT_MATCH_FIELD_U64,
            field_offset,
            match_value: value,
        });
        self
    }

    pub fn run<Q, F, Func>(mut self, mut system: Func) -> &'a mut App
    where
        Q: QueryTuple + 'static,
        F: QueryFilter + 'static,
        Func: for<'q> FnMut(Query<'q, Q, F>, Commands, MessageReader<M>, MessageWriter<M>, Res<Time>)
            + 'static,
    {
        if self.rules.is_empty() {
            self.rules.push(EventRouteRule {
                message_handle: self.message_handle,
                match_kind: EVENT_MATCH_ANY,
                field_offset: 0,
                match_value: 0,
            });
        }
        let system_id = self.app.register_system_internal_returning_id::<Q, F, _>(
            self.stage,
            &[self.message_handle],
            move |batch, base| {
                let query = Query {
                    batch,
                    base,
                    _marker: PhantomData,
                };
                let reader = MessageReader {
                    event_bytes_len: batch.event_bytes_len as usize,
                    _marker: PhantomData,
                };
                let writer = MessageWriter {
                    _marker: PhantomData,
                };
                system(
                    query,
                    Commands,
                    reader,
                    writer,
                    Res {
                        _marker: PhantomData,
                    },
                );
            },
        );
        unsafe {
            register_event_routes(
                system_id,
                self.flags,
                self.rules.as_ptr() as u32,
                self.rules.len() as u32,
            );
        }
        self.app
    }
}

pub struct EditGuardBuilder<'a, E: Pod + 'static> {
    app: &'a mut App,
    event_kind: u32,
    rules: Vec<EventRouteRule>,
    _marker: PhantomData<E>,
}

impl<'a, E: Pod + 'static> EditGuardBuilder<'a, E> {
    pub fn for_block(mut self, block_name: &str) -> Self {
        let block_id = voxel::resolve_block(block_name).unwrap_or(INVALID_BLOCK_ID);
        self.rules.push(EventRouteRule {
            message_handle: self.event_kind,
            match_kind: EVENT_MATCH_FIELD_U32,
            field_offset: 0,
            match_value: block_id as u64,
        });
        self
    }

    pub fn for_block_tag(mut self, tag: &str) -> Self {
        self.rules.push(EventRouteRule {
            message_handle: self.event_kind,
            match_kind: EVENT_MATCH_BLOCK_TAG_AT_U32,
            field_offset: 0,
            match_value: fnv1a_64_hash(tag.as_bytes()),
        });
        self
    }

    pub fn run<Func>(self, mut handler: Func) -> &'a mut App
    where
        Func: FnMut(E) -> EditGuardVerdict + 'static,
    {
        let guard_id = GUARDS.with_mut(|guards| {
            let id = guards.len() as u32;
            guards.push(Box::new(move |bytes: &[u8]| {
                if bytes.len() < size_of::<E>() {
                    return EditGuardVerdict::allow();
                }
                let event: E = bytemuck::pod_read_unaligned(&bytes[..size_of::<E>()]);
                handler(event)
            }));
            id
        });
        unsafe {
            register_edit_guard(
                guard_id,
                self.event_kind,
                self.rules.as_ptr() as u32,
                self.rules.len() as u32,
            );
        }
        self.app
    }
}

impl App {
    pub fn register_component<C: Component>(&mut self) -> &mut Self {
        let _ = component_handle::<C>();
        append_reflect_entry(C::reflect_entry());
        self
    }

    pub fn register_message<M: ModMessage>(&mut self) -> &mut Self {
        let _ = message_handle::<M>();
        self
    }

    pub fn register_chunk_ticker(&mut self, desc: ChunkTickerDesc) -> &mut Self {
        unsafe {
            register_chunk_ticker((&desc as *const ChunkTickerDesc) as u32);
        }
        self
    }

    pub fn on_before_block_place(&mut self) -> EditGuardBuilder<'_, BeforeBlockPlaceEvent> {
        EditGuardBuilder {
            app: self,
            event_kind: GUARD_EVENT_BEFORE_BLOCK_PLACE,
            rules: Vec::new(),
            _marker: PhantomData,
        }
    }

    pub fn on_before_block_break(&mut self) -> EditGuardBuilder<'_, BeforeBlockBreakEvent> {
        EditGuardBuilder {
            app: self,
            event_kind: GUARD_EVENT_BEFORE_BLOCK_BREAK,
            rules: Vec::new(),
            _marker: PhantomData,
        }
    }

    pub fn on_event<M: ModMessage>(&mut self) -> EventSystemBuilder<'_, M> {
        let message_handle = message_handle::<M>();
        EventSystemBuilder {
            app: self,
            stage: Stage::PostFixed,
            flags: EVENT_ROUTE_FLAG_REACTIVE_ONLY,
            message_handle,
            rules: Vec::new(),
            _marker: PhantomData,
        }
    }

    pub fn add_system<Q, F, Func>(&mut self, stage: Stage, mut system: Func) -> &mut Self
    where
        Q: QueryTuple + 'static,
        F: QueryFilter + 'static,
        Func: for<'a> FnMut(Query<'a, Q, F>, Commands, Res<Time>, Res<WorldInfo>) + 'static,
    {
        self.register_system_internal::<Q, F, _>(stage, &[], move |batch, base| {
            let query = Query {
                batch,
                base,
                _marker: PhantomData,
            };
            system(
                query,
                Commands,
                Res {
                    _marker: PhantomData,
                },
                Res {
                    _marker: PhantomData,
                },
            );
        })
    }

    pub fn add_message_system<Q, F, M, Func>(&mut self, stage: Stage, mut system: Func) -> &mut Self
    where
        Q: QueryTuple + 'static,
        F: QueryFilter + 'static,
        M: ModMessage,
        Func: for<'a> FnMut(Query<'a, Q, F>, Commands, MessageReader<M>, MessageWriter<M>, Res<Time>)
            + 'static,
    {
        let msg_handle = message_handle::<M>();
        self.register_system_internal::<Q, F, _>(stage, &[msg_handle], move |batch, base| {
            let query = Query {
                batch,
                base,
                _marker: PhantomData,
            };
            let reader = MessageReader {
                event_bytes_len: batch.event_bytes_len as usize,
                _marker: PhantomData,
            };
            let writer = MessageWriter {
                _marker: PhantomData,
            };
            system(
                query,
                Commands,
                reader,
                writer,
                Res {
                    _marker: PhantomData,
                },
            );
        })
    }

    fn register_system_internal<Q, F, Runner>(
        &mut self,
        stage: Stage,
        msg_reads: &[u32],
        runner: Runner,
    ) -> &mut Self
    where
        Q: QueryTuple + 'static,
        F: QueryFilter + 'static,
        Runner: FnMut(&BatchHeader, *mut u8) + 'static,
    {
        let _ = self.register_system_internal_returning_id::<Q, F, Runner>(
            stage, msg_reads, runner,
        );
        self
    }

    fn register_system_internal_returning_id<Q, F, Runner>(
        &mut self,
        stage: Stage,
        msg_reads: &[u32],
        runner: Runner,
    ) -> u32
    where
        Q: QueryTuple + 'static,
        F: QueryFilter + 'static,
        Runner: FnMut(&BatchHeader, *mut u8) + 'static,
    {
        let mut wants_entity = false;
        let mut cols = Vec::new();
        Q::describe(&mut wants_entity, &mut cols);
        F::collect_access(&mut cols);
        validate_no_aliasing(&cols);

        let system_id = SYSTEMS.with_mut(|systems| {
            let id = systems.len() as u32;
            systems.push(Box::new(runner));
            id
        });
        let (stage_id, tick_period, tick_phase) = stage.to_abi();
        unsafe {
            register_system(
                system_id,
                stage_id,
                tick_period,
                tick_phase,
                u32::from(wants_entity),
                cols.as_ptr() as u32,
                cols.len() as u32,
                msg_reads.as_ptr() as u32,
                msg_reads.len() as u32,
            );
        }
        system_id
    }
}

pub fn component_handle<C: Component>() -> u32 {
    unsafe {
        register_component(
            C::NAME.as_ptr() as u32,
            C::NAME.len() as u32,
            size_of::<C>() as u32,
            align_of::<C>() as u32,
        )
    }
}

pub fn message_handle<M: ModMessage>() -> u32 {
    unsafe {
        register_message(
            M::NAME.as_ptr() as u32,
            M::NAME.len() as u32,
            size_of::<M>() as u32,
            align_of::<M>() as u32,
        )
    }
}

#[doc(hidden)]
pub fn runtime_run_system(system_id: u32, batch_ptr: u32) -> u32 {
    CMD_CURSOR.store(0, core::sync::atomic::Ordering::Relaxed);
    let base = batch_ptr as *mut u8;
    // SAFETY: O host WASM garante que `batch_ptr` aponta para um BatchHeader valido durante esta chamada.
    let batch = unsafe { &*(base as *const BatchHeader) };
    SYSTEMS.with_mut(|systems| {
        if let Some(runner) = systems.get_mut(system_id as usize) {
            runner(batch, base);
        }
    });
    let len = CMD_CURSOR.swap(0, core::sync::atomic::Ordering::Relaxed) as u32;
    len
}

#[doc(hidden)]
pub fn runtime_reflect_ptr() -> u32 {
    REFLECT_BLOB.with_ref(|blob| blob.as_ptr() as u32)
}

#[doc(hidden)]
pub fn runtime_reflect_len() -> u32 {
    REFLECT_BLOB.with_ref(|blob| blob.len() as u32)
}

#[doc(hidden)]
pub fn runtime_scratch_ptr() -> u32 {
    SCRATCH_BUF.as_ptr() as u32
}

#[doc(hidden)]
pub fn runtime_cmd_ptr() -> u32 {
    CMD_BUF.as_ptr() as u32
}

#[doc(hidden)]
pub fn runtime_event_ptr() -> u32 {
    EVENT_BUF.as_ptr() as u32
}

#[doc(hidden)]
pub fn runtime_frame_ptr() -> u32 {
    FRAME_HEADER.as_ptr() as u32
}

#[doc(hidden)]
pub fn runtime_eval_guard(guard_id: u32, event_ptr: u32, event_len: u32) -> u64 {
    // SAFETY: O host WASM garante que `event_ptr..event_ptr+event_len` e uma fatia legivel valida.
    let slice = unsafe { core::slice::from_raw_parts(event_ptr as *const u8, event_len as usize) };
    GUARDS.with_mut(|guards| {
        if let Some(guard) = guards.get_mut(guard_id as usize) {
            return guard(slice).pack_u64();
        }
        EditGuardVerdict::allow().pack_u64()
    })
}

fn next_temp_entity_id() -> u64 {
    NEXT_TEMP_ENTITY_ID
        .fetch_add(1, core::sync::atomic::Ordering::Relaxed)
        .max(1)
}

fn push_command(header: CommandHeader, payload: &[u8]) {
    let header_bytes = bytemuck::bytes_of(&header);
    let total_len = align_up(header_bytes.len() + payload.len(), CMD_ALIGNMENT);
    let mut cursor = CMD_CURSOR.load(core::sync::atomic::Ordering::Relaxed);
    if cursor + total_len > CMD_CAPACITY_BYTES {
        if cursor > 0 {
            // SAFETY: O host le o prefixo de `CMD_BUF` com comprimento `cursor` sem reentrar em `push_command`.
            unsafe {
                let _ = flush_commands(cursor as u32);
            }
            cursor = 0;
            CMD_CURSOR.store(0, core::sync::atomic::Ordering::Relaxed);
        }
        if total_len > CMD_CAPACITY_BYTES {
            return;
        }
    }
    CMD_BUF.with_mut(|cmd_buf| {
        let dst = &mut cmd_buf.data[cursor..cursor + total_len];
        dst[..header_bytes.len()].copy_from_slice(header_bytes);
        if !payload.is_empty() {
            dst[header_bytes.len()..header_bytes.len() + payload.len()].copy_from_slice(payload);
        }
        for byte in &mut dst[header_bytes.len() + payload.len()..] {
            *byte = 0;
        }
    });
    CMD_CURSOR.store(cursor + total_len, core::sync::atomic::Ordering::Relaxed);
}

fn validate_no_aliasing(cols: &[ColumnAccess]) {
    for (index, left) in cols.iter().enumerate() {
        if left.mode != COLUMN_ACCESS_WRITE {
            continue;
        }
        for right in cols.iter().skip(index + 1) {
            if left.component_handle == right.component_handle
                && (right.mode == COLUMN_ACCESS_READ || right.mode == COLUMN_ACCESS_WRITE)
            {
                panic!(
                    "aliasing detectado em Query para component_handle {}",
                    left.component_handle
                );
            }
        }
    }
}

fn append_reflect_entry(entry: ReflectComponentEntry) {
    REFLECT_BLOB.with_mut(|blob| {
        if blob.is_empty() {
            blob.extend_from_slice(&VOX_REFLECT_MAGIC);
            blob.extend_from_slice(&VOX_REFLECT_VERSION.to_le_bytes());
            blob.extend_from_slice(&0u32.to_le_bytes());
        }
        if blob.len() < 12 {
            return;
        }
        let current_count = u32::from_le_bytes([blob[8], blob[9], blob[10], blob[11]]);
        blob[8..12].copy_from_slice(&(current_count + 1).to_le_bytes());

        let name_bytes = entry.name.as_bytes();
        blob.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        blob.extend_from_slice(name_bytes);
        blob.extend_from_slice(&entry.size.to_le_bytes());
        blob.extend_from_slice(&entry.align.to_le_bytes());
        blob.extend_from_slice(&(entry.fields.len() as u16).to_le_bytes());
        for field in entry.fields {
            let field_bytes = field.name.as_bytes();
            blob.extend_from_slice(&(field_bytes.len() as u16).to_le_bytes());
            blob.extend_from_slice(field_bytes);
            blob.push(field.kind);
            blob.push(0);
            blob.extend_from_slice(&field.offset.to_le_bytes());
            blob.extend_from_slice(&field.size.to_le_bytes());
        }
    });
}

const fn align_up(value: usize, align: usize) -> usize {
    (value + (align - 1)) & !(align - 1)
}

#[macro_export]
macro_rules! export_mod {
    ($init_fn:path) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn mod_abi_version() -> u32 {
            $crate::ABI_VERSION
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_scratch_ptr() -> u32 {
            $crate::runtime_scratch_ptr()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_scratch_cap() -> u32 {
            $crate::SCRATCH_CAPACITY_BYTES as u32
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_cmd_ptr() -> u32 {
            $crate::runtime_cmd_ptr()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_cmd_cap() -> u32 {
            $crate::CMD_CAPACITY_BYTES as u32
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_event_ptr() -> u32 {
            $crate::runtime_event_ptr()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_event_cap() -> u32 {
            $crate::EVENT_CAPACITY_BYTES as u32
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_frame_ptr() -> u32 {
            $crate::runtime_frame_ptr()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_reflect_ptr() -> u32 {
            $crate::runtime_reflect_ptr()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_reflect_len() -> u32 {
            $crate::runtime_reflect_len()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_init() {
            let mut app = $crate::App;
            $init_fn(&mut app);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_run_system(system_id: u32, batch_ptr: u32) -> u32 {
            $crate::runtime_run_system(system_id, batch_ptr)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn mod_eval_guard(guard_id: u32, event_ptr: u32, event_len: u32) -> u64 {
            $crate::runtime_eval_guard(guard_id, event_ptr, event_len)
        }
    };
}

#[cfg(test)]
mod tests {
    extern crate self as vox_mod_sdk;
    use super::*;

    #[repr(C)]
    #[derive(Clone, Copy, Pod, Zeroable, Component)]
    #[component(name = "test_mod:counter")]
    struct TestCounter {
        value: i32,
        scale: f32,
    }

    #[test]
    fn derive_component_generates_reflection_metadata() {
        assert_eq!(TestCounter::NAME, "test_mod:counter");
        assert!(!TestCounter::IS_ZST);
        let entry = TestCounter::reflect_entry();
        assert_eq!(entry.name, "test_mod:counter");
        assert_eq!(entry.size, 8);
        assert_eq!(entry.align, 4);
        assert_eq!(entry.fields.len(), 2);
        assert_eq!(entry.fields[0].name, "value");
        assert_eq!(entry.fields[0].kind, REFLECT_KIND_I32);
        assert_eq!(entry.fields[0].offset, 0);
        assert_eq!(entry.fields[1].name, "scale");
        assert_eq!(entry.fields[1].kind, REFLECT_KIND_F32);
        assert_eq!(entry.fields[1].offset, 4);
    }

    #[repr(C)]
    #[derive(Clone, Copy, Pod, Zeroable, Component)]
    #[component(name = "test_mod:flag")]
    struct TestFlagComponent {
        enabled: VoxBool,
    }

    #[test]
    fn derive_component_supports_vox_bool_and_structure_instance() {
        let entry = TestFlagComponent::reflect_entry();
        assert_eq!(entry.name, "test_mod:flag");
        assert_eq!(entry.size, 1);
        assert_eq!(entry.fields[0].kind, REFLECT_KIND_BOOL);
        assert_eq!(StructureInstance::NAME, "vox:structure_instance");
        assert_eq!(MobSpeciesId::NAME, "vox:mob_species_id");
        assert_eq!(MobVitals::NAME, "vox:mob_vitals");
        assert_eq!(MobBrainState::NAME, "vox:mob_brain_state");
        assert_eq!(MobAnimationIntent::NAME, "vox:mob_animation_intent");
    }

    #[test]
    #[should_panic(expected = "aliasing detectado")]
    fn validate_no_aliasing_rejects_write_read_conflict() {
        let cols = [
            ColumnAccess {
                component_handle: 3,
                mode: COLUMN_ACCESS_WRITE,
            },
            ColumnAccess {
                component_handle: 3,
                mode: COLUMN_ACCESS_READ,
            },
        ];
        validate_no_aliasing(&cols);
    }

    #[test]
    fn event_target_traits_have_expected_offsets_and_builder_rules() {
        assert_eq!(BlockBrokenMessage::BLOCK_ID_OFFSET, 12);
        assert_eq!(BlockPlacedMessage::BLOCK_ID_OFFSET, 16);
        assert_eq!(StructureSpawnedMessage::STRUCTURE_ID_OFFSET, 0);
        assert_eq!(StructureUnloadedMessage::STRUCTURE_ID_OFFSET, 0);
        assert_eq!(StructureVoxelBrokenMessage::STRUCTURE_ID_OFFSET, 0);
        assert_eq!(StructureVoxelBrokenMessage::BLOCK_ID_OFFSET, 40);
        assert_eq!(StructureVoxelReplacedMessage::STRUCTURE_ID_OFFSET, 0);
        assert_eq!(StructureVoxelReplacedMessage::BLOCK_ID_OFFSET, 44);

        let mut app = App;
        let builder = app
            .on_event::<BlockBrokenMessage>()
            .for_block("inexistente:bloco")
            .for_block_tag("cactus");
        assert_eq!(builder.rules.len(), 2);
        assert_eq!(builder.rules[0].match_kind, EVENT_MATCH_FIELD_U32);
        assert_eq!(builder.rules[0].match_value, INVALID_BLOCK_ID as u64);
        assert_eq!(builder.rules[1].match_kind, EVENT_MATCH_BLOCK_TAG_AT_U32);
        assert_eq!(builder.rules[1].match_value, fnv1a_64_hash(b"cactus"));
    }
}

pub use vox_mod_abi::AbiFluidSample;

#[cfg(not(target_arch = "wasm32"))]
unsafe fn world_fluid_get(_x: i32, _y: i32, _z: i32, _out_ptr: u32) -> u32 {
    0
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn world_fluid_add_mass(
    _x: i32,
    _y: i32,
    _z: i32,
    _fluid_id: u32,
    _delta_mass: i32,
) -> i32 {
    0
}

pub fn fluid_get(x: i32, y: i32, z: i32) -> Option<AbiFluidSample> {
    let mut sample = AbiFluidSample::default();
    let ok = unsafe { world_fluid_get(x, y, z, (&mut sample as *mut AbiFluidSample) as u32) };
    if ok != 0 { Some(sample) } else { None }
}

pub use vox_mod_abi::AbiWindSample;

#[cfg(not(target_arch = "wasm32"))]
unsafe fn world_wind_sample(_x: f32, _y: f32, _z: f32, _out_ptr: u32) -> u32 {
    0
}

pub fn wind_at(position: [f32; 3]) -> Option<AbiWindSample> {
    let mut sample = AbiWindSample::default();
    let [x, y, z] = position;
    let found =
        unsafe { world_wind_sample(x, y, z, (&mut sample as *mut AbiWindSample) as u32) };
    (found != 0).then_some(sample)
}

pub fn fluid_add_mass(x: i32, y: i32, z: i32, fluid_id: u32, delta_mass: i32) -> i32 {
    unsafe { world_fluid_add_mass(x, y, z, fluid_id, delta_mass) }
}
