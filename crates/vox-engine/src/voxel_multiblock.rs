use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use vox_vpack::{
    BiomeStructureEntry, CompiledNoiseGraphs, MAX_STRUCTURE_EXTENT_XZ, NOISE_GRAPH_INVALID_ID,
    STRUCTURE_CELL_SIZE, STRUCTURE_EVENT_ON_BROKEN, STRUCTURE_EVENT_ON_REPLACED,
    STRUCTURE_EVENT_ON_SPAWN, STRUCTURE_EVENT_ON_TICK, STRUCTURE_FLAG_RANDOM_YAW,
    STRUCTURE_KIND_PROCEDURAL, STRUCTURE_KIND_STATIC, StructureDefinition, StructurePaletteEntry,
    StructureParam, structure_cell_candidate, structure_rotate_local_coordinate,
    worldgen_column_cpu, worldgen_column_topographic_cpu,
};

use crate::voxel_assets::VoxelAssets;
use crate::voxel_edit::voxel_chunk_and_index;
use crate::voxel_engine::GenerationTask;
use crate::voxel_types::{
    BLOCK_DEFINITION_FLAG_TRANSPARENT, BiomeDefinition, BiomeGlobals, BiomeNoiseLayer,
    BlockDefinition, CHUNK_SIZE, COARSE_CHUNKS_PER_BATCH, ChunkCoordinate, CoarseStampJob,
    MAX_COARSE_STAMP_CELLS_PER_BATCH, MAX_STAMP_EDITS_PER_BATCH, MeshTemplate, NEIGHBOR_OFFSETS,
    StampChunkJob, TEMPLATE_FLAG_FULL_CUBE, VpackWasmModule, pack_voxel_edit,
};
use crate::wasm_runtime::{
    DEFAULT_WASM_GENERATE_FUEL, WasmInvocationContext, WasmModRuntime, WasmStructureHandler,
};

