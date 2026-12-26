mod capture;
mod content;
mod ecs_state;
mod fluids;
mod living;
mod scheduler;
mod writer;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use thiserror::Error;
use tracing::{error, info, warn};
use vox_save::{OpenedWorld, PlayerState, RegionData, SaveDirectory, SaveError, SimulationState};
use vox_vpack::BiomeGlobals;

pub(crate) use crate::world_save::capture::{VoxelCapture, collect_voxel_capture};
pub(crate) use crate::world_save::content::ContentNames;
pub use crate::world_save::content::PaletteBinding;
pub use crate::world_save::ecs_state::restore_ecs_state;

use crate::ecs::EcsWorld;
use crate::mob::DormantMobRecord;
use crate::stateful_voxel::{DormantStructureRecord, DormantVoxelRecord};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::VoxelEngine;
use crate::voxel_fluid::DormantFluidRun;
use crate::voxel_fluid_worker::FluidCapture;
use crate::voxel_multiblock::SpawnedStructure;
use crate::voxel_types::ChunkCoordinate;
use crate::world_edits::WorldEditStore;
use crate::world_save::content::decode_voxel_edits;
use crate::world_save::ecs_state::{EcsCapture, capture_ecs_state};
use crate::world_save::fluids::take_fluid_chunks;
use crate::world_save::living::take_living_records;
use crate::world_save::scheduler::SaveScheduler;
use crate::world_save::writer::{CAPTURE_TIMEOUT, SaveJob, SaveService, SaveWriter};

#[derive(Debug, Error)]
pub enum WorldLoadError {
    #[error(
        "o mundo usa o bloco de índice {index}, que não existe na paleta. O arquivo está corrompido."
    )]
    BlockOutsidePalette { index: u32 },
    #[error("não foi possível iniciar a gravação do mundo: {0}")]
    Service(#[from] std::io::Error),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldSaveStatus {
    Ready,
    Recovered,
    Saving,
    Saved,
    Failed(String),
}

#[derive(Debug)]
pub struct LoadedWorld {
    opened: OpenedWorld,
}

#[derive(Debug, Default)]
pub struct InitialEdits {
    pub(crate) store: WorldEditStore,
    pub(crate) fluids: Vec<(ChunkCoordinate, Vec<DormantFluidRun>)>,
    pub(crate) spawned_structures: Vec<SpawnedStructure>,
}

#[derive(Debug, Default)]
pub struct RestoredState {
    pub player: Option<PlayerState>,
    pub simulation: Option<SimulationState>,
    pub chunk_ticks: BTreeMap<[i32; 3], u64>,
    pub bindings: PaletteBinding,
    pub voxel_entities: Vec<DormantVoxelRecord>,
    pub structures: Vec<((u32, [i32; 3]), DormantStructureRecord)>,
    pub mobs: Vec<DormantMobRecord>,
}

pub struct WorldSession {
    pub edits: InitialEdits,
    pub restored: RestoredState,
    pub controller: WorldSaveController,
}

pub(crate) struct SaveParts {
    pub(crate) ecs: EcsCapture,
    pub(crate) voxel: Receiver<VoxelCapture>,
    pub(crate) fluid: Option<Receiver<FluidCapture>>,
}

pub struct WorldSaveController {
    service: SaveService,
    scheduler: SaveScheduler,
    status: WorldSaveStatus,
    manual_requested: bool,
}

impl LoadedWorld {
    pub fn open(path: &Path) -> Result<Self, SaveError> {
        let _zone = vox_tracy::zone_span("save_load");
        let opened = SaveDirectory::open(path)?;
        if opened.recovered {
            warn!(
                "Mundo '{}': a ultima gravacao esta ilegivel; usando a gravacao anterior",
                opened.manifest.name
            );
        }
        info!(
            "Mundo '{}' aberto de '{}' (semente {})",
            opened.manifest.name,
            path.display(),
            opened.manifest.seed
        );
        Ok(Self { opened })
    }

    pub fn apply_seed(&self, globals: &mut BiomeGlobals) {
        globals.semente = self.opened.manifest.seed;
    }

    pub fn into_session(self, assets: &VoxelAssets) -> Result<WorldSession, WorldLoadError> {
        self.into_session_with(ContentNames::from_assets(assets))
    }

