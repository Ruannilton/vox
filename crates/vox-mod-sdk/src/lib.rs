use core::marker::PhantomData;
use core::mem::{align_of, size_of};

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

struct SdkCell<T>(core::cell::UnsafeCell<T>);
unsafe impl<T> Sync for SdkCell<T> {}

impl<T> SdkCell<T> {
    const fn new(value: T) -> Self {
        Self(core::cell::UnsafeCell::new(value))
    }

    #[allow(clippy::mut_from_ref)]
    unsafe fn get_mut(&self) -> &mut T {
        unsafe { &mut *self.0.get() }
    }

    unsafe fn get_ref(&self) -> &T {
        unsafe { &*self.0.get() }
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

static CMD_CURSOR: SdkCell<usize> = SdkCell::new(0);
static NEXT_TEMP_ENTITY_ID: SdkCell<u64> = SdkCell::new(1);
static SYSTEMS: SdkCell<Vec<Box<dyn FnMut(&BatchHeader, *mut u8)>>> = SdkCell::new(Vec::new());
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
unsafe fn log_message(_level: u32, _msg_ptr: u32, _msg_len: u32) {}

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
impl Component for AbiStructureInstance {
    const NAME: &'static str = COMPONENT_STRUCTURE_INSTANCE;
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
pub type StructureInstance = AbiStructureInstance;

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
        let temp_id = unsafe {
            let next = NEXT_TEMP_ENTITY_ID.get_mut();
            let id = *next;
            *next = id.wrapping_add(1).max(1);
            id
        };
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
        unsafe { FRAME_HEADER.get_ref().dt }
    }

    pub fn fixed_delta_seconds(&self) -> f32 {
        unsafe { FRAME_HEADER.get_ref().fixed_delta_seconds }
    }

    pub fn elapsed_seconds(&self) -> f64 {
        unsafe { FRAME_HEADER.get_ref().elapsed_seconds }
    }

    pub fn tick(&self) -> u64 {
        unsafe { FRAME_HEADER.get_ref().tick }
    }
}

impl Res<WorldInfo> {
    pub fn seed(&self) -> u64 {
        unsafe { FRAME_HEADER.get_ref().world_seed }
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
        let buf = unsafe { &EVENT_BUF.get_ref().data };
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
            if header.message_handle == self.handle && header.payload_len as usize == size_of::<M>()
            {
                return Some(bytemuck::pod_read_unaligned(
                    &buf[payload_start..payload_start + size_of::<M>()],
                ));
            }
        }
        None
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

        let system_id = unsafe {
            let systems = SYSTEMS.get_mut();
            let id = systems.len() as u32;
            systems.push(Box::new(runner));
            id
        };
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
    unsafe {
        *CMD_CURSOR.get_mut() = 0;
        let base = batch_ptr as *mut u8;
        let batch = &*(base as *const BatchHeader);
        if let Some(runner) = SYSTEMS.get_mut().get_mut(system_id as usize) {
            runner(batch, base);
        }
        let cursor = CMD_CURSOR.get_mut();
        let len = *cursor as u32;
        *cursor = 0;
        len
    }
}

#[doc(hidden)]
pub fn runtime_reflect_ptr() -> u32 {
    unsafe { REFLECT_BLOB.get_ref().as_ptr() as u32 }
}

#[doc(hidden)]
pub fn runtime_reflect_len() -> u32 {
    unsafe { REFLECT_BLOB.get_ref().len() as u32 }
}

#[doc(hidden)]
pub fn runtime_scratch_ptr() -> u32 {
    SCRATCH_BUF.0.get() as u32
}

#[doc(hidden)]
pub fn runtime_cmd_ptr() -> u32 {
    CMD_BUF.0.get() as u32
}

#[doc(hidden)]
pub fn runtime_event_ptr() -> u32 {
    EVENT_BUF.0.get() as u32
}

#[doc(hidden)]
pub fn runtime_frame_ptr() -> u32 {
    FRAME_HEADER.0.get() as u32
}

fn push_command(header: CommandHeader, payload: &[u8]) {
    let header_bytes = bytemuck::bytes_of(&header);
    let total_len = align_up(header_bytes.len() + payload.len(), CMD_ALIGNMENT);
    unsafe {
        let cursor = CMD_CURSOR.get_mut();
        if *cursor + total_len > CMD_CAPACITY_BYTES {
            if *cursor > 0 {
                let _ = flush_commands(*cursor as u32);
                *cursor = 0;
            }
            if total_len > CMD_CAPACITY_BYTES {
                return;
            }
        }
        let cmd_buf = CMD_BUF.get_mut();
        let dst = &mut cmd_buf.data[*cursor..*cursor + total_len];
        dst[..header_bytes.len()].copy_from_slice(header_bytes);
        if !payload.is_empty() {
            dst[header_bytes.len()..header_bytes.len() + payload.len()].copy_from_slice(payload);
        }
        for byte in &mut dst[header_bytes.len() + payload.len()..] {
            *byte = 0;
        }
        *cursor += total_len;
    }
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
    unsafe {
        let blob = REFLECT_BLOB.get_mut();
        if blob.is_empty() {
            blob.extend_from_slice(&VOX_REFLECT_MAGIC);
            blob.extend_from_slice(&VOX_REFLECT_VERSION.to_le_bytes());
            blob.extend_from_slice(&0u32.to_le_bytes());
        }
        let current_count = u32::from_le_bytes(blob[8..12].try_into().unwrap());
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
    }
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