pub const MULTIBLOCK_HANDLE_INVALID: MultiblockHandle = MultiblockHandle {
    index: u32::MAX,
    generation: 0,
};
pub const STRUCTURE_HANDLER_INVALID: StructureHandlerId = StructureHandlerId(u32::MAX);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StructureHandlerId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MultiblockHandle {
    pub index: u32,
    pub generation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AabbI32 {
    pub min_point: [i32; 3],
    pub max_point: [i32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultiblockEventKind {
    Spawned,
    VoxelBroken,
    VoxelReplaced,
    Tick,
}

#[derive(Clone, Copy, Debug)]
pub struct MultiblockEvent {
    pub kind: MultiblockEventKind,
    pub handle: MultiblockHandle,
    pub world_voxel: [i32; 3],
    pub old_block_id: u16,
    pub new_block_id: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct MultiblockVoxelEntry {
    pub world_voxel: [i32; 3],
    pub block_id: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct PendingVoxelMutation {
    pub world_voxel: [i32; 3],
    pub block_id: u16,
}

pub struct MultiblockAssetsView {
    pub structure_definitions: Vec<StructureDefinition>,
    pub structure_handlers: Vec<String>,
    pub structure_palette_entries: Vec<StructurePaletteEntry>,
    pub structure_params: Vec<StructureParam>,
    pub structure_voxels: Vec<u32>,
    pub biome_structures: Vec<BiomeStructureEntry>,
    pub biome_globals: BiomeGlobals,
    pub biomes: Vec<BiomeDefinition>,
    pub biome_layers: Vec<BiomeNoiseLayer>,
    pub compiled_noise_graphs: CompiledNoiseGraphs,
    pub can_use_cpu_worldgen_parity: bool,
    pub registry: Vec<BlockDefinition>,
    pub templates: Vec<MeshTemplate>,
    pub block_names: Vec<String>,
}

impl MultiblockAssetsView {
    pub fn from_voxel_assets(assets: &VoxelAssets) -> Self {
        Self {
            structure_definitions: assets.structure_definitions.clone(),
            structure_handlers: assets.structure_handlers.clone(),
            structure_palette_entries: assets.structure_palette_entries.clone(),
            structure_params: assets.structure_params.clone(),
            structure_voxels: assets.structure_voxels.clone(),
            biome_structures: assets.biome_structures.clone(),
            biome_globals: assets.biomes.globals,
            biomes: assets.biomes.biomes.clone(),
            biome_layers: assets.biomes.layers.clone(),
            compiled_noise_graphs: assets.compiled_noise_graphs.clone(),
            can_use_cpu_worldgen_parity: assets.can_use_cpu_worldgen_parity,
            registry: assets.registry.clone(),
            templates: assets.templates.clone(),
            block_names: assets.block_names.clone(),
        }
    }

    pub fn palette_block(&self, definition_index: u32, key: &str) -> Option<u16> {
        let definition = self.structure_definitions.get(definition_index as usize)?;
        let start = definition.palette_offset as usize;
        let end = start + (definition.palette_count as usize);
        if end > self.structure_palette_entries.len() {
            return None;
        }
        for entry in &self.structure_palette_entries[start..end] {
            let len = (entry.key_length as usize).min(entry.key.len());
            if let Ok(entry_key) = std::str::from_utf8(&entry.key[..len])
                && entry_key == key
            {
                return Some(entry.block_id as u16);
            }
        }
        None
    }

    pub fn param(&self, definition_index: u32, key: &str, default_value: f32) -> f32 {
        let Some(definition) = self.structure_definitions.get(definition_index as usize) else {
            return default_value;
        };
        let start = definition.param_offset as usize;
        let end = start + (definition.param_count as usize);
        if end > self.structure_params.len() {
            return default_value;
        }
        for param in &self.structure_params[start..end] {
            let len = (param.key_length as usize).min(param.key.len());
            if let Ok(param_key) = std::str::from_utf8(&param.key[..len])
                && param_key == key
            {
                return param.value;
            }
        }
        default_value
    }

    fn is_coarse_opaque_full_cube(&self, block_id: u16) -> bool {
        if block_id == 0 || (block_id as usize) >= self.registry.len() {
            return false;
        }
        let block_definition = self.registry[block_id as usize];
        if (block_definition.flags & BLOCK_DEFINITION_FLAG_TRANSPARENT) != 0 {
            return false;
        }
        let template_index = block_definition.mesh_template_index as usize;
        if template_index >= self.templates.len() {
            return false;
        }
        (self.templates[template_index].flags & TEMPLATE_FLAG_FULL_CUBE) != 0
    }
}

pub struct MultiblockContext<'a> {
    pub handle: MultiblockHandle,
    pub definition_index: u32,
    pub anchor: [i32; 3],
    pub rotation_yaw: u32,
    pub instance_seed: u32,
    pub is_generating: bool,
    pub assets: &'a MultiblockAssetsView,
    pub emit_buffer: Option<&'a mut Vec<MultiblockVoxelEntry>>,
}

impl MultiblockContext<'_> {
    pub fn palette_block(&self, key: &str) -> Option<u16> {
        self.assets.palette_block(self.definition_index, key)
    }

    pub fn param(&self, key: &str, default_value: f32) -> f32 {
        self.assets.param(self.definition_index, key, default_value)
    }
}

pub struct OwnedMultiblockCallbackContext {
    pub handle: MultiblockHandle,
    pub definition_index: u32,
    pub anchor: [i32; 3],
    pub rotation_yaw: u32,
    pub instance_seed: u32,
}

pub type StructureGenerateFn = fn(&mut MultiblockContext<'_>);
pub type StructureEventFn = fn(&OwnedMultiblockCallbackContext, MultiblockEvent);
pub type StructureUnloadFn = fn(&OwnedMultiblockCallbackContext);

#[derive(Clone, Copy, Default)]
pub struct NativeStructureHandler {
    pub on_generate: Option<StructureGenerateFn>,
    pub on_event: Option<StructureEventFn>,
    pub on_unload: Option<StructureUnloadFn>,
}

#[derive(Clone)]
pub enum StructureHandler {
    Native(NativeStructureHandler),
    Wasm(WasmStructureHandler),
}

pub enum DispatchedEventTarget {
    Native(StructureEventFn),
    Wasm {
        handler: WasmStructureHandler,
        context: WasmInvocationContext,
    },
}

pub struct DispatchedMultiblockEvent {
    pub target: DispatchedEventTarget,
    pub callback_context: OwnedMultiblockCallbackContext,
    pub event: MultiblockEvent,
}

pub enum DispatchedUnloadTarget {
    Native(StructureUnloadFn),
    Wasm {
        handler: WasmStructureHandler,
        context: WasmInvocationContext,
    },
}

pub struct DispatchedMultiblockUnload {
    pub target: DispatchedUnloadTarget,
    pub callback_context: OwnedMultiblockCallbackContext,
}

pub struct MultiblockHeader {
    pub generation: u32,
    pub active: bool,
    pub definition_index: u32,
    pub handler_id: StructureHandlerId,
    pub event_mask: u32,
    pub flags: u32,
    pub anchor: [i32; 3],
    pub rotation_yaw: u32,
    pub instance_seed: u32,
    pub cell_coord: [i32; 2],
    pub has_cell_coord: bool,
    pub bounds: AabbI32,
    pub voxel_count: u32,
    pub active_chunk_count: u32,
    pub next_tick_ms: u64,
    pub tick_interval_ms: u32,
    pub state_words: [u64; 4],
    pub occupancy_bits: Vec<u64>,
    pub local_blocks: HashMap<[i32; 3], u16>,
    pub intersecting_chunks: Vec<ChunkCoordinate>,
}

struct CellBlueprint {
    has_structure: bool,
    definition_index: u32,
    anchor: [i32; 3],
    rotation_yaw: u32,
    instance_seed: u32,
    voxels: Vec<MultiblockVoxelEntry>,
    full_stamps: HashMap<ChunkCoordinate, Vec<u32>>,
    coarse_stamps: HashMap<ChunkCoordinate, Vec<u32>>,
}

pub struct MultiblockRegistry {
    pub assets: MultiblockAssetsView,
    init_instant: Instant,
    pub instances: Vec<MultiblockHeader>,
    free_indices: Vec<u32>,
    pub voxel_to_mb: HashMap<[i32; 3], MultiblockHandle>,
    pub chunk_to_mbs: HashMap<ChunkCoordinate, Vec<MultiblockHandle>>,
    active_chunks_set: HashSet<ChunkCoordinate>,
    pub pending_chunk_mutations: HashMap<ChunkCoordinate, Vec<PendingVoxelMutation>>,
    cell_blueprints: HashMap<[i32; 2], CellBlueprint>,
    cell_column_cache: HashMap<[i32; 2], (u32, u32)>,
    cell_to_handle: HashMap<[i32; 2], MultiblockHandle>,
    event_queue: Vec<MultiblockEvent>,
    handlers: Vec<StructureHandler>,
    handler_names: HashMap<String, StructureHandlerId>,
    wasm_runtime: Option<WasmModRuntime>,
    bfs_queue: VecDeque<[i32; 3]>,
    bfs_visited: HashSet<[i32; 3]>,
    pub active_instance_count: i64,
    pub pending_mutation_count: i64,
}

pub fn multiblock_emit_voxel(
    context: &mut MultiblockContext<'_>,
    relative_offset: [i32; 3],
    block_id: u16,
) {
    if !context.is_generating || block_id == 0 {
        return;
    }
    if let Some(buffer) = context.emit_buffer.as_deref_mut() {
        buffer.push(MultiblockVoxelEntry {
            world_voxel: [
                context.anchor[0] + relative_offset[0],
                context.anchor[1] + relative_offset[1],
                context.anchor[2] + relative_offset[2],
            ],
            block_id,
        });
    }
}

impl MultiblockRegistry {
    pub fn new(assets: MultiblockAssetsView) -> Self {
        Self {
            assets,
            init_instant: Instant::now(),
            instances: Vec::new(),
            free_indices: Vec::new(),
            voxel_to_mb: HashMap::new(),
            chunk_to_mbs: HashMap::new(),
            active_chunks_set: HashSet::new(),
            pending_chunk_mutations: HashMap::new(),
            cell_blueprints: HashMap::new(),
            cell_column_cache: HashMap::new(),
            cell_to_handle: HashMap::new(),
            event_queue: Vec::new(),
            handlers: Vec::new(),
            handler_names: HashMap::new(),
            wasm_runtime: None,
            bfs_queue: VecDeque::new(),
            bfs_visited: HashSet::new(),
            active_instance_count: 0,
            pending_mutation_count: 0,
        }
    }

    pub fn register_handler(
        &mut self,
        name: &str,
        handler: StructureHandler,
    ) -> StructureHandlerId {
        if let Some(&existing_id) = self.handler_names.get(name) {
            self.handlers[existing_id.0 as usize] = handler;
            return existing_id;
        }
        let handler_id = StructureHandlerId(self.handlers.len() as u32);
        self.handlers.push(handler);
        self.handler_names.insert(name.to_owned(), handler_id);
        handler_id
    }

    pub fn register_wasm_modules(&mut self, modules: &[VpackWasmModule]) -> usize {
        if modules.is_empty() {
            return 0;
        }
        if self.wasm_runtime.is_none() {
            match WasmModRuntime::new() {
                Ok(runtime) => self.wasm_runtime = Some(runtime),
                Err(error) => {
                    tracing::error!("Falha ao inicializar WasmModRuntime: {}", error);
                    return 0;
                }
            }
        }
        let mut compiled_handlers = Vec::with_capacity(modules.len());
        if let Some(runtime) = self.wasm_runtime.as_ref() {
            for module in modules {
                match runtime.compile_handler(&module.handler_name, &module.wasm_bytes) {
                    Ok(handler) => {
                        compiled_handlers.push((module.handler_name.clone(), handler));
                    }
                    Err(error) => {
                        tracing::error!(
                            "Falha ao carregar modulo wasm '{}': {}",
                            module.handler_name,
                            error
                        );
                    }
                }
            }
        }
        let registered_count = compiled_handlers.len();
        for (handler_name, handler) in compiled_handlers {
            self.register_handler(&handler_name, StructureHandler::Wasm(handler));
        }
        registered_count
    }

    pub fn spawn(
        &mut self,
        definition_index: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        instance_seed: u32,
        handler_override: StructureHandlerId,
    ) -> (MultiblockHandle, Vec<PendingVoxelMutation>) {
        let definition = self
            .assets
            .structure_definitions
            .get(definition_index as usize)
            .copied();

        let mut resolved_handler_id = handler_override;
        if resolved_handler_id == STRUCTURE_HANDLER_INVALID
            && let Some(handler_name) = self
                .assets
                .structure_handlers
                .get(definition_index as usize)
            && !handler_name.is_empty()
            && let Some(id) = self.resolve_handler_id(handler_name)
        {
            resolved_handler_id = id;
        }
        let resolved_handler = if resolved_handler_id != STRUCTURE_HANDLER_INVALID {
            self.handlers.get(resolved_handler_id.0 as usize).cloned()
        } else {
            None
        };

        let mut emitted_voxels = Vec::new();
        if let Some(def) = definition {
            if def.kind == STRUCTURE_KIND_STATIC {
                emit_static_voxels(&self.assets, def, anchor, rotation_yaw, &mut emitted_voxels);
            } else if let Some(handler) = resolved_handler {
                self.invoke_generate_handler(
                    &handler,
                    definition_index,
                    anchor,
                    rotation_yaw,
                    instance_seed,
                    &mut emitted_voxels,
                );
            }
        } else if let Some(handler) = resolved_handler {
            self.invoke_generate_handler(
                &handler,
                definition_index,
                anchor,
                rotation_yaw,
                instance_seed,
                &mut emitted_voxels,
            );
        }

        let (event_mask, flags, tick_interval_ms) = definition
            .map(|d| (d.event_mask, d.flags, d.tick_interval_ms))
            .unwrap_or((0, 0, 0));

        let handle = self.create_instance(
            definition_index,
            resolved_handler_id,
            event_mask,
            flags,
            tick_interval_ms,
            anchor,
            rotation_yaw,
            instance_seed,
            [0, 0],
            false,
            &emitted_voxels,
        );

        let mut immediate_edits = Vec::new();
        if handle != MULTIBLOCK_HANDLE_INVALID {
            for entry in &emitted_voxels {
                let (chunk_coord, _) = voxel_chunk_and_index(entry.world_voxel);
                if self.active_chunks_set.contains(&chunk_coord) {
                    immediate_edits.push(PendingVoxelMutation {
                        world_voxel: entry.world_voxel,
                        block_id: entry.block_id,
                    });
                } else {
                    self.record_pending_mutation(chunk_coord, entry.world_voxel, entry.block_id);
                }
            }
        }
        (handle, immediate_edits)
    }

    pub fn set_voxel(
        &mut self,
        handle: MultiblockHandle,
        world_voxel: [i32; 3],
        block_id: u16,
    ) -> (bool, Option<PendingVoxelMutation>) {
        if !self.is_handle_valid(handle) {
            return (false, None);
        }
        let (chunk_coord, _) = voxel_chunk_and_index(world_voxel);
        let index = handle.index as usize;

        if block_id == 0 {
            if self.instances[index]
                .local_blocks
                .remove(&world_voxel)
                .is_some()
            {
                self.instances[index].voxel_count =
                    self.instances[index].voxel_count.saturating_sub(1);
                set_occupancy_bit(&mut self.instances[index], world_voxel, false);
                if self.voxel_to_mb.get(&world_voxel).copied() == Some(handle) {
                    self.voxel_to_mb.remove(&world_voxel);
                }
            }
        } else {
            let existed = self.instances[index]
                .local_blocks
                .insert(world_voxel, block_id)
                .is_some();
            if !existed {
                self.instances[index].voxel_count += 1;
            }
            if !aabb_contains(self.instances[index].bounds, world_voxel) {
                expand_bounds_and_rebuild_occupancy(&mut self.instances[index], world_voxel);
            } else {
                set_occupancy_bit(&mut self.instances[index], world_voxel, true);
            }
            self.voxel_to_mb.insert(world_voxel, handle);
            self.ensure_chunk_link(index, handle, chunk_coord);
        }

        if self.active_chunks_set.contains(&chunk_coord) {
            (
                true,
                Some(PendingVoxelMutation {
                    world_voxel,
                    block_id,
                }),
            )
        } else {
            self.record_pending_mutation(chunk_coord, world_voxel, block_id);
            (true, None)
        }
    }

    pub fn remove_voxel(
        &mut self,
        handle: MultiblockHandle,
        world_voxel: [i32; 3],
    ) -> (bool, Option<PendingVoxelMutation>) {
        self.set_voxel(handle, world_voxel, 0)
    }

    pub fn get_voxel(&self, handle: MultiblockHandle, world_voxel: [i32; 3]) -> Option<u16> {
        if !self.is_handle_valid(handle) {
            return None;
        }
        self.instances[handle.index as usize]
            .local_blocks
            .get(&world_voxel)
            .copied()
    }

    pub fn schedule_tick(&mut self, handle: MultiblockHandle, delay_ms: u32) {
        if !self.is_handle_valid(handle) {
            return;
        }
        let now_ms = self.now_ms();
        self.instances[handle.index as usize].next_tick_ms = now_ms + (delay_ms as u64);
    }

    pub fn find_disconnected_bfs6(
        &mut self,
        handle: MultiblockHandle,
        root_voxels: &[[i32; 3]],
    ) -> Vec<[i32; 3]> {
        let _zone = vox_tracy::zone_span("multiblock_bfs6");
        if !self.is_handle_valid(handle) {
            return Vec::new();
        }
        let index = handle.index as usize;
        if self.instances[index].local_blocks.is_empty() {
            return Vec::new();
        }

        self.bfs_queue.clear();
        self.bfs_visited.clear();

        for &root in root_voxels {
            if self.instances[index].local_blocks.contains_key(&root)
                && self.bfs_visited.insert(root)
            {
                self.bfs_queue.push_back(root);
            }
        }

        while let Some(current) = self.bfs_queue.pop_front() {
            for offset in NEIGHBOR_OFFSETS {
                let neighbor = [
                    current[0] + offset[0],
                    current[1] + offset[1],
                    current[2] + offset[2],
                ];
                if self.instances[index].local_blocks.contains_key(&neighbor)
                    && self.bfs_visited.insert(neighbor)
                {
                    self.bfs_queue.push_back(neighbor);
                }
            }
        }

        self.instances[index]
            .local_blocks
            .keys()
            .copied()
            .filter(|coord| !self.bfs_visited.contains(coord))
            .collect()
    }

    pub fn drain_gameplay_events(&mut self) -> Vec<DispatchedMultiblockEvent> {
        let _zone = vox_tracy::zone_span("multiblock_gameplay_update");
        vox_tracy::plot_f64("mb_active_instances", self.active_instance_count as f64);
        vox_tracy::plot_f64("mb_tracked_voxels", self.voxel_to_mb.len() as f64);
        vox_tracy::plot_f64(
            "mb_pending_chunk_mutations",
            self.pending_mutation_count as f64,
        );
        let now_ms = self.now_ms();
        for (index, header) in self.instances.iter_mut().enumerate() {
            if !header.active {
                continue;
            }
            if (header.event_mask & STRUCTURE_EVENT_ON_TICK) == 0 {
                continue;
            }
            if header.next_tick_ms == 0 || now_ms < header.next_tick_ms {
                continue;
            }
            let handle = MultiblockHandle {
                index: index as u32,
                generation: header.generation,
            };
            self.event_queue.push(MultiblockEvent {
                kind: MultiblockEventKind::Tick,
                handle,
                world_voxel: header.anchor,
                old_block_id: 0,
                new_block_id: 0,
            });
            header.next_tick_ms = if header.tick_interval_ms > 0 {
                now_ms + (header.tick_interval_ms as u64)
            } else {
                0
            };
        }

        let mut dispatched = Vec::new();
        let queued = std::mem::take(&mut self.event_queue);
        for event in queued {
            if !self.is_handle_valid(event.handle) {
                continue;
            }
            let header = &self.instances[event.handle.index as usize];
            if header.handler_id == STRUCTURE_HANDLER_INVALID {
                continue;
            }
            let definition_index = header.definition_index;
            let anchor = header.anchor;
            let rotation_yaw = header.rotation_yaw;
            let instance_seed = header.instance_seed;
            let Some(handler) = self.handlers.get(header.handler_id.0 as usize) else {
                continue;
            };
            let target = match handler {
                StructureHandler::Native(native) => {
                    let Some(event_fn) = native.on_event else {
                        continue;
                    };
                    DispatchedEventTarget::Native(event_fn)
                }
                StructureHandler::Wasm(wasm_handler) => {
                    if !wasm_handler.has_on_event() {
                        continue;
                    }
                    let local_voxels = header.local_blocks.clone();
                    DispatchedEventTarget::Wasm {
                        handler: wasm_handler.clone(),
                        context: self.build_wasm_invocation_context(
                            definition_index,
                            anchor,
                            rotation_yaw,
                            instance_seed,
                            local_voxels,
                        ),
                    }
                }
            };
            dispatched.push(DispatchedMultiblockEvent {
                target,
                callback_context: OwnedMultiblockCallbackContext {
                    handle: event.handle,
                    definition_index,
                    anchor,
                    rotation_yaw,
                    instance_seed,
                },
                event,
            });
        }
        dispatched
    }

    pub fn on_chunk_activated(&mut self, coordinate: ChunkCoordinate) -> Vec<PendingVoxelMutation> {
        if self.active_chunks_set.insert(coordinate)
            && let Some(handles) = self.chunk_to_mbs.get(&coordinate).cloned()
        {
            for handle in handles {
                if self.is_handle_valid(handle) {
                    self.instances[handle.index as usize].active_chunk_count += 1;
                }
            }
        }
        if let Some(mutations) = self.pending_chunk_mutations.remove(&coordinate) {
            self.pending_mutation_count -= mutations.len() as i64;
            mutations
        } else {
            Vec::new()
        }
    }

    pub fn on_chunk_unloaded(
        &mut self,
        coordinate: ChunkCoordinate,
    ) -> Vec<DispatchedMultiblockUnload> {
        let mut unload_callbacks = Vec::new();
        if self.active_chunks_set.remove(&coordinate)
            && let Some(handles) = self.chunk_to_mbs.get(&coordinate).cloned()
        {
            for handle in handles {
                if !self.is_handle_valid(handle) {
                    continue;
                }
                let index = handle.index as usize;
                self.instances[index].active_chunk_count =
                    self.instances[index].active_chunk_count.saturating_sub(1);
                if self.instances[index].active_chunk_count == 0 {
                    let handler_id = self.instances[index].handler_id;
                    let definition_index = self.instances[index].definition_index;
                    let anchor = self.instances[index].anchor;
                    let rotation_yaw = self.instances[index].rotation_yaw;
                    let instance_seed = self.instances[index].instance_seed;
                    if handler_id != STRUCTURE_HANDLER_INVALID
                        && let Some(handler) = self.handlers.get(handler_id.0 as usize)
                    {
                        let target = match handler {
                            StructureHandler::Native(native) => {
                                native.on_unload.map(DispatchedUnloadTarget::Native)
                            }
                            StructureHandler::Wasm(wasm_handler) => {
                                if wasm_handler.has_on_unload() {
                                    let local_voxels = self.instances[index].local_blocks.clone();
                                    Some(DispatchedUnloadTarget::Wasm {
                                        handler: wasm_handler.clone(),
                                        context: self.build_wasm_invocation_context(
                                            definition_index,
                                            anchor,
                                            rotation_yaw,
                                            instance_seed,
                                            local_voxels,
                                        ),
                                    })
                                } else {
                                    None
                                }
                            }
                        };
                        if let Some(target) = target {
                            unload_callbacks.push(DispatchedMultiblockUnload {
                                target,
                                callback_context: OwnedMultiblockCallbackContext {
                                    handle,
                                    definition_index,
                                    anchor,
                                    rotation_yaw,
                                    instance_seed,
                                },
                            });
                        }
                    }
                    self.destroy_instance(handle);
                }
            }
        }
        unload_callbacks
    }

    pub fn on_external_voxel_edit(&mut self, world_voxel: [i32; 3], new_block_id: u32) {
        let Some(&handle) = self.voxel_to_mb.get(&world_voxel) else {
            return;
        };
        if !self.is_handle_valid(handle) {
            self.voxel_to_mb.remove(&world_voxel);
            return;
        }
        let index = handle.index as usize;
        let Some(&old_block_id) = self.instances[index].local_blocks.get(&world_voxel) else {
            self.voxel_to_mb.remove(&world_voxel);
            return;
        };
        let new_block_u16 = new_block_id as u16;
        let (event_kind, event_flag) = if new_block_u16 == 0 {
            (MultiblockEventKind::VoxelBroken, STRUCTURE_EVENT_ON_BROKEN)
        } else {
            (
                MultiblockEventKind::VoxelReplaced,
                STRUCTURE_EVENT_ON_REPLACED,
            )
        };

        if new_block_u16 == 0 {
            self.instances[index].local_blocks.remove(&world_voxel);
            self.voxel_to_mb.remove(&world_voxel);
            set_occupancy_bit(&mut self.instances[index], world_voxel, false);
            self.instances[index].voxel_count = self.instances[index].voxel_count.saturating_sub(1);
        } else {
            self.instances[index]
                .local_blocks
                .insert(world_voxel, new_block_u16);
            set_occupancy_bit(&mut self.instances[index], world_voxel, true);
        }

        if (self.instances[index].event_mask & event_flag) != 0 {
            self.event_queue.push(MultiblockEvent {
                kind: event_kind,
                handle,
                world_voxel,
                old_block_id,
                new_block_id: new_block_u16,
            });
        }
    }

    pub fn collect_missing_cell_columns(
        &mut self,
        chunk_coords: &[ChunkCoordinate],
    ) -> Vec<([i32; 2], [i32; 2])> {
        if self.assets.structure_definitions.is_empty() || self.assets.biome_structures.is_empty() {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        let mut missing = Vec::new();
        for &coord in chunk_coords {
            let chunk_origin_x = coord[0] * CHUNK_SIZE;
            let chunk_origin_z = coord[2] * CHUNK_SIZE;
            let min_cell_x =
                (chunk_origin_x - MAX_STRUCTURE_EXTENT_XZ as i32).div_euclid(STRUCTURE_CELL_SIZE);
            let max_cell_x = (chunk_origin_x + CHUNK_SIZE - 1 + MAX_STRUCTURE_EXTENT_XZ as i32)
                .div_euclid(STRUCTURE_CELL_SIZE);
            let min_cell_z =
                (chunk_origin_z - MAX_STRUCTURE_EXTENT_XZ as i32).div_euclid(STRUCTURE_CELL_SIZE);
            let max_cell_z = (chunk_origin_z + CHUNK_SIZE - 1 + MAX_STRUCTURE_EXTENT_XZ as i32)
                .div_euclid(STRUCTURE_CELL_SIZE);
            for cell_x in min_cell_x..=max_cell_x {
                for cell_z in min_cell_z..=max_cell_z {
                    let cell_coord = [cell_x, cell_z];
                    if self.cell_blueprints.contains_key(&cell_coord)
                        || self.cell_column_cache.contains_key(&cell_coord)
                        || !seen.insert(cell_coord)
                    {
                        continue;
                    }
                    let candidate =
                        structure_cell_candidate(self.assets.biome_globals.semente, cell_x, cell_z);
                    let anchor_x = cell_x * STRUCTURE_CELL_SIZE + candidate.local_x;
                    let anchor_z = cell_z * STRUCTURE_CELL_SIZE + candidate.local_z;
                    if self.assets.can_use_cpu_worldgen_parity {
                        let column = evaluate_column_cpu(&self.assets, anchor_x, anchor_z);
                        self.cell_column_cache.insert(cell_coord, column);
                    } else {
                        missing.push((cell_coord, [anchor_x, anchor_z]));
                    }
                }
            }
        }
        missing
    }

    pub fn insert_probed_cell_columns(&mut self, probed: &[([i32; 2], u32, u32)]) {
        for &(cell_coord, height, biome_index) in probed {
            self.cell_column_cache
                .insert(cell_coord, (height, biome_index));
        }
    }

    pub fn build_full_batch_stamps(
        &mut self,
        ring_index: usize,
        chunks_per_batch: usize,
        tasks: &[GenerationTask],
        full_stamp_jobs_ptr: *mut StampChunkJob,
        full_stamp_edits_ptr: *mut u32,
    ) -> u32 {
        let _zone = vox_tracy::zone_span("multiblock_stamp_build_full");
        if self.assets.structure_definitions.is_empty() || self.assets.biome_structures.is_empty() {
            return 0;
        }
        let job_base = ring_index * chunks_per_batch;
        let edit_base = ring_index * MAX_STAMP_EDITS_PER_BATCH;
        let mut stamp_job_count = 0u32;
        let mut edit_cursor = 0usize;

        for (task_index, task) in tasks.iter().enumerate() {
            let chunk_origin = [
                task.coordinate[0] * CHUNK_SIZE,
                task.coordinate[1] * CHUNK_SIZE,
                task.coordinate[2] * CHUNK_SIZE,
            ];
            let min_cell_x =
                (chunk_origin[0] - MAX_STRUCTURE_EXTENT_XZ as i32).div_euclid(STRUCTURE_CELL_SIZE);
            let max_cell_x = (chunk_origin[0] + CHUNK_SIZE - 1 + MAX_STRUCTURE_EXTENT_XZ as i32)
                .div_euclid(STRUCTURE_CELL_SIZE);
            let min_cell_z =
                (chunk_origin[2] - MAX_STRUCTURE_EXTENT_XZ as i32).div_euclid(STRUCTURE_CELL_SIZE);
            let max_cell_z = (chunk_origin[2] + CHUNK_SIZE - 1 + MAX_STRUCTURE_EXTENT_XZ as i32)
                .div_euclid(STRUCTURE_CELL_SIZE);

            let first_local_edit = edit_cursor;
            let mut task_edit_count = 0usize;

            for cell_x in min_cell_x..=max_cell_x {
                for cell_z in min_cell_z..=max_cell_z {
                    let cell_coord = [cell_x, cell_z];
                    self.ensure_cell_blueprint(cell_coord);
                    let edits_opt = self
                        .cell_blueprints
                        .get(&cell_coord)
                        .filter(|bp| bp.has_structure)
                        .and_then(|bp| bp.full_stamps.get(&task.coordinate))
                        .filter(|edits| !edits.is_empty())
                        .cloned();
                    if let Some(edits) = edits_opt {
                        self.ensure_cell_instance(cell_coord);
                        for packed_edit in edits {
                            if edit_cursor >= MAX_STAMP_EDITS_PER_BATCH {
                                break;
                            }
                            unsafe {
                                *full_stamp_edits_ptr.add(edit_base + edit_cursor) = packed_edit;
                            }
                            edit_cursor += 1;
                            task_edit_count += 1;
                        }
                    }
                }
            }

            if task_edit_count > 0 {
                unsafe {
                    *full_stamp_jobs_ptr.add(job_base + (stamp_job_count as usize)) =
                        StampChunkJob {
                            batch_chunk_index: task_index as u32,
                            mirror_ring_slot: task.mirror_ring_slot,
                            first_edit: (edit_base + first_local_edit) as u32,
                            edit_count: task_edit_count as u32,
                        };
                }
                stamp_job_count += 1;
            }
        }
        stamp_job_count
    }

    pub fn build_coarse_batch_stamps(
        &mut self,
        ring_index: usize,
        tasks: &[(ChunkCoordinate, u32, u32)],
        coarse_stamp_jobs_ptr: *mut CoarseStampJob,
        coarse_stamp_cells_ptr: *mut u32,
    ) -> u32 {
        let _zone = vox_tracy::zone_span("multiblock_stamp_build_coarse");
        if self.assets.structure_definitions.is_empty() || self.assets.biome_structures.is_empty() {
            return 0;
        }
        let job_base = ring_index * COARSE_CHUNKS_PER_BATCH;
        let cell_base = ring_index * MAX_COARSE_STAMP_CELLS_PER_BATCH;
        let mut stamp_job_count = 0u32;
        let mut cell_cursor = 0usize;

        for &(coordinate, storage_slot_index, source_full_slot) in tasks {
            if source_full_slot != u32::MAX {
                continue;
            }
            let chunk_origin = [
                coordinate[0] * CHUNK_SIZE,
                coordinate[1] * CHUNK_SIZE,
                coordinate[2] * CHUNK_SIZE,
            ];
            let min_cell_x =
                (chunk_origin[0] - MAX_STRUCTURE_EXTENT_XZ as i32).div_euclid(STRUCTURE_CELL_SIZE);
            let max_cell_x = (chunk_origin[0] + CHUNK_SIZE - 1 + MAX_STRUCTURE_EXTENT_XZ as i32)
                .div_euclid(STRUCTURE_CELL_SIZE);
            let min_cell_z =
                (chunk_origin[2] - MAX_STRUCTURE_EXTENT_XZ as i32).div_euclid(STRUCTURE_CELL_SIZE);
            let max_cell_z = (chunk_origin[2] + CHUNK_SIZE - 1 + MAX_STRUCTURE_EXTENT_XZ as i32)
                .div_euclid(STRUCTURE_CELL_SIZE);

            let first_local_cell = cell_cursor;
            let mut task_cell_count = 0usize;

            for cell_x in min_cell_x..=max_cell_x {
                for cell_z in min_cell_z..=max_cell_z {
                    let cell_coord = [cell_x, cell_z];
                    self.ensure_cell_blueprint(cell_coord);
                    if let Some(cells) = self
                        .cell_blueprints
                        .get(&cell_coord)
                        .filter(|bp| bp.has_structure)
                        .and_then(|bp| bp.coarse_stamps.get(&coordinate))
                    {
                        for &packed_cell in cells {
                            if cell_cursor >= MAX_COARSE_STAMP_CELLS_PER_BATCH {
                                break;
                            }
                            unsafe {
                                *coarse_stamp_cells_ptr.add(cell_base + cell_cursor) = packed_cell;
                            }
                            cell_cursor += 1;
                            task_cell_count += 1;
                        }
                    }
                }
            }

            if task_cell_count > 0 {
                unsafe {
                    *coarse_stamp_jobs_ptr.add(job_base + (stamp_job_count as usize)) =
                        CoarseStampJob {
                            storage_slot_index,
                            first_cell: (cell_base + first_local_cell) as u32,
                            cell_count: task_cell_count as u32,
                            padding: 0,
                        };
                }
                stamp_job_count += 1;
            }
        }
        stamp_job_count
    }

    fn now_ms(&self) -> u64 {
        1 + (self.init_instant.elapsed().as_millis() as u64)
    }

    fn is_handle_valid(&self, handle: MultiblockHandle) -> bool {
        if handle.index == u32::MAX || (handle.index as usize) >= self.instances.len() {
            return false;
        }
        let header = &self.instances[handle.index as usize];
        header.active && header.generation == handle.generation
    }

    fn ensure_chunk_link(
        &mut self,
        header_index: usize,
        handle: MultiblockHandle,
        chunk_coord: ChunkCoordinate,
    ) {
        if self.instances[header_index]
            .intersecting_chunks
            .contains(&chunk_coord)
        {
            return;
        }
        self.instances[header_index]
            .intersecting_chunks
            .push(chunk_coord);
        if self.active_chunks_set.contains(&chunk_coord) {
            self.instances[header_index].active_chunk_count += 1;
        }
        self.chunk_to_mbs
            .entry(chunk_coord)
            .or_default()
            .push(handle);
    }

    fn record_pending_mutation(
        &mut self,
        chunk_coord: ChunkCoordinate,
        world_voxel: [i32; 3],
        block_id: u16,
    ) {
        let list = self.pending_chunk_mutations.entry(chunk_coord).or_default();
        for existing in list.iter_mut() {
            if existing.world_voxel == world_voxel {
                existing.block_id = block_id;
                return;
            }
        }
        list.push(PendingVoxelMutation {
            world_voxel,
            block_id,
        });
        self.pending_mutation_count += 1;
    }

    #[allow(clippy::too_many_arguments)]
    fn create_instance(
        &mut self,
        definition_index: u32,
        handler_id: StructureHandlerId,
        event_mask: u32,
        flags: u32,
        tick_interval_ms: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        instance_seed: u32,
        cell_coord: [i32; 2],
        has_cell_coord: bool,
        voxels: &[MultiblockVoxelEntry],
    ) -> MultiblockHandle {
        let (slot_index, generation) = if let Some(slot) = self.free_indices.pop() {
            let next_generation = self.instances[slot as usize].generation + 1;
            (slot, next_generation)
        } else {
            let slot = self.instances.len() as u32;
            self.instances.push(MultiblockHeader {
                generation: 0,
                active: false,
                definition_index: 0,
                handler_id: STRUCTURE_HANDLER_INVALID,
                event_mask: 0,
                flags: 0,
                anchor: [0; 3],
                rotation_yaw: 0,
                instance_seed: 0,
                cell_coord: [0; 2],
                has_cell_coord: false,
                bounds: AabbI32 {
                    min_point: [0; 3],
                    max_point: [0; 3],
                },
                voxel_count: 0,
                active_chunk_count: 0,
                next_tick_ms: 0,
                tick_interval_ms: 0,
                state_words: [0; 4],
                occupancy_bits: Vec::new(),
                local_blocks: HashMap::new(),
                intersecting_chunks: Vec::new(),
            });
            (slot, 1)
        };

        let mut bounds = AabbI32 {
            min_point: anchor,
            max_point: anchor,
        };
        if let Some(first) = voxels.first() {
            bounds.min_point = first.world_voxel;
            bounds.max_point = first.world_voxel;
            for entry in &voxels[1..] {
                for axis in 0..3 {
                    bounds.min_point[axis] = bounds.min_point[axis].min(entry.world_voxel[axis]);
                    bounds.max_point[axis] = bounds.max_point[axis].max(entry.world_voxel[axis]);
                }
            }
        }

        let now_ms = self.now_ms();
        let next_tick = if (event_mask & STRUCTURE_EVENT_ON_TICK) != 0 && tick_interval_ms > 0 {
            now_ms + (tick_interval_ms as u64)
        } else {
            0
        };

        self.instances[slot_index as usize] = MultiblockHeader {
            generation,
            active: true,
            definition_index,
            handler_id,
            event_mask,
            flags,
            anchor,
            rotation_yaw,
            instance_seed,
            cell_coord,
            has_cell_coord,
            bounds,
            voxel_count: 0,
            active_chunk_count: 0,
            next_tick_ms: next_tick,
            tick_interval_ms,
            state_words: [0; 4],
            occupancy_bits: Vec::new(),
            local_blocks: HashMap::with_capacity(voxels.len().max(8)),
            intersecting_chunks: Vec::new(),
        };

        let handle = MultiblockHandle {
            index: slot_index,
            generation,
        };
        for entry in voxels {
            if entry.block_id == 0 {
                continue;
            }
            let existed = self.instances[slot_index as usize]
                .local_blocks
                .insert(entry.world_voxel, entry.block_id)
                .is_some();
            if !existed {
                self.instances[slot_index as usize].voxel_count += 1;
            }
            self.voxel_to_mb.insert(entry.world_voxel, handle);
            let (chunk_coord, _) = voxel_chunk_and_index(entry.world_voxel);
            self.ensure_chunk_link(slot_index as usize, handle, chunk_coord);
        }
        rebuild_occupancy_bits(&mut self.instances[slot_index as usize]);

        if has_cell_coord {
            self.cell_to_handle.insert(cell_coord, handle);
        }
        self.active_instance_count += 1;

        if (event_mask & STRUCTURE_EVENT_ON_SPAWN) != 0 {
            self.event_queue.push(MultiblockEvent {
                kind: MultiblockEventKind::Spawned,
                handle,
                world_voxel: anchor,
                old_block_id: 0,
                new_block_id: 0,
            });
        }
        handle
    }

    fn destroy_instance(&mut self, handle: MultiblockHandle) {
        if !self.is_handle_valid(handle) {
            return;
        }
        let index = handle.index as usize;
        let local_coords: Vec<[i32; 3]> =
            self.instances[index].local_blocks.keys().copied().collect();
        for voxel_coord in local_coords {
            if self.voxel_to_mb.get(&voxel_coord).copied() == Some(handle) {
                self.voxel_to_mb.remove(&voxel_coord);
            }
        }
        let chunks = std::mem::take(&mut self.instances[index].intersecting_chunks);
        for chunk_coord in chunks {
            if let Some(handles) = self.chunk_to_mbs.get_mut(&chunk_coord) {
                handles.retain(|&h| h != handle);
                if handles.is_empty() {
                    self.chunk_to_mbs.remove(&chunk_coord);
                }
            }
        }
        if self.instances[index].has_cell_coord {
            self.cell_to_handle
                .remove(&self.instances[index].cell_coord);
        }
        self.instances[index].occupancy_bits.clear();
        self.instances[index].local_blocks.clear();
        self.instances[index].active = false;
        self.instances[index].generation += 1;
        self.free_indices.push(handle.index);
        self.active_instance_count -= 1;
    }

    fn ensure_cell_blueprint(&mut self, cell_coord: [i32; 2]) {
        if self.cell_blueprints.contains_key(&cell_coord) {
            return;
        }
        let candidate = structure_cell_candidate(
            self.assets.biome_globals.semente,
            cell_coord[0],
            cell_coord[1],
        );
        let anchor_x = cell_coord[0] * STRUCTURE_CELL_SIZE + candidate.local_x;
        let anchor_z = cell_coord[1] * STRUCTURE_CELL_SIZE + candidate.local_z;
        let (terrain_y_u32, biome_index) =
            if let Some(&cached) = self.cell_column_cache.get(&cell_coord) {
                cached
            } else {
                evaluate_column_cpu(&self.assets, anchor_x, anchor_z)
            };
        let terrain_y = terrain_y_u32 as i32;

        let mut selected = false;
        let mut selected_structure_index = 0u32;
        if let Some(biome) = self.assets.biomes.get(biome_index as usize) {
            let first_entry = biome.packed_structures & 0xFFFF;
            let entry_count = (biome.packed_structures >> 16) & 0xFFFF;
            if entry_count > 0
                && ((first_entry + entry_count) as usize) <= self.assets.biome_structures.len()
            {
                let mut accumulated_chance = 0u32;
                for offset in 0..entry_count {
                    let entry = self.assets.biome_structures[(first_entry + offset) as usize];
                    if terrain_y < entry.min_terrain_y || terrain_y > entry.max_terrain_y {
                        continue;
                    }
                    accumulated_chance += entry.spawn_chance_per_mille;
                    if candidate.roll_per_mille < accumulated_chance {
                        selected = true;
                        selected_structure_index = entry.structure_index;
                        break;
                    }
                }
            }
        }

        let mut blueprint = CellBlueprint {
            has_structure: false,
            definition_index: 0,
            anchor: [0; 3],
            rotation_yaw: 0,
            instance_seed: 0,
            voxels: Vec::new(),
            full_stamps: HashMap::new(),
            coarse_stamps: HashMap::new(),
        };

        if selected
            && let Some(&definition) = self
                .assets
                .structure_definitions
                .get(selected_structure_index as usize)
        {
            let rotation_yaw = if (definition.flags & STRUCTURE_FLAG_RANDOM_YAW) != 0 {
                candidate.rotation_steps
            } else {
                0
            };
            let anchor = [anchor_x, terrain_y, anchor_z];
            let mut emitted_voxels = Vec::new();
            if definition.kind == STRUCTURE_KIND_STATIC {
                emit_static_voxels(
                    &self.assets,
                    definition,
                    anchor,
                    rotation_yaw,
                    &mut emitted_voxels,
                );
            } else if definition.kind == STRUCTURE_KIND_PROCEDURAL {
                let resolved_handler = self
                    .assets
                    .structure_handlers
                    .get(selected_structure_index as usize)
                    .and_then(|name| self.resolve_handler_id(name))
                    .and_then(|id| self.handlers.get(id.0 as usize))
                    .cloned();
                if let Some(handler) = resolved_handler {
                    self.invoke_generate_handler(
                        &handler,
                        selected_structure_index,
                        anchor,
                        rotation_yaw,
                        candidate.cell_hash,
                        &mut emitted_voxels,
                    );
                }
            }
            if !emitted_voxels.is_empty() {
                blueprint = build_cell_blueprint(
                    &self.assets,
                    selected_structure_index,
                    anchor,
                    rotation_yaw,
                    candidate.cell_hash,
                    emitted_voxels,
                );
            }
        }

        self.cell_blueprints.insert(cell_coord, blueprint);
    }

    fn ensure_cell_instance(&mut self, cell_coord: [i32; 2]) {
        if let Some(&existing_handle) = self.cell_to_handle.get(&cell_coord) {
            if self.is_handle_valid(existing_handle) {
                return;
            }
            self.cell_to_handle.remove(&cell_coord);
        }
        let Some(bp) = self.cell_blueprints.get(&cell_coord) else {
            return;
        };
        let definition_index = bp.definition_index;
        let anchor = bp.anchor;
        let rotation_yaw = bp.rotation_yaw;
        let instance_seed = bp.instance_seed;
        let voxels = bp.voxels.clone();
        let Some(&definition) = self
            .assets
            .structure_definitions
            .get(definition_index as usize)
        else {
            return;
        };
        let handler_id = self
            .assets
            .structure_handlers
            .get(definition_index as usize)
            .and_then(|name| self.resolve_handler_id(name))
            .unwrap_or(STRUCTURE_HANDLER_INVALID);
        self.create_instance(
            definition_index,
            handler_id,
            definition.event_mask,
            definition.flags,
            definition.tick_interval_ms,
            anchor,
            rotation_yaw,
            instance_seed,
            cell_coord,
            true,
            &voxels,
        );
    }

    fn resolve_handler_id(&self, handler_name: &str) -> Option<StructureHandlerId> {
        if let Some(&id) = self.handler_names.get(handler_name) {
            return Some(id);
        }
        if !handler_name.contains(':') {
            let suffix = format!(":{}", handler_name);
            let mut matched = None;
            for (registered_name, &id) in &self.handler_names {
                if registered_name.ends_with(&suffix) {
                    if matched.is_some() {
                        return None;
                    }
                    matched = Some(id);
                }
            }
            return matched;
        }
        None
    }

    fn build_wasm_invocation_context(
        &self,
        definition_index: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        instance_seed: u32,
        local_voxels: HashMap<[i32; 3], u16>,
    ) -> WasmInvocationContext {
        let mut palette = HashMap::new();
        let mut params = HashMap::new();
        let mut block_ids = HashMap::new();
        for (index, block_name) in self.assets.block_names.iter().enumerate() {
            let block_id = index as u16;
            block_ids.insert(block_name.clone(), block_id);
            if let Some((_, short_name)) = block_name.split_once(':') {
                block_ids.entry(short_name.to_owned()).or_insert(block_id);
            }
        }
        let mut anchor_offset = [0; 3];
        if let Some(&definition) = self
            .assets
            .structure_definitions
            .get(definition_index as usize)
        {
            anchor_offset = definition.anchor_offset;
            let palette_start = definition.palette_offset as usize;
            let palette_end = palette_start + definition.palette_count as usize;
            if palette_end <= self.assets.structure_palette_entries.len() {
                for entry in &self.assets.structure_palette_entries[palette_start..palette_end] {
                    let key_length = (entry.key_length as usize).min(entry.key.len());
                    if let Ok(key) = std::str::from_utf8(&entry.key[..key_length]) {
                        palette.insert(key.to_owned(), entry.block_id as u16);
                    }
                }
            }
            let param_start = definition.param_offset as usize;
            let param_end = param_start + definition.param_count as usize;
            if param_end <= self.assets.structure_params.len() {
                for param in &self.assets.structure_params[param_start..param_end] {
                    let key_length = (param.key_length as usize).min(param.key.len());
                    if let Ok(key) = std::str::from_utf8(&param.key[..key_length]) {
                        params.insert(key.to_owned(), param.value);
                    }
                }
            }
        }
        WasmInvocationContext {
            anchor,
            anchor_offset,
            rotation_yaw,
            instance_seed,
            palette,
            params,
            local_voxels,
            block_ids,
        }
    }

    fn invoke_generate_handler(
        &self,
        handler: &StructureHandler,
        definition_index: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        instance_seed: u32,
        emitted_voxels: &mut Vec<MultiblockVoxelEntry>,
    ) {
        match handler {
            StructureHandler::Native(native) => {
                if let Some(gen_proc) = native.on_generate {
                    let mut ctx = MultiblockContext {
                        handle: MULTIBLOCK_HANDLE_INVALID,
                        definition_index,
                        anchor,
                        rotation_yaw,
                        instance_seed,
                        is_generating: true,
                        assets: &self.assets,
                        emit_buffer: Some(emitted_voxels),
                    };
                    gen_proc(&mut ctx);
                }
            }
            StructureHandler::Wasm(wasm_handler) => {
                let context = self.build_wasm_invocation_context(
                    definition_index,
                    anchor,
                    rotation_yaw,
                    instance_seed,
                    HashMap::new(),
                );
                match wasm_handler.invoke_generate(context, DEFAULT_WASM_GENERATE_FUEL) {
                    Ok(voxels) => {
                        for (world_voxel, block_id) in voxels {
                            emitted_voxels.push(MultiblockVoxelEntry {
                                world_voxel,
                                block_id,
                            });
                        }
                    }
                    Err(error) => {
                        tracing::warn!(
                            "Wasm mod_on_generate '{}' falhou: {}",
                            wasm_handler.handler_name(),
                            error
                        );
                    }
                }
            }
        }
    }
}

fn emit_static_voxels(
    assets: &MultiblockAssetsView,
    definition: StructureDefinition,
    anchor: [i32; 3],
    rotation_yaw: u32,
    out_voxels: &mut Vec<MultiblockVoxelEntry>,
) {
    let size_x = definition.size[0];
    let size_y = definition.size[1];
    let size_z = definition.size[2];
    let total = (size_x as u64) * (size_y as u64) * (size_z as u64);
    if (definition.voxel_offset as u64) + total > (assets.structure_voxels.len() as u64) {
        return;
    }
    for y in 0..size_y {
        for z in 0..size_z {
            for x in 0..size_x {
                let linear_index =
                    (definition.voxel_offset + (y * size_z + z) * size_x + x) as usize;
                let block_id = assets.structure_voxels[linear_index];
                if block_id == 0 {
                    continue;
                }
                let rotated =
                    structure_rotate_local_coordinate([x, y, z], definition.size, rotation_yaw);
                let world_voxel = [
                    anchor[0] + definition.anchor_offset[0] + rotated[0] as i32,
                    anchor[1] + definition.anchor_offset[1] + rotated[1] as i32,
                    anchor[2] + definition.anchor_offset[2] + rotated[2] as i32,
                ];
                out_voxels.push(MultiblockVoxelEntry {
                    world_voxel,
                    block_id: block_id as u16,
                });
            }
        }
    }
}

fn build_cell_blueprint(
    assets: &MultiblockAssetsView,
    definition_index: u32,
    anchor: [i32; 3],
    rotation_yaw: u32,
    instance_seed: u32,
    voxels: Vec<MultiblockVoxelEntry>,
) -> CellBlueprint {
    let mut full_stamps: HashMap<ChunkCoordinate, Vec<u32>> = HashMap::new();
    let mut coarse_accumulators: HashMap<ChunkCoordinate, HashMap<u32, u16>> = HashMap::new();

    for entry in &voxels {
        let (chunk_coord, dense_index) = voxel_chunk_and_index(entry.world_voxel);
        let packed_edit = pack_voxel_edit(dense_index, entry.block_id as u32);
        full_stamps
            .entry(chunk_coord)
            .or_default()
            .push(packed_edit);

        if assets.is_coarse_opaque_full_cube(entry.block_id) {
            let local_x = entry.world_voxel[0] - chunk_coord[0] * CHUNK_SIZE;
            let local_y = entry.world_voxel[1] - chunk_coord[1] * CHUNK_SIZE;
            let local_z = entry.world_voxel[2] - chunk_coord[2] * CHUNK_SIZE;
            let coarse_x = (local_x >> 2) as u32;
            let coarse_y = (local_y >> 2) as u32;
            let coarse_z = (local_z >> 2) as u32;
            let cell_index = coarse_x | (coarse_z << 3) | (coarse_y << 6);
            coarse_accumulators
                .entry(chunk_coord)
                .or_default()
                .insert(cell_index, entry.block_id);
        }
    }

    let mut coarse_stamps: HashMap<ChunkCoordinate, Vec<u32>> = HashMap::new();
    for (chunk_coord, cells_map) in coarse_accumulators {
        let mut packed_cells = Vec::with_capacity(cells_map.len());
        for (cell_index, block_id) in cells_map {
            packed_cells.push((cell_index & 0x1FF) | ((block_id as u32) << 16));
        }
        coarse_stamps.insert(chunk_coord, packed_cells);
    }

    CellBlueprint {
        has_structure: true,
        definition_index,
        anchor,
        rotation_yaw,
        instance_seed,
        voxels,
        full_stamps,
        coarse_stamps,
    }
}

fn aabb_contains(bounds: AabbI32, point: [i32; 3]) -> bool {
    point[0] >= bounds.min_point[0]
        && point[0] <= bounds.max_point[0]
        && point[1] >= bounds.min_point[1]
        && point[1] <= bounds.max_point[1]
        && point[2] >= bounds.min_point[2]
        && point[2] <= bounds.max_point[2]
}

fn set_occupancy_bit(header: &mut MultiblockHeader, world_voxel: [i32; 3], occupied: bool) {
    if !aabb_contains(header.bounds, world_voxel) {
        return;
    }
    let extent_x = (header.bounds.max_point[0] - header.bounds.min_point[0] + 1) as usize;
    let extent_z = (header.bounds.max_point[2] - header.bounds.min_point[2] + 1) as usize;
    let local_x = (world_voxel[0] - header.bounds.min_point[0]) as usize;
    let local_y = (world_voxel[1] - header.bounds.min_point[1]) as usize;
    let local_z = (world_voxel[2] - header.bounds.min_point[2]) as usize;
    let linear_index = local_x + local_z * extent_x + local_y * extent_x * extent_z;
    let word_index = linear_index / 64;
    let bit_index = linear_index % 64;
    if word_index >= header.occupancy_bits.len() {
        return;
    }
    if occupied {
        header.occupancy_bits[word_index] |= 1u64 << bit_index;
    } else {
        header.occupancy_bits[word_index] &= !(1u64 << bit_index);
    }
}

fn rebuild_occupancy_bits(header: &mut MultiblockHeader) {
    header.occupancy_bits.clear();
    if header.local_blocks.is_empty() {
        return;
    }
    let extent_x = (header.bounds.max_point[0] - header.bounds.min_point[0] + 1) as usize;
    let extent_y = (header.bounds.max_point[1] - header.bounds.min_point[1] + 1) as usize;
    let extent_z = (header.bounds.max_point[2] - header.bounds.min_point[2] + 1) as usize;
    let word_count = (extent_x * extent_y * extent_z).div_ceil(64);
    header.occupancy_bits.resize(word_count, 0);
    let coords: Vec<[i32; 3]> = header.local_blocks.keys().copied().collect();
    for coord in coords {
        set_occupancy_bit(header, coord, true);
    }
}

fn expand_bounds_and_rebuild_occupancy(header: &mut MultiblockHeader, point: [i32; 3]) {
    if header.local_blocks.len() <= 1 {
        header.bounds = AabbI32 {
            min_point: point,
            max_point: point,
        };
    } else {
        for axis in 0..3 {
            header.bounds.min_point[axis] = header.bounds.min_point[axis].min(point[axis]);
            header.bounds.max_point[axis] = header.bounds.max_point[axis].max(point[axis]);
        }
    }
    rebuild_occupancy_bits(header);
}

fn evaluate_column_cpu(assets: &MultiblockAssetsView, world_x: i32, world_z: i32) -> (u32, u32) {
    if assets.biome_globals.terrain_graph_id != NOISE_GRAPH_INVALID_ID {
        let (height, biome_index, _) = worldgen_column_topographic_cpu(
            assets.biome_globals,
            &assets.biomes,
            &assets.biome_layers,
            &assets.compiled_noise_graphs,
            world_x,
            world_z,
        );
        (height, biome_index)
    } else {
        worldgen_column_cpu(
            assets.biome_globals,
            &assets.biomes,
            &assets.biome_layers,
            world_x,
            world_z,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use vox_vpack::{BiomeGlobals, STRUCTURE_EVENT_NONE};

    use super::*;

    static PUBSUB_SPAWNED: AtomicUsize = AtomicUsize::new(0);
    static PUBSUB_BROKEN: AtomicUsize = AtomicUsize::new(0);
    static PUBSUB_REPLACED: AtomicUsize = AtomicUsize::new(0);
    static PUBSUB_TICKED: AtomicUsize = AtomicUsize::new(0);
    static PUBSUB_UNLOADED: AtomicUsize = AtomicUsize::new(0);
    static SILENT_COUNT: AtomicUsize = AtomicUsize::new(0);

    fn empty_assets() -> MultiblockAssetsView {
        MultiblockAssetsView {
            structure_definitions: Vec::new(),
            structure_handlers: Vec::new(),
            structure_palette_entries: Vec::new(),
            structure_params: Vec::new(),
            structure_voxels: Vec::new(),
            biome_structures: Vec::new(),
            biome_globals: BiomeGlobals::default(),
            biomes: Vec::new(),
            biome_layers: Vec::new(),
            compiled_noise_graphs: CompiledNoiseGraphs::default(),
            can_use_cpu_worldgen_parity: true,
            registry: Vec::new(),
            templates: Vec::new(),
            block_names: Vec::new(),
        }
    }

    fn gen_cross_four(ctx: &mut MultiblockContext<'_>) {
        multiblock_emit_voxel(ctx, [0, 0, 0], 2);
        multiblock_emit_voxel(ctx, [1, 0, 0], 2);
        multiblock_emit_voxel(ctx, [0, 0, 1], 3);
        multiblock_emit_voxel(ctx, [1, 0, 1], 3);
    }

    fn gen_t_bridge(ctx: &mut MultiblockContext<'_>) {
        multiblock_emit_voxel(ctx, [0, 0, 0], 1);
        multiblock_emit_voxel(ctx, [0, 1, 0], 1);
        multiblock_emit_voxel(ctx, [0, 2, 0], 1);
        multiblock_emit_voxel(ctx, [-1, 2, 0], 2);
        multiblock_emit_voxel(ctx, [1, 2, 0], 2);
    }

    fn on_event_sub(_ctx: &OwnedMultiblockCallbackContext, event: MultiblockEvent) {
        match event.kind {
            MultiblockEventKind::Spawned => PUBSUB_SPAWNED.fetch_add(1, Ordering::Relaxed),
            MultiblockEventKind::VoxelBroken => PUBSUB_BROKEN.fetch_add(1, Ordering::Relaxed),
            MultiblockEventKind::VoxelReplaced => PUBSUB_REPLACED.fetch_add(1, Ordering::Relaxed),
            MultiblockEventKind::Tick => PUBSUB_TICKED.fetch_add(1, Ordering::Relaxed),
        };
    }

    fn on_unload_sub(_ctx: &OwnedMultiblockCallbackContext) {
        PUBSUB_UNLOADED.fetch_add(1, Ordering::Relaxed);
    }

    fn on_event_silent(_ctx: &OwnedMultiblockCallbackContext, _event: MultiblockEvent) {
        SILENT_COUNT.fetch_add(1, Ordering::Relaxed);
    }

    #[test]
    fn test_multiblock_procedural_cross_chunk_and_stamps() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_handlers.push("cross_four".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "cross_four",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_cross_four),
                on_event: None,
                on_unload: None,
            }),
        );

        let (handle, immediate) =
            registry.spawn(0, [31, 10, 31], 0, 1234, STRUCTURE_HANDLER_INVALID);
        assert_ne!(handle, MULTIBLOCK_HANDLE_INVALID);
        assert!(immediate.is_empty());
        assert_eq!(
            registry.instances[handle.index as usize]
                .intersecting_chunks
                .len(),
            4
        );
        assert_eq!(registry.instances[handle.index as usize].voxel_count, 4);
        assert_eq!(
            registry.instances[handle.index as usize].active_chunk_count,
            0
        );
        assert_eq!(registry.voxel_to_mb.len(), 4);

        let mut drained = Vec::new();
        drained.extend(registry.on_chunk_activated([0, 0, 0]));
        drained.extend(registry.on_chunk_activated([1, 0, 0]));
        assert_eq!(
            registry.instances[handle.index as usize].active_chunk_count,
            2
        );
        drained.extend(registry.on_chunk_activated([0, 0, 1]));
        drained.extend(registry.on_chunk_activated([1, 0, 1]));
        assert_eq!(
            registry.instances[handle.index as usize].active_chunk_count,
            4
        );
        assert_eq!(drained.len(), 4);
    }

    #[test]
    fn test_multiblock_pubsub_selective() {
        PUBSUB_SPAWNED.store(0, Ordering::Relaxed);
        PUBSUB_BROKEN.store(0, Ordering::Relaxed);
        PUBSUB_REPLACED.store(0, Ordering::Relaxed);
        PUBSUB_TICKED.store(0, Ordering::Relaxed);
        SILENT_COUNT.store(0, Ordering::Relaxed);

        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_ON_SPAWN
                | STRUCTURE_EVENT_ON_BROKEN
                | STRUCTURE_EVENT_ON_REPLACED
                | STRUCTURE_EVENT_ON_TICK,
            tick_interval_ms: 0,
            ..Default::default()
        });
        assets.structure_handlers.push("silent_handler".to_owned());
        assets.structure_handlers.push("sub_handler".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "silent_handler",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_cross_four),
                on_event: Some(on_event_silent),
                on_unload: None,
            }),
        );
        registry.register_handler(
            "sub_handler",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_cross_four),
                on_event: Some(on_event_sub),
                on_unload: Some(on_unload_sub),
            }),
        );

        registry.on_chunk_activated([0, 0, 0]);
        let (silent_handle, _) = registry.spawn(0, [2, 2, 2], 0, 1, STRUCTURE_HANDLER_INVALID);
        let (sub_handle, _) = registry.spawn(1, [10, 2, 10], 0, 2, STRUCTURE_HANDLER_INVALID);
        assert_ne!(silent_handle, MULTIBLOCK_HANDLE_INVALID);
        assert_ne!(sub_handle, MULTIBLOCK_HANDLE_INVALID);

        registry.on_external_voxel_edit([2, 2, 2], 0);
        registry.on_external_voxel_edit([10, 2, 10], 5);
        registry.on_external_voxel_edit([11, 2, 10], 0);
        registry.schedule_tick(sub_handle, 0);

        for dispatched in registry.drain_gameplay_events() {
            if let DispatchedEventTarget::Native(cb) = dispatched.target {
                cb(&dispatched.callback_context, dispatched.event);
            }
        }

        assert_eq!(SILENT_COUNT.load(Ordering::Relaxed), 0);
        assert_eq!(PUBSUB_SPAWNED.load(Ordering::Relaxed), 1);
        assert_eq!(PUBSUB_REPLACED.load(Ordering::Relaxed), 1);
        assert_eq!(PUBSUB_BROKEN.load(Ordering::Relaxed), 1);
        assert_eq!(PUBSUB_TICKED.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn test_multiblock_inactive_chunk_pending_mutations() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_handlers.push("labyrinth".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "labyrinth",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_cross_four),
                on_event: None,
                on_unload: None,
            }),
        );

        registry.on_chunk_activated([0, 0, 0]);
        let (handle, _) = registry.spawn(0, [31, 4, 2], 0, 99, STRUCTURE_HANDLER_INVALID);
        let (ok, immediate) = registry.set_voxel(handle, [35, 4, 2], 7);
        assert!(ok);
        assert!(immediate.is_none());
        assert!(registry.pending_chunk_mutations.contains_key(&[1, 0, 0]));

        let drained = registry.on_chunk_activated([1, 0, 0]);
        assert!(!registry.pending_chunk_mutations.contains_key(&[1, 0, 0]));
        assert!(!drained.is_empty());
    }

    #[test]
    fn test_multiblock_bfs6_disconnection() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_handlers.push("t_bridge".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "t_bridge",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_t_bridge),
                on_event: None,
                on_unload: None,
            }),
        );

        registry.on_chunk_activated([0, 0, 0]);
        let (handle, _) = registry.spawn(0, [10, 10, 10], 0, 42, STRUCTURE_HANDLER_INVALID);
        let roots = [[10, 10, 10]];

        assert_eq!(registry.find_disconnected_bfs6(handle, &roots).len(), 0);
        registry.remove_voxel(handle, [10, 11, 10]);
        assert_eq!(registry.find_disconnected_bfs6(handle, &roots).len(), 3);
        registry.remove_voxel(handle, [10, 10, 10]);
        assert_eq!(registry.find_disconnected_bfs6(handle, &roots).len(), 3);
    }

    #[test]
    fn test_multiblock_unload_cleanup_no_leaks() {
        PUBSUB_UNLOADED.store(0, Ordering::Relaxed);
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_handlers.push("unload_test".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "unload_test",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_cross_four),
                on_event: None,
                on_unload: Some(on_unload_sub),
            }),
        );

        registry.on_chunk_activated([0, 0, 0]);
        registry.on_chunk_activated([1, 0, 0]);
        let (handle, _) = registry.spawn(0, [31, 5, 5], 0, 77, STRUCTURE_HANDLER_INVALID);
        assert_eq!(registry.active_instance_count, 1);

        let cbs1 = registry.on_chunk_unloaded([0, 0, 0]);
        assert_eq!(registry.active_instance_count, 1);
        assert!(cbs1.is_empty());

        let cbs2 = registry.on_chunk_unloaded([1, 0, 0]);
        for dispatched in cbs2 {
            if let DispatchedUnloadTarget::Native(cb) = dispatched.target {
                cb(&dispatched.callback_context);
            }
        }
        assert_eq!(registry.active_instance_count, 0);
        assert_eq!(PUBSUB_UNLOADED.load(Ordering::Relaxed), 1);
        assert!(registry.voxel_to_mb.is_empty());
        assert!(registry.chunk_to_mbs.is_empty());
        assert!(registry.get_voxel(handle, [31, 5, 5]).is_none());
    }

    #[test]
    fn test_procedural_tree_variety() {
        let mut log_entry = StructurePaletteEntry {
            key_length: 3,
            block_id: 10,
            ..Default::default()
        };
        log_entry.key[..3].copy_from_slice(b"log");
        let mut leaves_entry = StructurePaletteEntry {
            key_length: 6,
            block_id: 17,
            ..Default::default()
        };
        leaves_entry.key[..6].copy_from_slice(b"leaves");

        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            palette_offset: 0,
            palette_count: 2,
            ..Default::default()
        });
        assets
            .structure_handlers
            .push("core:procedural_tree".to_owned());
        assets.structure_palette_entries.push(log_entry);
        assets.structure_palette_entries.push(leaves_entry);

        let wasm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../mods/core/scripts/procedural_tree.wasm");
        let wasm_bytes =
            std::fs::read(&wasm_path).expect("mods/core/scripts/procedural_tree.wasm deve existir");

        let mut registry = MultiblockRegistry::new(assets);
        let registered = registry.register_wasm_modules(&[VpackWasmModule {
            handler_name: "core:procedural_tree".to_owned(),
            wasm_bytes,
        }]);
        assert_eq!(registered, 1);

        let (spawned_handle, _) =
            registry.spawn(0, [16, 40, 16], 0, 12345, STRUCTURE_HANDLER_INVALID);
        assert_ne!(spawned_handle, MULTIBLOCK_HANDLE_INVALID);
        assert!(registry.instances[spawned_handle.index as usize].voxel_count > 10);

        let handler = match registry.handlers.first().cloned().expect("handler wasm") {
            StructureHandler::Wasm(wasm_handler) => wasm_handler,
            StructureHandler::Native(_) => panic!("esperado handler Wasm"),
        };

        let mut saw_radius_1 = false;
        let mut saw_radius_2 = false;
        let mut saw_radius_3 = false;
        let mut saw_with_roots = false;
        let mut saw_without_roots = false;
        let mut min_voxels = usize::MAX;
        let mut max_voxels = 0usize;

        for seed_index in 1u32..=48u32 {
            let anchor = [0, 40, 0];
            let context = registry.build_wasm_invocation_context(
                0,
                anchor,
                seed_index & 3,
                seed_index.wrapping_mul(2_654_435_761),
                HashMap::new(),
            );
            let emitted_raw = handler
                .invoke_generate(context, DEFAULT_WASM_GENERATE_FUEL)
                .expect("execucao wasm procedural_tree");
            let emitted: Vec<MultiblockVoxelEntry> = emitted_raw
                .into_iter()
                .map(|(world_voxel, block_id)| MultiblockVoxelEntry {
                    world_voxel,
                    block_id,
                })
                .collect();

            let mut log_count = 0usize;
            let mut leaves_count = 0usize;
            let mut base_y0_logs = 0usize;
            let mut below_ground_logs = 0usize;
            let mut seen_coords = HashSet::with_capacity(emitted.len());
            for entry in &emitted {
                assert!(seen_coords.insert(entry.world_voxel));
                let rel = [
                    entry.world_voxel[0] - anchor[0],
                    entry.world_voxel[1] - anchor[1],
                    entry.world_voxel[2] - anchor[2],
                ];
                assert!(rel[0].abs() <= 15 && rel[2].abs() <= 15);
                assert!(rel[1] >= -4 && rel[1] <= 34);
                if entry.block_id == 10 {
                    log_count += 1;
                    if rel[1] == 3 && rel[0].abs() <= 3 && rel[2].abs() <= 3 {
                        base_y0_logs += 1;
                    }
                    if rel[1] <= -2 {
                        below_ground_logs += 1;
                    }
                } else if entry.block_id == 17 {
                    leaves_count += 1;
                }
            }
            assert!(log_count > 0 && leaves_count > 0);
            if base_y0_logs == 1 {
                saw_radius_1 = true;
            } else if base_y0_logs <= 9 {
                saw_radius_2 = true;
            } else {
                saw_radius_3 = true;
            }
            if below_ground_logs > 0 {
                saw_with_roots = true;
            } else {
                saw_without_roots = true;
            }
            min_voxels = min_voxels.min(emitted.len());
            max_voxels = max_voxels.max(emitted.len());
        }

        assert!(saw_radius_1);
        assert!(saw_radius_2);
        assert!(saw_radius_3);
        assert!(saw_with_roots);
        assert!(saw_without_roots);
        assert!(max_voxels > min_voxels * 2);
    }

    fn gen_negative_split(ctx: &mut MultiblockContext<'_>) {
        let offsets = [[0, 0, 0], [1, 0, 0], [0, 0, 1], [1, 0, 1], [-32, 0, -32]];
        for offset in offsets {
            multiblock_emit_voxel(ctx, offset, 3);
        }
    }

    #[test]
    fn test_multiblock_negative_world_coords_chunk_split() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_handlers.push("neg_split".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "neg_split",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_negative_split),
                on_event: None,
                on_unload: None,
            }),
        );

        let coords = [
            [-1, 30, -1],
            [0, 30, -1],
            [-1, 30, 0],
            [0, 30, 0],
            [-33, 30, -33],
        ];
        let _ = registry.on_chunk_activated([-1, 0, -1]);
        let (handle, _) = registry.spawn(0, [-1, 30, -1], 0, 44, STRUCTURE_HANDLER_INVALID);

        let header = &registry.instances[handle.index as usize];
        assert!(header.active);
        assert_eq!(header.active_chunk_count, 1);
        assert_eq!(header.bounds.min_point, [-33, 30, -33]);
        assert_eq!(header.bounds.max_point, [0, 30, 0]);

        for coord in coords {
            assert_eq!(registry.get_voxel(handle, coord), Some(3));
        }

        let (ok1, _) = registry.set_voxel(handle, [-33, 30, -33], 16);
        let (ok2, _) = registry.set_voxel(handle, [0, 30, 0], 16);
        assert!(ok1);
        assert!(ok2);
        assert!(registry.pending_chunk_mutations.contains_key(&[-2, 0, -2]));
        assert!(registry.pending_chunk_mutations.contains_key(&[0, 0, 0]));

        let _ = registry.on_chunk_unloaded([-1, 0, -1]);
        assert!(!registry.instances[handle.index as usize].active);
        assert_eq!(registry.active_instance_count, 0);
    }

    #[test]
    fn test_multiblock_wasm_handler_spawn_and_event() {
        let wat_source = r#"
            (module
              (import "env" "host_emit_voxel" (func $emit (param i32 i32 i32 i32)))
              (import "env" "host_set_world_voxel" (func $set_world (param i32 i32 i32 i32)))
              (memory (export "memory") 1)
              (func (export "mod_on_generate") (param i32 i32 i32 i32 i32)
                (call $emit (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 4))
                (call $emit (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 4))
              )
              (func (export "mod_on_event") (param i32 i32 i32 i32 i32 i32)
                (call $set_world (i32.const 5) (i32.const 11) (i32.const 5) (i32.const 0))
              )
            )
        "#;
        let wasm_bytes = wat::parse_str(wat_source).expect("wat valido");
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_ON_BROKEN,
            ..Default::default()
        });
        assets
            .structure_handlers
            .push("demo_mod:wasm_pillar".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        let registered = registry.register_wasm_modules(&[VpackWasmModule {
            handler_name: "demo_mod:wasm_pillar".to_owned(),
            wasm_bytes,
        }]);
        assert_eq!(registered, 1);

        registry.on_chunk_activated([0, 0, 0]);
        let (handle, immediate) = registry.spawn(0, [5, 10, 5], 0, 99, STRUCTURE_HANDLER_INVALID);
        assert_ne!(handle, MULTIBLOCK_HANDLE_INVALID);
        assert_eq!(immediate.len(), 2);
        assert_eq!(registry.get_voxel(handle, [5, 10, 5]), Some(4));
        assert_eq!(registry.get_voxel(handle, [5, 11, 5]), Some(4));

        registry.on_external_voxel_edit([5, 10, 5], 0);
        let events = registry.drain_gameplay_events();
        assert_eq!(events.len(), 1);
        match &events[0].target {
            DispatchedEventTarget::Wasm { handler, context } => {
                let outcome = handler
                    .invoke_event(
                        context.clone(),
                        crate::wasm_runtime::WASM_EVENT_KIND_VOXEL_BROKEN,
                        events[0].event.world_voxel,
                        events[0].event.old_block_id,
                        events[0].event.new_block_id,
                        crate::wasm_runtime::DEFAULT_WASM_EVENT_FUEL,
                    )
                    .expect("evento wasm");
                assert_eq!(outcome.world_mutations, vec![([5, 11, 5], 0)]);
            }
            DispatchedEventTarget::Native(_) => panic!("esperado handler Wasm"),
        }
    }

    #[test]
    fn test_e2e_vmod_vpack_wasm_to_multiblock_registry() {
        use std::path::Path;
        use std::process::Command;
        use vox_vpack::vmod::{VmodEntryKind, VmodInputEntry, vmod_encode};

        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let vox_pack_exe = workspace_root.join("bin/vox-pack.exe");
        let core_vmod = workspace_root.join("bin/mods/core.vmod");
        if !vox_pack_exe.exists() || !core_vmod.exists() {
            return;
        }

        let wat_source = r#"
            (module
              (import "env" "host_palette_block" (func $palette (param i32 i32) (result i32)))
              (import "env" "host_emit_voxel" (func $emit (param i32 i32 i32 i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "main")
              (func (export "mod_on_generate") (param i32 i32 i32 i32 i32)
                (local $block i32)
                (local.set $block (call $palette (i32.const 0) (i32.const 4)))
                (call $emit (i32.const 0) (i32.const 0) (i32.const 0) (local.get $block))
                (call $emit (i32.const 0) (i32.const 1) (i32.const 0) (local.get $block))
              )
            )
        "#;
        let wasm_bytes = wat::parse_str(wat_source).expect("wat valido");
        let manifest_json =
            br#"{"id":"wasm_e2e","name":"Wasm E2E","version":"1.0.0","dependencies":["core"]}"#;
        let structure_json = br#"{"name":"e2e_pillar","kind":"procedural","handler":"e2e_pillar","max_extents":[8,16,8],"anchor_offset":[0,0,0],"palette":{"main":"core:pedra"},"params":{}}"#;

        let vmod_bytes = vmod_encode(
            "wasm_e2e",
            "1.0.0",
            &[
                VmodInputEntry {
                    kind: VmodEntryKind::Manifest,
                    path: "mod.json",
                    data: manifest_json,
                },
                VmodInputEntry {
                    kind: VmodEntryKind::StructureJson,
                    path: "structures/e2e_pillar.json",
                    data: structure_json,
                },
                VmodInputEntry {
                    kind: VmodEntryKind::WasmModule,
                    path: "scripts/e2e_pillar.wasm",
                    data: &wasm_bytes,
                },
            ],
        )
        .expect("vmod_encode");

        let temp_dir = std::env::temp_dir().join(format!("vox_wasm_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).expect("temp_dir");
        let vmod_path = temp_dir.join("wasm_e2e.vmod");
        let vpack_path = temp_dir.join("e2e.vpack");
        std::fs::write(&vmod_path, &vmod_bytes).expect("write vmod");

        let status = Command::new(&vox_pack_exe)
            .arg(&core_vmod)
            .arg(&vmod_path)
            .arg("-o")
            .arg(&vpack_path)
            .status()
            .expect("executar vox-pack.exe");
        assert!(
            status.success(),
            "vox-pack.exe deve gerar e2e.vpack com sucesso"
        );

        let loaded_assets = VoxelAssets::load(&vpack_path).expect("VoxelAssets::load");
        assert!(
            loaded_assets
                .wasm_modules
                .iter()
                .any(|m| m.handler_name == "core:procedural_tree")
        );
        assert!(
            loaded_assets
                .wasm_modules
                .iter()
                .any(|m| m.handler_name == "wasm_e2e:e2e_pillar")
        );

        let structure_index = loaded_assets
            .structure_names
            .iter()
            .position(|name| name == "wasm_e2e:e2e_pillar")
            .expect("estrutura wasm_e2e:e2e_pillar presente no vpack")
            as u32;

        let mut registry =
            MultiblockRegistry::new(MultiblockAssetsView::from_voxel_assets(&loaded_assets));
        assert_eq!(
            registry.register_wasm_modules(&loaded_assets.wasm_modules),
            loaded_assets.wasm_modules.len()
        );

        registry.on_chunk_activated([0, 0, 0]);
        let (handle, immediate) =
            registry.spawn(structure_index, [2, 10, 2], 0, 7, STRUCTURE_HANDLER_INVALID);
        assert_ne!(handle, MULTIBLOCK_HANDLE_INVALID);
        assert_eq!(immediate.len(), 2);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_cactus_wasm_breaks_upper_blocks_only() {
        let wasm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../mods/core/scripts/cacto.wasm");
        let wasm_bytes =
            std::fs::read(&wasm_path).expect("mods/core/scripts/cacto.wasm deve existir");

        let mut assets = empty_assets();
        assets.block_names = vec![
            "core:air".to_owned(),
            "core:cactus_bottom".to_owned(),
            "core:cactus_top".to_owned(),
            "core:pedra".to_owned(),
        ];
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_STATIC,
            event_mask: STRUCTURE_EVENT_ON_BROKEN,
            size: [1, 4, 1],
            anchor_offset: [0, 0, 0],
            voxel_offset: 0,
            ..Default::default()
        });
        assets.structure_handlers.push("core:cacto".to_owned());
        assets.structure_voxels = vec![1, 1, 1, 2];

        let mut registry = MultiblockRegistry::new(assets);
        assert_eq!(
            registry.register_wasm_modules(&[VpackWasmModule {
                handler_name: "core:cacto".to_owned(),
                wasm_bytes,
            }]),
            1
        );

        registry.on_chunk_activated([0, 0, 0]);
        let (handle, _) = registry.spawn(0, [10, 5, 10], 0, 1, STRUCTURE_HANDLER_INVALID);
        assert_ne!(handle, MULTIBLOCK_HANDLE_INVALID);
        assert_eq!(registry.get_voxel(handle, [10, 5, 10]), Some(1));
        assert_eq!(registry.get_voxel(handle, [10, 6, 10]), Some(1));
        assert_eq!(registry.get_voxel(handle, [10, 7, 10]), Some(1));
        assert_eq!(registry.get_voxel(handle, [10, 8, 10]), Some(2));

        registry.on_external_voxel_edit([10, 6, 10], 0);
        let events = registry.drain_gameplay_events();
        assert_eq!(events.len(), 1);

        let outcome = match &events[0].target {
            DispatchedEventTarget::Wasm { handler, context } => handler
                .invoke_event(
                    context.clone(),
                    crate::wasm_runtime::WASM_EVENT_KIND_VOXEL_BROKEN,
                    events[0].event.world_voxel,
                    events[0].event.old_block_id,
                    events[0].event.new_block_id,
                    crate::wasm_runtime::DEFAULT_WASM_EVENT_FUEL,
                )
                .expect("invoke_event cacto"),
            DispatchedEventTarget::Native(_) => panic!("esperado handler Wasm"),
        };

        assert_eq!(outcome.world_mutations.len(), 2);
        let mut applied_immediates = Vec::new();
        for (world_voxel, block_id) in outcome.world_mutations {
            let (ok, immediate) = registry.set_voxel(handle, world_voxel, block_id);
            assert!(ok);
            let mutation = immediate.expect("chunk ativo deve retornar mutacao imediata");
            assert_eq!(mutation.block_id, 0);
            applied_immediates.push(mutation.world_voxel);
        }
        assert!(applied_immediates.contains(&[10, 7, 10]));
        assert!(applied_immediates.contains(&[10, 8, 10]));
        assert_eq!(registry.get_voxel(handle, [10, 5, 10]), Some(1));
        assert_eq!(registry.get_voxel(handle, [10, 6, 10]), None);
        assert_eq!(registry.get_voxel(handle, [10, 7, 10]), None);
        assert_eq!(registry.get_voxel(handle, [10, 8, 10]), None);
    }
}
