mod capture;
mod catalog;
mod content;
mod ecs_state;
mod fluids;
mod living;
mod region_content;
mod residency;
mod scheduler;
mod writer;

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use thiserror::Error;
use tracing::{error, info, warn};
use vox_save::{OpenedWorld, PlayerState, SaveDirectory, SaveError, SimulationState};
use vox_vpack::BiomeGlobals;

pub(crate) use crate::world_save::capture::{VoxelCapture, collect_voxel_capture};
pub(crate) use crate::world_save::content::ContentNames;
pub use crate::world_save::ecs_state::restore_ecs_state;

use crate::ecs::EcsWorld;
use crate::mob::active_mob_regions;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::{VoxelEngine, chunk_coordinate_from_world};
use crate::voxel_fluid_worker::FluidCapture;
use crate::voxel_types::ChunkCoordinate;
use crate::world_regions::RegionCoordinate;
use crate::world_save::catalog::RegionCatalog;
use crate::world_save::ecs_state::{
    EcsCapture, capture_ecs_state, extract_region_records, restore_region_records,
};
use crate::world_save::region_content::WorldContent;
use crate::world_save::residency::{RegionOwners, RegionResidency};
use crate::world_save::scheduler::SaveScheduler;
use crate::world_save::writer::{CAPTURE_TIMEOUT, SaveJob, SaveService, SaveWriter};

#[derive(Debug, Error)]
pub enum WorldLoadError {
    #[error("não foi possível iniciar a gravação do mundo: {0}")]
    Service(#[from] std::io::Error),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldSaveStatus {
    Ready,
    Recovered,
    Saving,
    Saved,
    RegionUnreadable,
    Failed(String),
}

#[derive(Debug)]
pub struct LoadedWorld {
    opened: OpenedWorld,
}

#[derive(Debug, Default)]
pub struct RestoredState {
    pub player: Option<PlayerState>,
    pub simulation: Option<SimulationState>,
}

pub struct WorldSession {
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
    residency: RegionResidency,
    scheduler: SaveScheduler,
    status: WorldSaveStatus,
    manual_requested: bool,
    start_pending: bool,
}

struct EngineOwners<'a> {
    ecs: &'a mut EcsWorld,
    voxel_engine: &'a VoxelEngine,
    block_names: &'a [String],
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
            recovered,
        } = self.opened;
        let restored = RestoredState {
            player: manifest.player.clone(),
            simulation: manifest.simulation,
        };
        let catalog = Arc::new(RegionCatalog::new(
            &session,
            manifest.palettes.clone(),
            names,
        ));
        let writer = SaveWriter::new(session, manifest, Arc::clone(&catalog));
        let controller = WorldSaveController {
            service: SaveService::start(writer)?,
            residency: RegionResidency::start(catalog)?,
            scheduler: SaveScheduler::default(),
            status: if recovered {
                WorldSaveStatus::Recovered
            } else {
                WorldSaveStatus::Ready
            },
            manual_requested: false,
            start_pending: false,
        };
        Ok(WorldSession {
            restored,
            controller,
        })
    }
}

impl RegionOwners for EngineOwners<'_> {
    fn camera_chunk(&self) -> ChunkCoordinate {
        chunk_coordinate_from_world(self.ecs.render_pose().position.to_array())
    }

    fn load_radius(&self) -> i32 {
        self.voxel_engine.region_load_radius()
    }

    fn restore_region(&mut self, region: RegionCoordinate, content: WorldContent) {
        restore_region_records(&mut self.ecs.world, content.records);
        self.voxel_engine
            .restore_region(region, content.voxel, content.fluids.unwrap_or_default());
    }

    fn close_region(&mut self, region: RegionCoordinate) {
        self.voxel_engine.close_region(region);
    }

    fn reopen_region(&mut self, region: RegionCoordinate) {
        self.voxel_engine.reopen_region(region);
    }

    fn take_quiet_regions(&mut self) -> Vec<RegionCoordinate> {
        self.voxel_engine.take_quiet_regions()
    }

    fn extract_region(&mut self, region: RegionCoordinate) -> SaveParts {
        SaveParts {
            ecs: EcsCapture {
                records: extract_region_records(&mut self.ecs.world, region),
                ..EcsCapture::default()
            },
            voxel: self.voxel_engine.extract_region_voxels(region),
            fluid: self.voxel_engine.extract_region_fluids(region),
        }
    }

    fn active_mob_regions(&mut self) -> HashSet<RegionCoordinate> {
        active_mob_regions(&mut self.ecs.world)
    }

    fn capture(&mut self) -> Option<SaveParts> {
        Some(SaveParts {
            ecs: capture_ecs_state(self.ecs, self.block_names)?,
            voxel: self.voxel_engine.request_world_capture(),
            fluid: self.voxel_engine.request_fluid_capture(),
        })
    }
}

