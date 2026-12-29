use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tracing::{info, warn};
use vox_save::{RegionChanges, SaveSession, WorldManifest};

use crate::world_regions::RegionCoordinate;
use crate::world_save::SaveParts;
use crate::world_save::catalog::RegionCatalog;
use crate::world_save::content::merge_mods;
use crate::world_save::region_content::{PreservedRegion, WorldContent, encode_regions};

pub(super) const CAPTURE_TIMEOUT: Duration = Duration::from_secs(30);
const RESULT_TIMEOUT: Duration = Duration::from_secs(150);

pub(super) struct SaveJob {
    pub(super) parts: SaveParts,
    pub(super) resident_regions: BTreeSet<RegionCoordinate>,
    pub(super) session_seconds: u64,
    pub(super) saved_at: u64,
    pub(super) capture_timeout: Duration,
}

pub(super) struct SaveWriter {
    session: SaveSession,
    manifest: WorldManifest,
    catalog: Arc<RegionCatalog>,
    played_seconds_before: u64,
}

pub(super) struct SaveService {
    jobs: Option<SyncSender<WriterJob>>,
    results: Receiver<Result<(), String>>,
    detached: Receiver<(RegionCoordinate, Result<(), String>)>,
    thread: Option<JoinHandle<()>>,
    hung: bool,
}

enum WriterJob {
    Save(SaveJob),
    Detach(RegionCoordinate, SaveParts),
}

impl SaveWriter {
    pub(super) fn new(
        session: SaveSession,
        manifest: WorldManifest,
        catalog: Arc<RegionCatalog>,
    ) -> Self {
        let played_seconds_before = manifest.played_seconds;
        Self {
            session,
            manifest,
            catalog,
            played_seconds_before,
        }
    }

    fn write(&mut self, job: SaveJob) -> Result<(), String> {
        let player = job.parts.ecs.player.clone();
        let simulation = job.parts.ecs.simulation;
        let content = receive_content(job.parts, job.capture_timeout)?;
        let changes = {
            let _zone = vox_tracy::zone_span("save_encode");
            self.encode_changes(content, job.resident_regions)?
        };
        let mut manifest = self.manifest.clone();
        manifest.palettes = self.catalog.palettes();
        if player.is_some() {
            manifest.player = player;
        }
        manifest.simulation = Some(simulation);
        manifest.mods = merge_mods(&self.manifest.mods, &self.catalog.names().mods);
        manifest.played_seconds = self.played_seconds_before + job.session_seconds;
        manifest.last_saved_at = Some(job.saved_at);
        let report = {
            let _zone = vox_tracy::zone_span("save_write");
            self.session
                .commit(manifest.clone(), &changes)
                .map_err(|error| error.to_string())?
        };
        self.catalog.finish_commit(self.session.regions().clone());
        self.manifest = manifest;
        vox_tracy::plot_f64("save_bytes_written", report.bytes_written as f64);
        info!(
            "Mundo gravado: {} regioes e {} bytes",
            report.regions_written, report.bytes_written
        );
        Ok(())
    }

    fn detach(&self, region: RegionCoordinate, parts: SaveParts) -> Result<(), String> {
        let content = receive_content(parts, CAPTURE_TIMEOUT)?;
        let _zone = vox_tracy::zone_span("save_region_detach");
        let preserved = BTreeMap::from([(region, self.catalog.preserved(region))]);
        let bytes = self
            .encode(content, preserved)?
            .remove(&region)
            .unwrap_or_default();
        self.catalog.detach(region, bytes);
        Ok(())
    }

    fn encode_changes(
        &self,
        mut content: WorldContent,
        resident_regions: BTreeSet<RegionCoordinate>,
    ) -> Result<RegionChanges, String> {
        let mut preserved: BTreeMap<RegionCoordinate, PreservedRegion> = resident_regions
            .iter()
            .map(|&region| (region, self.catalog.preserved(region)))
            .collect();
        let mut unreadable_regions = Vec::new();
        for region in content.touched_regions() {
            if resident_regions.contains(&region) {
                continue;
            }
            match self.catalog.read(region) {
                Ok((stored, stored_preserved)) => {
                    content.fill_from(stored);
                    preserved.insert(region, stored_preserved);
                }
                Err(error) => {
                    warn!("Regiao {region:?} ilegivel; o arquivo dela foi mantido: {error}");
                    unreadable_regions.push(region);
                }
            }
        }
        let mut changes = self.encode(content, preserved)?;
        for region in unreadable_regions {
            changes.remove(&region);
        }
        for (region, bytes) in self.catalog.detached() {
            changes
                .entry(region)
                .or_insert_with(|| bytes.map(|bytes| bytes.to_vec()));
        }
        Ok(changes)
    }

