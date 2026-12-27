use std::collections::{BTreeMap, HashMap};

use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use serde_json::Value;

use super::mailbox::{ApiError, ApiReply};
use crate::debug::state::{
    BlockReply, ChunkListReply, ChunkReply, EditReply, FluidReply, GenerationCounters, MirrorPins,
    MirrorReply, NameCatalog, Page, SlotCounters, StructureCounters, StructureListReply,
    StructureReply, WorldReply,
};
use crate::voxel_edit::EditManager;
use crate::voxel_engine::{ChunkRecord, ChunkState, VoxelEngineShared, WorkerState};
use crate::voxel_fluid_worker::FluidBridge;
use crate::voxel_mirror::{MirrorManager, mirror_chunk_and_local};
use crate::voxel_multiblock::MultiblockRegistry;
use crate::voxel_types::ChunkCoordinate;

const REASON_NOT_LOADED: &str = "chunk_not_loaded";
const REASON_GENERATING: &str = "chunk_generating";
const REASON_NOT_IN_MIRROR: &str = "not_in_mirror";

#[derive(Clone, Debug)]
pub(crate) enum WorldQuery {
    World,
    Chunks {
        state: Option<ChunkState>,
        page: Page,
    },
    Chunk {
        coordinate: ChunkCoordinate,
    },
    Block {
        position: [i32; 3],
        load: bool,
    },
    Structures {
        name: Option<String>,
        handler: Option<String>,
        tag: Option<String>,
        page: Page,
    },
}

#[derive(Clone, Copy, Default)]
struct WorkerCounters {
    revision: u64,
    camera_chunk: Option<ChunkCoordinate>,
    visible_chunk_count: usize,
    slots: SlotCounters,
    generation_queues: GenerationCounters,
    batches_in_flight: usize,
    highest_completed_compute_value: u64,
}

struct WorldView<'a> {
    active_chunks: &'a HashMap<ChunkCoordinate, ChunkRecord>,
    counters: WorkerCounters,
    mirror: &'a RwLock<MirrorManager>,
    mirror_requests: &'a Mutex<Vec<ChunkCoordinate>>,
    mirror_pins: &'a MirrorPins,
    multiblock: &'a Mutex<MultiblockRegistry>,
    edit: &'a Mutex<EditManager>,
    fluid: &'a FluidBridge,
}

impl WorldQuery {
    pub(crate) fn awaits_load(&self, reply: &ApiReply) -> bool {
        matches!(self, WorldQuery::Block { load: true, .. })
            && reply.as_ref().is_ok_and(|body| {
                matches!(
                    body["reason"].as_str(),
                    Some(REASON_GENERATING | REASON_NOT_IN_MIRROR)
                )
            })
    }
}

pub(crate) fn service_world_queries(shared: &VoxelEngineShared, state: &WorkerState) {
    let port = &shared.debug_port;
    port.mailbox.service(|query| {
        let _zone = vox_tracy::zone_span("debug_api_world_query");
        answer_world_query(query, &worker_view(shared, state), &port.catalog)
    });
}

fn worker_view<'a>(shared: &'a VoxelEngineShared, state: &'a WorkerState) -> WorldView<'a> {
    WorldView {
        active_chunks: &state.active_chunks,
        counters: WorkerCounters {
            revision: state.world_revision,
            camera_chunk: (state.last_camera_chunk != [i32::MAX; 3])
                .then_some(state.last_camera_chunk),
            visible_chunk_count: state.visible_set.len(),
            slots: SlotCounters {
                resident: state.config.resident_slots,
                free: state.free_storage_slots.len(),
                retiring: state.retiring_slots.len(),
                retiring_compute: state.retiring_compute_slots.len(),
                starved: state.slots_starved,
                empty_chunks_active: state.empty_chunks_active,
                saved_total: state.slots_saved_total,
            },
            generation_queues: GenerationCounters {
                pending_tasks: state.pending_task_count,
                pending_exports: state.pending_export_tasks.len(),
                pending_empty_transitions: state.pending_empty_transitions.len(),
            },
            batches_in_flight: state.submitted_batches.len(),
            highest_completed_compute_value: state.highest_completed_compute_value,
        },
        mirror: &shared.mirror,
        mirror_requests: &shared.physics_chunk_requests,
        mirror_pins: &shared.debug_port.mirror_pins,
        multiblock: &shared.multiblock,
        edit: &shared.edit,
        fluid: &shared.fluid_bridge,
    }
}