    pub(crate) fn into_session_with(
        self,
        names: ContentNames,
    ) -> Result<WorldSession, WorldLoadError> {
        let _zone = vox_tracy::zone_span("save_load");
        let OpenedWorld {
            session,
            manifest,
            mut regions,
            recovered,
        } = self.opened;
        let bindings = PaletteBinding::resolve(&manifest.palettes, &names);
        let decoded = decode_voxel_edits(&regions, &bindings)?;
        if decoded.orphan_count > 0 {
            warn!(
                "Mundo '{}': {} blocos de conteudo ausente viram ar e continuam gravados",
                manifest.name, decoded.orphan_count
            );
        }
        let chunk_ticks = take_captured_sections(&mut regions);
        let living = take_living_records(&mut regions, &bindings, &decoded.chunks);
        let fluids = take_fluid_chunks(&mut regions, &bindings.fluids);
        let restored = RestoredState {
            player: manifest.player.clone(),
            simulation: manifest.simulation,
            chunk_ticks,
            bindings,
            voxel_entities: living.voxel_entities,
            structures: living.structures,
            mobs: living.mobs,
        };
        let writer = SaveWriter::new(session, manifest, regions, fluids.loaded_sections, names);
        let controller = WorldSaveController {
            service: SaveService::start(writer)?,
            scheduler: SaveScheduler::default(),
            status: if recovered {
                WorldSaveStatus::Recovered
            } else {
                WorldSaveStatus::Ready
            },
            manual_requested: false,
        };
        Ok(WorldSession {
            edits: InitialEdits {
                store: WorldEditStore::from_chunks(decoded.chunks),
                fluids: fluids.chunks,
                spawned_structures: living.spawned_structures,
            },
            restored,
            controller,
        })
    }
}

impl WorldSaveController {
    pub fn status(&self) -> WorldSaveStatus {
        self.status.clone()
    }

    pub fn request_save(&mut self) {
        self.manual_requested = true;
    }

    pub fn update(
        &mut self,
        autosave_minutes: u32,
        ecs: &mut EcsWorld,
        voxel_engine: &VoxelEngine,
        block_names: &[String],
    ) {
        self.update_with(Instant::now(), autosave_minutes, || {
            capture_save_parts(ecs, voxel_engine, block_names)
        });
    }

    pub fn save_on_exit(
        &mut self,
        ecs: &mut EcsWorld,
        voxel_engine: &VoxelEngine,
        block_names: &[String],
    ) -> Result<(), String> {
        self.save_on_exit_with(Instant::now(), || {
            capture_save_parts(ecs, voxel_engine, block_names)
        })
    }

    pub(crate) fn update_with(
        &mut self,
        now: Instant,
        autosave_minutes: u32,
        mut capture: impl FnMut() -> Option<SaveParts>,
    ) {
        self.scheduler.mark_frame(now);
        let mut follow_up = false;
        while let Some(result) = self.service.try_result() {
            follow_up |= self.finish(result);
        }
        let manual = std::mem::take(&mut self.manual_requested) && self.scheduler.request_manual();
        if (follow_up || manual || self.scheduler.automatic_due(now, autosave_minutes))
            && let Err(message) = self.start(now, &mut capture)
        {
            error!("Falha ao gravar o mundo: {message}");
            self.status = WorldSaveStatus::Failed(message);
        }
    }

    pub(crate) fn save_on_exit_with(
        &mut self,
        now: Instant,
        mut capture: impl FnMut() -> Option<SaveParts>,
    ) -> Result<(), String> {
        if !self.scheduler.started() {
            return Ok(());
        }
        let started = self.start(now, &mut capture);
        while self.scheduler.in_flight() {
            let result = self.service.wait_result();
            self.finish(result);
        }
        started?;
        match &self.status {
            WorldSaveStatus::Failed(message) => Err(message.clone()),
            _ => Ok(()),
        }
    }

    fn start(
        &mut self,
        now: Instant,
        capture: &mut impl FnMut() -> Option<SaveParts>,
    ) -> Result<(), String> {
        let parts = capture().ok_or_else(|| "o personagem ainda nao existe".to_owned())?;
        self.service.submit(SaveJob {
            ecs: parts.ecs,
            voxel: parts.voxel,
            fluid: parts.fluid,
            session_seconds: self.scheduler.session_seconds(now),
            saved_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs()),
            capture_timeout: CAPTURE_TIMEOUT,
        })?;
        self.scheduler.begin(now);
        self.status = WorldSaveStatus::Saving;
        Ok(())
    }

    fn finish(&mut self, result: Result<(), String>) -> bool {
        let follow_up = self.scheduler.finish();
        self.status = match result {
            Ok(()) if self.scheduler.in_flight() || follow_up => WorldSaveStatus::Saving,
            Ok(()) => WorldSaveStatus::Saved,
            Err(message) => {
                error!("Falha ao gravar o mundo: {message}");
                WorldSaveStatus::Failed(message)
            }
        };
        follow_up
    }
}

fn capture_save_parts(
    ecs: &mut EcsWorld,
    voxel_engine: &VoxelEngine,
    block_names: &[String],
) -> Option<SaveParts> {
    let ecs = capture_ecs_state(ecs, block_names)?;
    Some(SaveParts {
        ecs,
        voxel: voxel_engine.request_world_capture(),
        fluid: voxel_engine.request_fluid_capture(),
    })
}

fn take_captured_sections(regions: &mut BTreeMap<[i32; 3], RegionData>) -> BTreeMap<[i32; 3], u64> {
    let mut chunk_ticks = HashMap::new();
    for region in regions.values_mut() {
        region.voxel_edits.clear();
        chunk_ticks.extend(std::mem::take(&mut region.chunk_ticks));
    }
    chunk_ticks.into_iter().collect()
}
