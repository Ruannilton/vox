use std::collections::BTreeMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tracing::info;
use vox_save::{RegionData, SaveSession, WorldManifest, region_of_chunk};

use crate::voxel_fluid_worker::FluidCapture;
use crate::world_save::VoxelCapture;
use crate::world_save::content::{ContentNames, encode_voxel_edits, merge_mods};
use crate::world_save::ecs_state::EcsCapture;
use crate::world_save::fluids::{FluidSections, encode_fluids};
use crate::world_save::living::encode_living_records;

pub(super) const CAPTURE_TIMEOUT: Duration = Duration::from_secs(30);
const RESULT_TIMEOUT: Duration = Duration::from_secs(150);

pub(super) struct SaveJob {
    pub(super) ecs: EcsCapture,
    pub(super) voxel: Receiver<VoxelCapture>,
    pub(super) fluid: Option<Receiver<FluidCapture>>,
    pub(super) session_seconds: u64,
    pub(super) saved_at: u64,
    pub(super) capture_timeout: Duration,
}

pub(super) struct SaveWriter {
    session: SaveSession,
    manifest: WorldManifest,
    preserved: BTreeMap<[i32; 3], RegionData>,
    loaded_fluids: FluidSections,
    names: ContentNames,
    played_seconds_before: u64,
}

pub(super) struct SaveService {
    jobs: Option<Sender<SaveJob>>,
    results: Receiver<Result<(), String>>,
    thread: Option<JoinHandle<()>>,
    hung: bool,
}

impl SaveWriter {
    pub(super) fn new(
        session: SaveSession,
        manifest: WorldManifest,
        preserved: BTreeMap<[i32; 3], RegionData>,
        loaded_fluids: FluidSections,
        names: ContentNames,
    ) -> Self {
        let played_seconds_before = manifest.played_seconds;
        Self {
            session,
            manifest,
            preserved,
            loaded_fluids,
            names,
            played_seconds_before,
        }
    }

    fn write(&mut self, job: SaveJob) -> Result<(), String> {
        let voxel = job
            .voxel
            .recv_timeout(job.capture_timeout)
            .map_err(|error| match error {
                RecvTimeoutError::Timeout => "a captura dos blocos nao respondeu a tempo",
                RecvTimeoutError::Disconnected => "a captura dos blocos falhou",
            })?;
        let fluid = job
            .fluid
            .map(|receiver| {
                receiver
                    .recv_timeout(job.capture_timeout)
                    .map_err(|error| match error {
                        RecvTimeoutError::Timeout => "a captura dos liquidos nao respondeu a tempo",
                        RecvTimeoutError::Disconnected => "a captura dos liquidos falhou",
                    })
            })
            .transpose()?;
        let (manifest, regions) = {
            let _zone = vox_tracy::zone_span("save_encode");
            self.compose(job.ecs, voxel, fluid, job.session_seconds, job.saved_at)
        };
        let report = {
            let _zone = vox_tracy::zone_span("save_write");
            self.session
                .commit(manifest.clone(), &regions)
                .map_err(|error| error.to_string())?
        };
        self.manifest = manifest;
        vox_tracy::plot_f64("save_bytes_written", report.bytes_written as f64);
        info!(
            "Mundo gravado: {} regioes e {} bytes",
            report.regions_written, report.bytes_written
        );
        Ok(())
    }

    fn compose(
        &self,
        ecs: EcsCapture,
        voxel: VoxelCapture,
        fluid: Option<FluidCapture>,
        session_seconds: u64,
        saved_at: u64,
    ) -> (WorldManifest, BTreeMap<[i32; 3], RegionData>) {
        let mut manifest = self.manifest.clone();
        let mut regions = self.preserved.clone();
        let edits = encode_voxel_edits(
            &voxel.chunks,
            &mut manifest.palettes.blocks,
            &self.names.blocks,
        );
        for (region, voxel_edits) in edits {
            regions.entry(region).or_default().voxel_edits = voxel_edits;
        }
        encode_living_records(
            &mut regions,
            &mut manifest.palettes,
            &self.names,
            &ecs,
            &voxel,
        );
        encode_fluids(
            &mut regions,
            &self.loaded_fluids,
            &mut manifest.palettes.fluids,
            &self.names.fluids,
            fluid,
        );
        for (chunk, tick) in ecs.chunk_ticks {
            regions
                .entry(region_of_chunk(chunk))
                .or_default()
                .chunk_ticks
                .insert(chunk, tick);
        }
        if ecs.player.is_some() {
            manifest.player = ecs.player;
        }
        manifest.simulation = Some(ecs.simulation);
        manifest.mods = merge_mods(&self.manifest.mods, &self.names.mods);
        manifest.played_seconds = self.played_seconds_before + session_seconds;
        manifest.last_saved_at = Some(saved_at);
        (manifest, regions)
    }
}

impl SaveService {
    pub(super) fn start(mut writer: SaveWriter) -> io::Result<Self> {
        let (job_sender, job_receiver) = mpsc::channel::<SaveJob>();
        let (result_sender, result_receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("world_save".to_owned())
            .spawn(move || {
                vox_tracy::set_thread_name("world_save");
                for job in job_receiver {
                    let result = catch_unwind(AssertUnwindSafe(|| writer.write(job)))
                        .unwrap_or_else(|_| Err("falha interna na gravacao".to_owned()));
                    if result_sender.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            jobs: Some(job_sender),
            results: result_receiver,
            thread: Some(thread),
            hung: false,
        })
    }

    pub(super) fn submit(&self, job: SaveJob) -> Result<(), String> {
        self.jobs
            .as_ref()
            .and_then(|jobs| jobs.send(job).ok())
            .ok_or_else(|| "a thread de gravacao parou".to_owned())
    }

    pub(super) fn try_result(&self) -> Option<Result<(), String>> {
        self.results.try_recv().ok()
    }

    pub(super) fn wait_result(&mut self) -> Result<(), String> {
        match self.results.recv_timeout(RESULT_TIMEOUT) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                self.hung = true;
                Err("a gravacao nao terminou a tempo".to_owned())
            }
            Err(RecvTimeoutError::Disconnected) => Err("a thread de gravacao parou".to_owned()),
        }
    }
}

impl Drop for SaveService {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take()
            && !self.hung
        {
            let _ = thread.join();
        }
    }
}