fn answer_world_query(query: &WorldQuery, view: &WorldView<'_>, catalog: &NameCatalog) -> ApiReply {
    match query {
        WorldQuery::World => to_reply(&world_reply(view)),
        WorldQuery::Chunks { state, page } => to_reply(&chunk_list_reply(view, *state, *page)),
        WorldQuery::Chunk { coordinate } => to_reply(&chunk_reply(view, *coordinate)),
        WorldQuery::Block { position, load } => {
            to_reply(&block_reply(view, catalog, *position, *load))
        }
        WorldQuery::Structures {
            name,
            handler,
            tag,
            page,
        } => to_reply(&structure_list_reply(
            view,
            catalog,
            name.as_deref(),
            handler.as_deref(),
            tag.as_deref(),
            *page,
        )),
    }
}

fn to_reply(reply: &impl Serialize) -> Result<Value, ApiError> {
    serde_json::to_value(reply)
        .map_err(|error| ApiError::new(500, format!("Falha ao serializar a resposta: {error}")))
}

fn world_reply(view: &WorldView<'_>) -> WorldReply {
    let mirror = {
        let mirror = view.mirror.read();
        MirrorReply {
            pool_pages: mirror.pool.len(),
            free_pages: mirror.free_pages.len(),
            live_pages: mirror.stats_pages_live,
            pending_retries: mirror
                .pending_retry_count
                .load(std::sync::atomic::Ordering::Acquire),
            materialized_total: mirror.stats_materialized_total,
            pool_misses: mirror.stats_pool_misses,
            ring_misses: mirror.stats_ring_misses,
        }
    };
    let edits = {
        let edit = view.edit.lock();
        EditReply {
            queued: edit.queue.len(),
            pending_chunks: edit.pending.len(),
            applied: edit.stats_applied,
            noop: edit.stats_noop,
            rejected: edit.stats_rejected,
            deferred: edit.stats_deferred,
        }
    };
    let structures = {
        let registry = view.multiblock.lock();
        StructureCounters {
            active: registry
                .instances
                .iter()
                .filter(|header| header.active)
                .count(),
            created_total: created_total(&registry),
            pending_mutations: registry.pending_mutation_count,
        }
    };
    let counters = view.counters;
    WorldReply {
        revision: counters.revision,
        camera_chunk: counters.camera_chunk,
        chunk_count: view.active_chunks.len(),
        visible_chunk_count: counters.visible_chunk_count,
        slots: counters.slots,
        generation_queues: counters.generation_queues,
        batches_in_flight: counters.batches_in_flight,
        highest_completed_compute_value: counters.highest_completed_compute_value,
        mirror,
        edits,
        structures,
    }
}

fn state_name(state: ChunkState) -> &'static str {
    match state {
        ChunkState::Generating => "generating",
        ChunkState::Cached => "cached",
        ChunkState::Renderable => "renderable",
        ChunkState::Empty => "empty",
    }
}

fn chunk_reply(view: &WorldView<'_>, coordinate: ChunkCoordinate) -> ChunkReply {
    let record = view.active_chunks.get(&coordinate);
    ChunkReply {
        coordinate,
        loaded: record.is_some(),
        state: record.map(|record| state_name(record.state)),
        storage_slot_index: record
            .filter(|record| record.state != ChunkState::Empty)
            .map(|record| record.storage_slot_index),
        generation: record.map(|record| record.generation),
    }
}

fn chunk_list_reply(view: &WorldView<'_>, state: Option<ChunkState>, page: Page) -> ChunkListReply {
    let mut counts_by_state: BTreeMap<&'static str, usize> = [
        ChunkState::Generating,
        ChunkState::Cached,
        ChunkState::Renderable,
        ChunkState::Empty,
    ]
    .into_iter()
    .map(|candidate| (state_name(candidate), 0))
    .collect();
    let mut coordinates = Vec::new();
    for (&coordinate, record) in view.active_chunks {
        if state.is_some_and(|wanted| wanted != record.state) {
            continue;
        }
        *counts_by_state.entry(state_name(record.state)).or_default() += 1;
        coordinates.push(coordinate);
    }
    coordinates.sort_unstable();
    ChunkListReply {
        total: coordinates.len(),
        counts_by_state,
        offset: page.offset,
        limit: page.limit,
        chunks: coordinates
            .into_iter()
            .skip(page.offset)
            .take(page.limit)
            .map(|coordinate| chunk_reply(view, coordinate))
            .collect(),
    }
}