impl WorldSaveController {
    pub fn status(&self) -> WorldSaveStatus {
        let hides_unreadable = matches!(
            self.status,
            WorldSaveStatus::Saving | WorldSaveStatus::Failed(_)
        );
        if self.residency.has_unreadable() && !hides_unreadable {
            return WorldSaveStatus::RegionUnreadable;
        }
        self.status.clone()
    }

    pub fn loaded_regions_for_reload(&mut self) -> Vec<[i32; 3]> {
        self.residency.keep_loaded_regions()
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
        self.update_with_owners(
            Instant::now(),
            autosave_minutes,
            &mut EngineOwners {
                ecs,
                voxel_engine,
                block_names,
            },
        );
    }

    pub fn save_on_exit(
        &mut self,
        ecs: &mut EcsWorld,
        voxel_engine: &VoxelEngine,
        block_names: &[String],
    ) -> Result<(), String> {
        self.save_on_exit_with_owners(
            Instant::now(),
            &mut EngineOwners {
                ecs,
                voxel_engine,
                block_names,
            },
        )
    }

    pub(crate) fn update_with_owners(
        &mut self,
        now: Instant,
        autosave_minutes: u32,
        owners: &mut impl RegionOwners,
    ) {
        self.scheduler.mark_frame(now);
        self.finish_detached_regions();
        let service = &self.service;
        let mut detach_failure = None;
        self.residency.update(now, owners, |region, parts| {
            if let Err(message) = service.detach(region, parts) {
                detach_failure = Some(message);
            }
        });
        while let Some(result) = self.service.try_result() {
            self.start_pending |= self.finish(result);
        }
        if let Some(message) = detach_failure {
            self.fail(message);
        }
        let manual = std::mem::take(&mut self.manual_requested) && self.scheduler.request_manual();
        self.start_pending |= manual || self.scheduler.automatic_due(now, autosave_minutes);
        if !self.start_pending {
            return;
        }
        self.status = WorldSaveStatus::Saving;
        let mob_regions = owners.active_mob_regions();
        if !self.residency.prepare_for_save(now, mob_regions, owners) {
            return;
        }
        self.start_pending = false;
        if let Err(message) = self.start(now, owners) {
            self.fail(message);
        }
    }

    pub(crate) fn save_on_exit_with_owners(
        &mut self,
        now: Instant,
        owners: &mut impl RegionOwners,
    ) -> Result<(), String> {
        if !self.scheduler.started() {
            return Ok(());
        }
        let started = self.start(now, owners);
        while self.scheduler.in_flight() {
            let result = self.service.wait_result();
            self.finish(result);
        }
        started?;
        self.finish_detached_regions();
        match &self.status {
            WorldSaveStatus::Failed(message) => Err(message.clone()),
            _ => Ok(()),
        }
    }

    fn finish_detached_regions(&mut self) {
        while let Some((region, result)) = self.service.try_detached() {
            self.residency.finish_detach(region);
            if let Err(message) = result {
                self.fail(format!("a regiao {region:?} nao foi guardada: {message}"));
            }
        }
    }

    fn fail(&mut self, message: String) {
        error!("Falha ao gravar o mundo: {message}");
        self.status = WorldSaveStatus::Failed(message);
    }

    fn start(&mut self, now: Instant, owners: &mut impl RegionOwners) -> Result<(), String> {
        let parts = owners
            .capture()
            .ok_or_else(|| "o personagem ainda nao existe".to_owned())?;
        self.service.submit(SaveJob {
            parts,
            resident_regions: self.residency.resident_regions(),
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
