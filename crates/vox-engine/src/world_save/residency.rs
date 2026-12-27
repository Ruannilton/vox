use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tracing::error;

use crate::voxel_types::ChunkCoordinate;
use crate::world_regions::{RegionCoordinate, regions_within, squared_distance_to_region};
use crate::world_save::SaveParts;
use crate::world_save::catalog::{RegionCatalog, RegionReader};
use crate::world_save::region_content::WorldContent;

const RELEASE_MARGIN_CHUNKS: i32 = 8;
const UNREADABLE_RETRY_INTERVAL: Duration = Duration::from_secs(5);

pub(crate) trait RegionOwners {
    fn camera_chunk(&self) -> ChunkCoordinate;
    fn load_radius(&self) -> i32;
    fn restore_region(&mut self, region: RegionCoordinate, content: WorldContent);
    fn close_region(&mut self, region: RegionCoordinate);
    fn reopen_region(&mut self, region: RegionCoordinate);
    fn take_quiet_regions(&mut self) -> Vec<RegionCoordinate>;
    fn extract_region(&mut self, region: RegionCoordinate) -> SaveParts;
    fn active_mob_regions(&mut self) -> HashSet<RegionCoordinate>;
    fn capture(&mut self) -> Option<SaveParts>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum RegionState {
    Loading,
    Resident,
    Closing,
    Detaching,
    Unreadable { retry_at: Instant },
}

pub(super) struct RegionResidency {
    catalog: Arc<RegionCatalog>,
    reader: RegionReader,
    states: HashMap<RegionCoordinate, RegionState>,
    planned_around: Option<ChunkCoordinate>,
}

impl RegionResidency {
    pub(super) fn start(catalog: Arc<RegionCatalog>) -> io::Result<Self> {
        Ok(Self {
            reader: RegionReader::start(Arc::clone(&catalog))?,
            catalog,
            states: HashMap::new(),
            planned_around: None,
        })
    }

    pub(super) fn resident_regions(&self) -> BTreeSet<RegionCoordinate> {
        self.states
            .iter()
            .filter(|(_, state)| matches!(state, RegionState::Resident | RegionState::Closing))
            .map(|(&region, _)| region)
            .collect()
    }

    pub(super) fn keep_loaded_regions(&mut self) -> Vec<RegionCoordinate> {
        self.planned_around = None;
        self.states
            .iter_mut()
            .filter(|(_, state)| matches!(state, RegionState::Resident | RegionState::Closing))
            .map(|(&region, state)| {
                *state = RegionState::Resident;
                region
            })
            .collect()
    }

    pub(super) fn has_unreadable(&self) -> bool {
        self.states
            .values()
            .any(|state| matches!(state, RegionState::Unreadable { .. }))
    }

    pub(super) fn finish_detach(&mut self, region: RegionCoordinate) {
        self.states.remove(&region);
        self.planned_around = None;
    }

    pub(super) fn update(
        &mut self,
        now: Instant,
        owners: &mut impl RegionOwners,
        mut detach: impl FnMut(RegionCoordinate, SaveParts),
    ) {
        while let Some((region, result)) = self.reader.try_result() {
            match result {
                Ok(content) => self.make_resident(region, content, owners),
                Err(error) => {
                    error!("Regiao {region:?} do mundo nao pode ser lida: {error}");
                    let retry_at = now + UNREADABLE_RETRY_INTERVAL;
                    self.states
                        .insert(region, RegionState::Unreadable { retry_at });
                }
            }
        }
        for region in owners.take_quiet_regions() {
            if self.states.get(&region) == Some(&RegionState::Closing) {
                self.states.insert(region, RegionState::Detaching);
                detach(region, owners.extract_region(region));
            }
        }
        let has_due_retry = self
            .states
            .values()
            .any(|state| matches!(state, RegionState::Unreadable { retry_at } if *retry_at <= now));
        let camera_chunk = owners.camera_chunk();
        if self.planned_around == Some(camera_chunk) && !has_due_retry {
            return;
        }
        self.planned_around = Some(camera_chunk);
        let load_radius = owners.load_radius();
        for region in regions_within(camera_chunk, load_radius) {
            self.ensure_loaded(now, region, owners);
        }
        self.close_distant(camera_chunk, load_radius + RELEASE_MARGIN_CHUNKS, owners);
        vox_tracy::plot_f64(
            "save_regions_resident",
            self.resident_regions().len() as f64,
        );
    }

    pub(super) fn prepare_for_save(
        &mut self,
        now: Instant,
        needed_regions: HashSet<RegionCoordinate>,
        owners: &mut impl RegionOwners,
    ) -> bool {
        let mut is_ready = true;
        for region in needed_regions {
            self.ensure_loaded(now, region, owners);
            is_ready &= !matches!(
                self.states.get(&region),
                Some(RegionState::Loading | RegionState::Detaching)
            );
        }
        is_ready
    }

    #[cfg(test)]
    pub(super) fn load_all(&mut self) -> Vec<WorldContent> {
        self.catalog
            .stored_regions()
            .into_iter()
            .map(|region| {
                self.states.insert(region, RegionState::Resident);
                self.catalog.load(region).unwrap()
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn catalog(&self) -> &RegionCatalog {
        &self.catalog
    }

    fn ensure_loaded(
        &mut self,
        now: Instant,
        region: RegionCoordinate,
        owners: &mut impl RegionOwners,
    ) {
        match self.states.get(&region) {
            Some(RegionState::Closing) => {
                owners.reopen_region(region);
                self.states.insert(region, RegionState::Resident);
            }
            Some(RegionState::Unreadable { retry_at }) if *retry_at > now => {}
            Some(RegionState::Loading | RegionState::Resident | RegionState::Detaching) => {}
            None if !self.catalog.has_stored(region) => {
                self.make_resident(region, WorldContent::default(), owners);
            }
            None | Some(RegionState::Unreadable { .. }) => {
                self.states.insert(region, RegionState::Loading);
                self.reader.request(region);
            }
        }
    }

    fn close_distant(
        &mut self,
        camera_chunk: ChunkCoordinate,
        release_radius: i32,
        owners: &mut impl RegionOwners,
    ) {
        let squared_radius = i64::from(release_radius) * i64::from(release_radius);
        let distant_regions: Vec<(RegionCoordinate, RegionState)> = self
            .states
            .iter()
            .filter(|&(&region, _)| {
                squared_distance_to_region(camera_chunk, region) > squared_radius
            })
            .map(|(&region, &state)| (region, state))
            .collect();
        for (region, state) in distant_regions {
            match state {
                RegionState::Resident => {
                    owners.close_region(region);
                    self.states.insert(region, RegionState::Closing);
                }
                RegionState::Unreadable { .. } => {
                    self.states.remove(&region);
                }
                RegionState::Loading | RegionState::Closing | RegionState::Detaching => {}
            }
        }
    }

    fn make_resident(
        &mut self,
        region: RegionCoordinate,
        content: WorldContent,
        owners: &mut impl RegionOwners,
    ) {
        owners.restore_region(region, content);
        self.states.insert(region, RegionState::Resident);
        self.planned_around = None;
    }
}