fn block_reply(
    view: &WorldView<'_>,
    catalog: &NameCatalog,
    position: [i32; 3],
    load: bool,
) -> BlockReply {
    let (coordinate, local) = mirror_chunk_and_local(position);
    let record = view.active_chunks.get(&coordinate);
    let sample = match record.map(|record| record.state) {
        None => Err(REASON_NOT_LOADED),
        Some(ChunkState::Empty) => Ok((0, false)),
        Some(state) => view
            .mirror
            .read()
            .voxel_get(position)
            .map(|voxel| (voxel.block_id, voxel.solid))
            .ok_or(if state == ChunkState::Generating {
                REASON_GENERATING
            } else {
                REASON_NOT_IN_MIRROR
            }),
    };
    if load && matches!(sample, Err(REASON_GENERATING | REASON_NOT_IN_MIRROR)) {
        view.mirror_pins.pin(coordinate);
        let mut requests = view.mirror_requests.lock();
        if !requests.contains(&coordinate) {
            requests.push(coordinate);
        }
    }
    let fluid = record.and_then(|_| {
        let sample = view.fluid.sample_at(position);
        (sample.mass > 0).then(|| FluidReply {
            fluid_id: sample.fluid_id,
            fluid_name: catalog
                .fluid_names
                .get(usize::from(sample.fluid_id))
                .cloned(),
            mass: sample.mass,
            fill_fraction: sample.fill_fraction,
            flow_xz: sample.flow_xz,
        })
    });
    let block_id = sample.ok().map(|(block_id, _)| block_id);
    BlockReply {
        position,
        local,
        chunk: chunk_reply(view, coordinate),
        available: sample.is_ok(),
        reason: sample.err(),
        block_id,
        block_name: block_id.and_then(|block_id| catalog.block_name(u32::from(block_id))),
        solid: sample.ok().map(|(_, solid)| solid),
        fluid,
    }
}

fn structure_list_reply(
    view: &WorldView<'_>,
    catalog: &NameCatalog,
    name: Option<&str>,
    handler: Option<&str>,
    tag: Option<&str>,
    page: Page,
) -> StructureListReply {
    let tagged_names: Option<Vec<&str>> = tag.map(|tag| {
        catalog
            .structure_tags
            .iter()
            .filter(|(tag_name, _)| name_matches(tag_name, tag))
            .map(|(_, structure_name)| structure_name.as_str())
            .collect()
    });
    let registry = view.multiblock.lock();
    let mut counts_by_name = BTreeMap::new();
    let mut counts_by_handler = BTreeMap::new();
    let mut structures = Vec::new();
    let mut total = 0;
    for (index, header) in registry.instances.iter().enumerate() {
        if !header.active {
            continue;
        }
        let definition = header.definition_index as usize;
        let structure_name = catalog
            .structure_names
            .get(definition)
            .map_or("", String::as_str);
        let handler_name = catalog
            .structure_handlers
            .get(definition)
            .map_or("", String::as_str);
        if name.is_some_and(|wanted| !name_matches(structure_name, wanted))
            || handler.is_some_and(|wanted| !name_matches(handler_name, wanted))
            || tagged_names.as_ref().is_some_and(|names| {
                !names.iter().any(|tagged| {
                    name_matches(structure_name, tagged) || name_matches(tagged, structure_name)
                })
            })
        {
            continue;
        }
        *counts_by_name.entry(structure_name.to_owned()).or_default() += 1;
        *counts_by_handler
            .entry(handler_name.to_owned())
            .or_default() += 1;
        if total >= page.offset && structures.len() < page.limit {
            structures.push(StructureReply {
                index,
                generation: header.generation,
                definition_index: header.definition_index,
                name: structure_name.to_owned(),
                handler: handler_name.to_owned(),
                anchor: header.anchor,
                rotation_yaw: header.rotation_yaw,
                bounds_min: header.bounds.min_point,
                bounds_max: header.bounds.max_point,
                voxel_count: header.voxel_count,
                active_chunk_count: header.active_chunk_count,
                instance_seed: header.instance_seed,
            });
        }
        total += 1;
    }
    StructureListReply {
        total,
        created_total: created_total(&registry),
        counts_by_name,
        counts_by_handler,
        offset: page.offset,
        limit: page.limit,
        structures,
    }
}

fn created_total(registry: &MultiblockRegistry) -> u64 {
    registry
        .instances
        .iter()
        .map(|header| u64::from(header.generation).div_ceil(2))
        .sum()
}

