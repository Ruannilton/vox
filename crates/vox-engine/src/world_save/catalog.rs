use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};

use parking_lot::Mutex;
use vox_save::{NamePalettes, RegionData, RegionReference, SaveDirectory, SaveError, SaveSession};

use crate::world_regions::RegionCoordinate;
use crate::world_save::content::{ContentNames, PaletteBinding};
use crate::world_save::region_content::{PreservedRegion, WorldContent, decode_region};

pub(super) type DetachedRegions = BTreeMap<RegionCoordinate, Option<Arc<Vec<u8>>>>;

pub(super) struct RegionCatalog {
    directory: PathBuf,
    names: ContentNames,
    state: Mutex<CatalogState>,
}

pub(super) struct RegionReader {
    requests: Option<SyncSender<RegionCoordinate>>,
    results: Receiver<(RegionCoordinate, Result<WorldContent, SaveError>)>,
    thread: Option<JoinHandle<()>>,
}

struct CatalogState {
    palettes: NamePalettes,
    references: BTreeMap<RegionCoordinate, RegionReference>,
    detached: DetachedRegions,
    preserved: BTreeMap<RegionCoordinate, PreservedRegion>,
}

impl RegionCatalog {
    pub(super) fn new(session: &SaveSession, palettes: NamePalettes, names: ContentNames) -> Self {
        Self {
            directory: session.directory().to_path_buf(),
            names,
            state: Mutex::new(CatalogState {
                palettes,
                references: session.regions().clone(),
                detached: DetachedRegions::new(),
                preserved: BTreeMap::new(),
            }),
        }
    }

    pub(super) fn names(&self) -> &ContentNames {
        &self.names
    }

    pub(super) fn palettes(&self) -> NamePalettes {
        self.state.lock().palettes.clone()
    }

    pub(super) fn set_palettes(&self, palettes: NamePalettes) {
        self.state.lock().palettes = palettes;
    }

    pub(super) fn has_stored(&self, region: RegionCoordinate) -> bool {
        let state = self.state.lock();
        match state.detached.get(&region) {
            Some(detached) => detached.is_some(),
            None => state.references.contains_key(&region),
        }
    }

    #[cfg(test)]
    pub(super) fn stored_regions(&self) -> Vec<RegionCoordinate> {
        self.state.lock().references.keys().copied().collect()
    }

    pub(super) fn detached(&self) -> DetachedRegions {
        self.state.lock().detached.clone()
    }

    pub(super) fn preserved(&self, region: RegionCoordinate) -> PreservedRegion {
        self.state
            .lock()
            .preserved
            .get(&region)
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn detach(&self, region: RegionCoordinate, bytes: Option<Vec<u8>>) {
        let mut state = self.state.lock();
        state.preserved.remove(&region);
        let stored_crc32 = state
            .references
            .get(&region)
            .map(|reference| reference.crc32);
        if bytes.as_deref().map(crc32fast::hash) == stored_crc32 {
            state.detached.remove(&region);
        } else {
            state.detached.insert(region, bytes.map(Arc::new));
        }
        vox_tracy::plot_f64("save_regions_detached", state.detached.len() as f64);
    }

    pub(super) fn finish_commit(&self, references: BTreeMap<RegionCoordinate, RegionReference>) {
        let mut state = self.state.lock();
        state.references = references;
        state.detached.clear();
        vox_tracy::plot_f64("save_regions_detached", 0.0);
    }

    pub(super) fn load(&self, region: RegionCoordinate) -> Result<WorldContent, SaveError> {
        let _zone = vox_tracy::zone_span("save_region_read");
        let (content, preserved) = self.read(region)?;
        self.state.lock().preserved.insert(region, preserved);
        Ok(content)
    }

    pub(super) fn read(
        &self,
        region: RegionCoordinate,
    ) -> Result<(WorldContent, PreservedRegion), SaveError> {
        let (detached, reference, bindings) = {
            let state = self.state.lock();
            (
                state.detached.get(&region).cloned(),
                state.references.get(&region).cloned(),
                PaletteBinding::resolve(&state.palettes, &self.names),
            )
        };
        let data = match (detached, reference) {
            (Some(Some(bytes)), _) => RegionData::decode(&bytes)?,
            (None, Some(reference)) => SaveDirectory::read_region(&self.directory, &reference)?,
            _ => RegionData::default(),
        };
        decode_region(region, data, &bindings)
    }
}

impl RegionReader {
    pub(super) fn start(catalog: Arc<RegionCatalog>) -> io::Result<Self> {
        let (request_sender, request_receiver) = mpsc::sync_channel::<RegionCoordinate>(64);
        let (result_sender, result_receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("world_save_read".to_owned())
            .spawn(move || {
                vox_tracy::set_thread_name("world_save_read");
                for region in request_receiver {
                    if result_sender.send((region, catalog.load(region))).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            requests: Some(request_sender),
            results: result_receiver,
            thread: Some(thread),
        })
    }

    pub(super) fn request(&self, region: RegionCoordinate) {
        if let Some(requests) = &self.requests {
            let _ = requests.try_send(region);
        }
    }

    pub(super) fn try_result(&self) -> Option<(RegionCoordinate, Result<WorldContent, SaveError>)> {
        self.results.try_recv().ok()
    }
}

impl Drop for RegionReader {
    fn drop(&mut self) {
        self.requests = None;
        drop(std::mem::replace(&mut self.results, mpsc::channel().1));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