    fn encode(
        &self,
        content: WorldContent,
        preserved: BTreeMap<RegionCoordinate, PreservedRegion>,
    ) -> Result<RegionChanges, String> {
        let mut palettes = self.catalog.palettes();
        let regions = encode_regions(content, preserved, &mut palettes, self.catalog.names());
        self.catalog.set_palettes(palettes);
        regions
            .into_iter()
            .map(|(region, data)| {
                if data.is_empty() {
                    return Ok((region, None));
                }
                data.encode()
                    .map(|bytes| (region, Some(bytes)))
                    .map_err(|error| error.to_string())
            })
            .collect()
    }
}

impl SaveService {
    pub(super) fn start(mut writer: SaveWriter) -> io::Result<Self> {
        let (job_sender, job_receiver) = mpsc::sync_channel::<WriterJob>(32);
        let (result_sender, result_receiver) = mpsc::channel();
        let (detached_sender, detached_receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("world_save".to_owned())
            .spawn(move || {
                vox_tracy::set_thread_name("world_save");
                for job in job_receiver {
                    let has_receiver = match job {
                        WriterJob::Save(job) => {
                            let result = run_guarded(|| writer.write(job));
                            result_sender.send(result).is_ok()
                        }
                        WriterJob::Detach(region, parts) => {
                            let result = run_guarded(|| writer.detach(region, parts));
                            detached_sender.send((region, result)).is_ok()
                        }
                    };
                    if !has_receiver {
                        break;
                    }
                }
            })?;
        Ok(Self {
            jobs: Some(job_sender),
            results: result_receiver,
            detached: detached_receiver,
            thread: Some(thread),
            hung: false,
        })
    }

    pub(super) fn submit(&self, job: SaveJob) -> Result<(), String> {
        self.send(WriterJob::Save(job))
    }

    pub(super) fn detach(&self, region: RegionCoordinate, parts: SaveParts) -> Result<(), String> {
        self.send(WriterJob::Detach(region, parts))
    }

    pub(super) fn try_detached(&self) -> Option<(RegionCoordinate, Result<(), String>)> {
        self.detached.try_recv().ok()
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

    fn send(&self, job: WriterJob) -> Result<(), String> {
        let Some(jobs) = self.jobs.as_ref() else {
            return Err("a thread de gravacao parou".to_owned());
        };
        jobs.try_send(job).map_err(|error| match error {
            TrySendError::Full(_) => "a fila de gravacao esta cheia".to_owned(),
            TrySendError::Disconnected(_) => "a thread de gravacao parou".to_owned(),
        })
    }
}

impl Drop for SaveService {
    fn drop(&mut self) {
        self.jobs = None;
        drop(std::mem::replace(&mut self.results, mpsc::channel().1));
        drop(std::mem::replace(&mut self.detached, mpsc::channel().1));
        if let Some(thread) = self.thread.take()
            && !self.hung
        {
            let _ = thread.join();
        }
    }
}

fn run_guarded(write: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    catch_unwind(AssertUnwindSafe(write))
        .unwrap_or_else(|_| Err("falha interna na gravacao".to_owned()))
}

fn receive_content(parts: SaveParts, timeout: Duration) -> Result<WorldContent, String> {
    let voxel = parts
        .voxel
        .recv_timeout(timeout)
        .map_err(|error| match error {
            RecvTimeoutError::Timeout => "a captura dos blocos nao respondeu a tempo",
            RecvTimeoutError::Disconnected => "a captura dos blocos falhou",
        })?;
    let fluids = parts
        .fluid
        .map(|receiver| {
            receiver.recv_timeout(timeout).map_err(|error| match error {
                RecvTimeoutError::Timeout => "a captura dos liquidos nao respondeu a tempo",
                RecvTimeoutError::Disconnected => "a captura dos liquidos falhou",
            })
        })
        .transpose()?;
    Ok(WorldContent {
        voxel,
        records: parts.ecs.records,
        fluids,
    })
}