fn name_matches(actual: &str, wanted: &str) -> bool {
    actual == wanted
        || actual
            .split_once(':')
            .is_some_and(|(_, suffix)| suffix == wanted)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use vox_vpack::{BiomeGlobals, CompiledNoiseGraphs};

    use super::*;
    use crate::voxel_multiblock::{MultiblockAssetsView, STRUCTURE_HANDLER_INVALID};

    struct World {
        active_chunks: HashMap<ChunkCoordinate, ChunkRecord>,
        mirror: RwLock<MirrorManager>,
        mirror_requests: Mutex<Vec<ChunkCoordinate>>,
        mirror_pins: MirrorPins,
        multiblock: Mutex<MultiblockRegistry>,
        edit: Mutex<EditManager>,
        fluid: FluidBridge,
        catalog: NameCatalog,
    }

    impl World {
        fn new() -> Self {
            Self {
                active_chunks: HashMap::new(),
                mirror: RwLock::new(MirrorManager::new(4, 4)),
                mirror_requests: Mutex::new(Vec::new()),
                mirror_pins: MirrorPins::default(),
                multiblock: Mutex::new(MultiblockRegistry::new(empty_assets())),
                edit: Mutex::new(EditManager::new()),
                fluid: FluidBridge::new(),
                catalog: NameCatalog {
                    block_names: names(&["core:air", "core:stone"]),
                    structure_names: names(&["core:oak", "core:pine", "core:house"]),
                    structure_handlers: names(&["procedural_tree", "mod:procedural_tree", "house"]),
                    structure_tags: vec![
                        ("core:trees".to_owned(), "oak".to_owned()),
                        ("core:trees".to_owned(), "core:pine".to_owned()),
                    ],
                    fluid_names: Vec::new(),
                },
            }
        }

        fn load(&mut self, coordinate: ChunkCoordinate, state: ChunkState) {
            self.active_chunks.insert(
                coordinate,
                ChunkRecord {
                    state,
                    storage_slot_index: 3,
                    generation: 1,
                },
            );
        }

        fn ask(&self, query: WorldQuery) -> Value {
            let view = WorldView {
                active_chunks: &self.active_chunks,
                counters: WorkerCounters::default(),
                mirror: &self.mirror,
                mirror_requests: &self.mirror_requests,
                mirror_pins: &self.mirror_pins,
                multiblock: &self.multiblock,
                edit: &self.edit,
                fluid: &self.fluid,
            };
            answer_world_query(&query, &view, &self.catalog).expect("resposta")
        }

        fn block(&self, position: [i32; 3], load: bool) -> Value {
            self.ask(WorldQuery::Block { position, load })
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    fn empty_assets() -> MultiblockAssetsView {
        MultiblockAssetsView {
            structure_definitions: Vec::new(),
            structure_handlers: Vec::new(),
            structure_palette_entries: Vec::new(),
            structure_params: Vec::new(),
            structure_terrain_fits: Vec::new(),
            structure_roads: Vec::new(),
            vegetation_structure_ids: Default::default(),
            wfc_areas: Vec::new(),
            hydrology_tiles: Default::default(),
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

    fn page(limit: usize, offset: usize) -> Page {
        Page { limit, offset }
    }

    #[test]
    fn chunks_are_counted_filtered_paged_and_ordered() {
        let mut world = World::new();
        world.load([1, 0, 0], ChunkState::Renderable);
        world.load([-2, 0, 0], ChunkState::Renderable);
        world.load([0, 5, 0], ChunkState::Renderable);
        world.load([0, 0, 0], ChunkState::Empty);

        let all = world.ask(WorldQuery::Chunks {
            state: None,
            page: page(0, 0),
        });
        assert_eq!(all["total"], 4);
        assert_eq!(
            all["counts_by_state"],
            json!({ "cached": 0, "empty": 1, "generating": 0, "renderable": 3 })
        );
        assert_eq!(all["chunks"], json!([]));

        let filtered = world.ask(WorldQuery::Chunks {
            state: Some(ChunkState::Renderable),
            page: page(2, 1),
        });
        assert_eq!(filtered["total"], 3);
        assert_eq!(filtered["counts_by_state"]["empty"], 0);
        assert_eq!(filtered["chunks"][0]["coordinate"], json!([0, 5, 0]));
        assert_eq!(filtered["chunks"][1]["coordinate"], json!([1, 0, 0]));
        assert_eq!(filtered["chunks"][1]["state"], "renderable");

        let missing = world.ask(WorldQuery::Chunk {
            coordinate: [i32::MIN, 0, i32::MAX],
        });
        assert_eq!(missing["loaded"], false);
        assert_eq!(missing["state"], Value::Null);
    }

    #[test]
    fn block_comes_from_the_mirror_with_negative_coordinates() {
        let mut world = World::new();
        world.load([-1, -1, -1], ChunkState::Renderable);
        {
            let mut mirror = world.mirror.write();
            let index = mirror.acquire_page([-1, -1, -1]).expect("página");
            mirror.fill_empty(index, &[false, true]);
            mirror.journal_apply([-1, -1, -1], [-1, -2, -32], 1, &[false, true]);
        }
        let reply = world.block([-1, -2, -32], false);
        assert_eq!(reply["available"], true);
        assert_eq!(reply["block_id"], 1);
        assert_eq!(reply["block_name"], "core:stone");
        assert_eq!(reply["solid"], true);
        assert_eq!(reply["local"], json!([31, 30, 0]));
        assert_eq!(reply["chunk"]["coordinate"], json!([-1, -1, -1]));
        assert_eq!(reply["fluid"], Value::Null);
    }

    #[test]
    fn block_reports_why_it_is_unavailable() {
        let mut world = World::new();
        world.load([0, 0, 0], ChunkState::Empty);
        world.load([1, 0, 0], ChunkState::Renderable);
        world.load([2, 0, 0], ChunkState::Generating);

        let empty = world.block([1, 1, 1], true);
        assert_eq!(empty["available"], true);
        assert_eq!(empty["block_id"], 0);
        assert_eq!(empty["solid"], false);

        assert_eq!(world.block([32, 0, 0], false)["reason"], "not_in_mirror");
        assert_eq!(world.block([64, 0, 0], false)["reason"], "chunk_generating");
        for position in [[i32::MIN; 3], [i32::MAX; 3]] {
            let reply = world.block(position, true);
            assert_eq!(reply["reason"], "chunk_not_loaded");
            assert_eq!(reply["block_id"], Value::Null);
        }
        assert!(world.mirror_requests.lock().is_empty());
        assert!(!world.mirror_pins.contains([1, 0, 0]));

        world.block([32, 0, 0], true);
        world.block([33, 0, 0], true);
        assert_eq!(*world.mirror_requests.lock(), vec![[1, 0, 0]]);
        assert!(world.mirror_pins.contains([1, 0, 0]));
        assert!(!world.mirror_pins.contains([2, 0, 0]));
    }

    #[test]
    fn structures_are_filtered_by_name_handler_and_tag() {
        let world = World::new();
        {
            let mut registry = world.multiblock.lock();
            for definition in [0, 1, 1, 2] {
                registry.spawn(definition, [0, 0, 0], 0, 7, STRUCTURE_HANDLER_INVALID);
            }
            registry.instances[2].generation = 3;
            registry.instances[3].generation = 2;
            registry.instances[3].active = false;
        }
        let ask = |name: Option<&str>, handler: Option<&str>, tag: Option<&str>| {
            world.ask(WorldQuery::Structures {
                name: name.map(str::to_owned),
                handler: handler.map(str::to_owned),
                tag: tag.map(str::to_owned),
                page: page(1, 1),
            })
        };

        let all = ask(None, None, None);
        assert_eq!(all["total"], 3);
        assert_eq!(all["created_total"], 5);
        assert_eq!(
            all["counts_by_name"],
            json!({ "core:oak": 1, "core:pine": 2 })
        );
        assert_eq!(all["structures"][0]["index"], 1);
        assert_eq!(all["structures"].as_array().map(Vec::len), Some(1));

        assert_eq!(ask(Some("oak"), None, None)["total"], 1);
        assert_eq!(ask(Some("core:pine"), None, None)["total"], 2);
        assert_eq!(ask(None, Some("procedural_tree"), None)["total"], 3);
        assert_eq!(ask(None, Some("mod:procedural_tree"), None)["total"], 2);
        assert_eq!(ask(None, None, Some("trees"))["total"], 3);
        assert_eq!(ask(None, None, Some("core:houses"))["total"], 0);
        assert_eq!(ask(None, Some("house"), None)["created_total"], 5);
    }

    #[test]
    fn world_summary_reads_mirror_edits_and_structures() {
        let mut world = World::new();
        world.load([0, 0, 0], ChunkState::Empty);
        world.edit.lock().enqueue([0, 0, 0], 1);
        let reply = world.ask(WorldQuery::World);
        assert_eq!(reply["chunk_count"], 1);
        assert_eq!(reply["camera_chunk"], Value::Null);
        assert_eq!(reply["mirror"]["pool_pages"], 4);
        assert_eq!(reply["edits"]["queued"], 1);
        assert_eq!(reply["structures"]["active"], 0);
    }
}
