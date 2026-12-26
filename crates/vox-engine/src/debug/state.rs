use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;

use crate::debug::api::mailbox::QueryMailbox;
use crate::debug::api::world_queries::WorldQuery;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_types::ChunkCoordinate;

const MIRROR_PIN_DURATION: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct WorldDebugPort {
    pub(crate) mailbox: QueryMailbox<WorldQuery>,
    pub(crate) catalog: NameCatalog,
    pub(crate) mirror_pins: MirrorPins,
}

#[derive(Default)]
pub(crate) struct MirrorPins(Mutex<HashMap<ChunkCoordinate, Instant>>);

#[derive(Default)]
pub(crate) struct NameCatalog {
    pub(crate) block_names: Vec<String>,
    pub(crate) structure_names: Vec<String>,
    pub(crate) structure_handlers: Vec<String>,
    pub(crate) structure_tags: Vec<(String, String)>,
    pub(crate) fluid_names: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Page {
    pub(crate) limit: usize,
    pub(crate) offset: usize,
}

#[derive(Serialize)]
pub(crate) struct ChunkReply {
    pub(crate) coordinate: ChunkCoordinate,
    pub(crate) loaded: bool,
    pub(crate) state: Option<&'static str>,
    pub(crate) storage_slot_index: Option<u32>,
    pub(crate) generation: Option<u32>,
}

#[derive(Serialize)]
pub(crate) struct ChunkListReply {
    pub(crate) total: usize,
    pub(crate) counts_by_state: BTreeMap<&'static str, usize>,
    pub(crate) offset: usize,
    pub(crate) limit: usize,
    pub(crate) chunks: Vec<ChunkReply>,
}

#[derive(Serialize)]
pub(crate) struct BlockReply {
    pub(crate) position: [i32; 3],
    pub(crate) local: [i32; 3],
    pub(crate) chunk: ChunkReply,
    pub(crate) available: bool,
    pub(crate) reason: Option<&'static str>,
    pub(crate) block_id: Option<u16>,
    pub(crate) block_name: Option<String>,
    pub(crate) solid: Option<bool>,
    pub(crate) fluid: Option<FluidReply>,
}

#[derive(Serialize)]
pub(crate) struct FluidReply {
    pub(crate) fluid_id: u8,
    pub(crate) fluid_name: Option<String>,
    pub(crate) mass: u16,
    pub(crate) fill_fraction: f32,
    pub(crate) flow_xz: [f32; 2],
}

#[derive(Serialize)]
pub(crate) struct StructureReply {
    pub(crate) index: usize,
    pub(crate) generation: u32,
    pub(crate) definition_index: u32,
    pub(crate) name: String,
    pub(crate) handler: String,
    pub(crate) anchor: [i32; 3],
    pub(crate) rotation_yaw: u32,
    pub(crate) bounds_min: [i32; 3],
    pub(crate) bounds_max: [i32; 3],
    pub(crate) voxel_count: u32,
    pub(crate) active_chunk_count: u32,
    pub(crate) instance_seed: u32,
}

#[derive(Serialize)]
pub(crate) struct StructureListReply {
    pub(crate) total: usize,
    pub(crate) created_total: u64,
    pub(crate) counts_by_name: BTreeMap<String, usize>,
    pub(crate) counts_by_handler: BTreeMap<String, usize>,
    pub(crate) offset: usize,
    pub(crate) limit: usize,
    pub(crate) structures: Vec<StructureReply>,
}

#[derive(Serialize)]
pub(crate) struct WorldReply {
    pub(crate) revision: u64,
    pub(crate) camera_chunk: Option<ChunkCoordinate>,
    pub(crate) chunk_count: usize,
    pub(crate) visible_chunk_count: usize,
    pub(crate) slots: SlotCounters,
    pub(crate) generation_queues: GenerationCounters,
    pub(crate) batches_in_flight: usize,
    pub(crate) highest_completed_compute_value: u64,
    pub(crate) mirror: MirrorReply,
    pub(crate) edits: EditReply,
    pub(crate) structures: StructureCounters,
}

#[derive(Clone, Copy, Default, Serialize)]
pub(crate) struct SlotCounters {
    pub(crate) resident: u32,
    pub(crate) free: usize,
    pub(crate) retiring: usize,
    pub(crate) retiring_compute: usize,
    pub(crate) starved: bool,
    pub(crate) empty_chunks_active: usize,
    pub(crate) saved_total: u64,
}

#[derive(Clone, Copy, Default, Serialize)]
pub(crate) struct GenerationCounters {
    pub(crate) pending_tasks: usize,
    pub(crate) pending_exports: usize,
    pub(crate) pending_empty_transitions: usize,
}

#[derive(Serialize)]
pub(crate) struct MirrorReply {
    pub(crate) pool_pages: usize,
    pub(crate) free_pages: usize,
    pub(crate) live_pages: usize,
    pub(crate) pending_retries: i32,
    pub(crate) materialized_total: u64,
    pub(crate) pool_misses: u64,
    pub(crate) ring_misses: u64,
}

#[derive(Serialize)]
pub(crate) struct EditReply {
    pub(crate) queued: usize,
    pub(crate) pending_chunks: usize,
    pub(crate) applied: u64,
    pub(crate) noop: u64,
    pub(crate) rejected: u64,
    pub(crate) deferred: u64,
}

#[derive(Serialize)]
pub(crate) struct StructureCounters {
    pub(crate) active: usize,
    pub(crate) created_total: u64,
    pub(crate) pending_mutations: i64,
}

impl WorldDebugPort {
    pub(crate) fn from_assets(assets: &VoxelAssets) -> Self {
        Self {
            mailbox: QueryMailbox::default(),
            mirror_pins: MirrorPins::default(),
            catalog: NameCatalog {
                block_names: assets.block_names.clone(),
                structure_names: assets.structure_names.clone(),
                structure_handlers: assets.structure_handlers.clone(),
                structure_tags: assets
                    .structure_tags
                    .iter()
                    .map(|tag| (tag.tag_name.clone(), tag.structure_name.clone()))
                    .collect(),
                fluid_names: assets.fluid_names.clone(),
            },
        }
    }
}

impl MirrorPins {
    pub(crate) fn pin(&self, coordinate: ChunkCoordinate) {
        self.0
            .lock()
            .insert(coordinate, Instant::now() + MIRROR_PIN_DURATION);
    }

    pub(crate) fn contains(&self, coordinate: ChunkCoordinate) -> bool {
        self.0.lock().contains_key(&coordinate)
    }

    pub(crate) fn remove_expired(&self, now: Instant) -> bool {
        let mut pins = self.0.lock();
        let count_before = pins.len();
        pins.retain(|_, expires_at| *expires_at > now);
        pins.len() != count_before
    }
}

impl NameCatalog {
    pub(crate) fn block_name(&self, block_id: u32) -> Option<String> {
        self.block_names.get(block_id as usize).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_pin_is_reported_once_and_removed() {
        let pins = MirrorPins::default();
        pins.pin([4, 0, 0]);
        let pinned_at = Instant::now();
        assert!(!pins.remove_expired(pinned_at));
        assert!(pins.contains([4, 0, 0]));
        let after_expiration = pinned_at + MIRROR_PIN_DURATION;
        assert!(pins.remove_expired(after_expiration));
        assert!(!pins.contains([4, 0, 0]));
        assert!(!pins.remove_expired(after_expiration));
    }
}
