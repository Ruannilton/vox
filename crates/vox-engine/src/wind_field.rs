use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::Arc;

use glam::{IVec3, Vec2, Vec3};
use parking_lot::{Condvar, Mutex};

use crate::job_system::{JobPriority, JobSystem};
use crate::voxel_engine::floor_div_i32;
use crate::voxel_mirror::{MIRROR_HEIGHT_EMPTY, MirrorChunkPage, MirrorManager, MirrorPageState};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};
use crate::wind::{nearest_sector, residual_rotation};

pub(crate) const WIND_SECTORS: u32 = 32;
pub(crate) const WIND_CELL_BLOCKS: i32 = 2;
pub(crate) const WIND_GRID: [usize; 3] = [64, 32, 64];
pub(crate) const WIND_CELL_COUNT: usize = WIND_GRID[0] * WIND_GRID[1] * WIND_GRID[2];
pub(crate) const WIND_FIELD_LIMIT: f32 = 2.0;
pub(crate) const WIND_EDGE_FADE_BLOCKS: f32 = 16.0;
const WINDOW_BLOCKS: [i32; 3] = [
    WIND_GRID[0] as i32 * WIND_CELL_BLOCKS,
    WIND_GRID[1] as i32 * WIND_CELL_BLOCKS,
    WIND_GRID[2] as i32 * WIND_CELL_BLOCKS,
];
const COLUMN_COUNT: usize = (WINDOW_BLOCKS[0] * WINDOW_BLOCKS[2]) as usize;
const WINDOW_STEP: i32 = 16;
const RECENTER_DISTANCE: [i32; 3] = [24, 16, 24];
const COVER_CHUNKS_ABOVE: i32 = 4;
const SCAN_INTERVAL_TICKS: u64 = 30;
const APPLY_DELAY_TICKS: u64 = 30;
const BLEND_TICKS: u64 = 30;
const PAGES_REFRESHED_PER_TICK: usize = 8;
const SECTOR_HYSTERESIS: f32 = 0.72;
const PADDED: [usize; 3] = [WIND_GRID[0] + 2, WIND_GRID[1] + 2, WIND_GRID[2] + 2];
const PADDED_COUNT: usize = PADDED[0] * PADDED[1] * PADDED[2];
const STRIDE: [usize; 3] = [1, PADDED[0] * PADDED[2], PADDED[0]];
const CORE_SHARE: f32 = 0.8;
const SIDE_SHARE: f32 = 0.05;
const OPEN_SKY_RECOVERY: f32 = 0.03;
const COVERED_INFLOW: f32 = 0.15;
const RELAXATION: f32 = 1.85;
const MAXIMUM_ITERATIONS: usize = 80;
const ITERATIONS_PER_CHECK: usize = 8;
const CONVERGED_CHANGE: f32 = 5e-4;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WindField {
    pub(crate) origin: IVec3,
    pub(crate) sector: u32,
    pub(crate) cells: Box<[[i8; 4]]>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct WindFieldPair {
    pub(crate) current: Option<Arc<WindField>>,
    pub(crate) previous: Option<Arc<WindField>>,
    pub(crate) blend: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RelativeWind {
    pub(crate) velocity: Vec3,
    pub(crate) coverage: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct WindFieldInput {
    origin: IVec3,
    sector: u32,
    columns: Box<[u64]>,
    covered: Box<[bool]>,
}

#[derive(Default)]
pub(crate) struct WindFieldTracker {
    permeable_blocks: Arc<[bool]>,
    pages: HashMap<ChunkCoordinate, CachedPage>,
    stale_pages: Vec<ChunkCoordinate>,
    origin: Option<IVec3>,
    sector: Option<u32>,
    needs_field: bool,
    next_scan_tick: u64,
    pending: Option<PendingField>,
    applied_tick: u64,
    fields: WindFieldPair,
    solver: WindFieldSolver,
    scan_interval_ticks: u64,
    pages_per_tick: usize,
}

struct CachedPage {
    revision: PageRevision,
    solid: Box<[u32]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PageRevision {
    generation: u32,
    edit_seq: u32,
}

struct PendingField {
    apply_tick: u64,
    identifier: u64,
}

#[derive(Default)]
struct WindFieldSolver {
    job_system: Option<Arc<JobSystem>>,
    slot: Arc<WindFieldSlot>,
    next_identifier: u64,
}

#[derive(Default)]
struct WindFieldSlot {
    state: Mutex<WindFieldSlotState>,
    signal: Condvar,
}

#[derive(Default)]
struct WindFieldSlotState {
    latest: Option<(u64, WindField)>,
    queued: Option<(u64, WindFieldInput)>,
    in_flight: bool,
    cancelled: bool,
}

struct WindJobCompletionGuard {
    slot: Arc<WindFieldSlot>,
    armed: bool,
}

struct Apertures {
    faces: [Vec<f32>; 3],
}

impl WindFieldPair {
    pub(crate) fn relative_wind(&self, position: Vec3, velocity: Vec2) -> RelativeWind {
        let sample = |field: &Option<Arc<WindField>>| {
            field.as_ref().map_or(
                RelativeWind {
                    velocity: Vec3::new(velocity.x, 0.0, velocity.y),
                    coverage: 0.0,
                },
                |field| field.wind(position, velocity),
            )
        };
        let current = sample(&self.current);
        if self.blend >= 1.0 {
            return current;
        }
        let previous = sample(&self.previous);
        RelativeWind {
            velocity: previous.velocity.lerp(current.velocity, self.blend),
            coverage: previous.coverage + (current.coverage - previous.coverage) * self.blend,
        }
    }
}

impl WindField {
    pub(crate) fn coverage(&self, position: Vec3) -> f32 {
        let local = position - self.origin.as_vec3();
        let size = IVec3::from_array(WINDOW_BLOCKS).as_vec3();
        let inside = local.min(size - local).min_element();
        (inside / WIND_EDGE_FADE_BLOCKS).clamp(0.0, 1.0)
    }

    fn wind(&self, position: Vec3, velocity: Vec2) -> RelativeWind {
        let coverage = self.coverage(position);
        let free = Vec3::new(velocity.x, 0.0, velocity.y);
        if coverage <= 0.0 {
            return RelativeWind { velocity: free, coverage };
        }
        let cell = ((position - self.origin.as_vec3()) / WIND_CELL_BLOCKS as f32)
            .floor()
            .as_ivec3()
            .clamp(
                IVec3::ZERO,
                IVec3::new(
                    WIND_GRID[0] as i32 - 1,
                    WIND_GRID[1] as i32 - 1,
                    WIND_GRID[2] as i32 - 1,
                ),
            );
        let [x, y, z] = cell.to_array().map(|axis| axis as usize);
        let relative = decode_cell(self.cells[cell_index(x, y, z)]);
        let [cosine, sine] = residual_rotation(self, velocity);
        let speed = velocity.length();
        let sheltered = Vec3::new(
            relative.x * cosine - relative.z * sine,
            relative.y,
            relative.x * sine + relative.z * cosine,
        ) * speed;
        RelativeWind {
            velocity: free.lerp(sheltered, coverage),
            coverage,
        }
    }
}

impl WindFieldTracker {
    pub(crate) fn configure_job_system(&mut self, job_system: Arc<JobSystem>) {
        self.solver.configure_job_system(job_system);
    }

    pub(crate) fn configure_schedule(&mut self, scan_interval_ticks: u64, pages_per_tick: usize) {
        self.scan_interval_ticks = scan_interval_ticks.max(1);
        self.pages_per_tick = pages_per_tick.max(1);
    }

    pub(crate) fn stop_jobs(&mut self) {
        self.solver.cancel_and_wait();
    }

    pub(crate) fn configure_permeable_blocks(&mut self, permeable_blocks: Arc<[bool]>) {
        self.permeable_blocks = permeable_blocks;
    }

    pub(crate) fn reset(&mut self) {
        self.pages.clear();
        self.stale_pages.clear();
        self.origin = None;
        self.sector = None;
        self.needs_field = false;
        self.next_scan_tick = 0;
        self.pending = None;
        self.fields = WindFieldPair::default();
        self.solver.reset();
    }

    pub(crate) fn advance(
        &mut self,
        tick: u64,
        focus: Vec3,
        velocity: Vec2,
        mirror: &MirrorManager,
        waits_for_field: bool,
    ) -> WindFieldPair {
        let scan_interval = if self.scan_interval_ticks == 0 {
            SCAN_INTERVAL_TICKS
        } else {
            self.scan_interval_ticks
        };
        let blend_ticks = scan_interval.clamp(10, BLEND_TICKS);
        self.receive(tick, waits_for_field);
        self.follow(focus, velocity);
        if tick >= self.next_scan_tick {
            self.next_scan_tick = tick + scan_interval;
            self.scan(mirror);
        }
        self.refresh_pages(mirror);
        if self.needs_field && self.pending.is_none() && self.stale_pages.is_empty() {
            self.request(tick, mirror);
        }
        if self.fields.current.is_some() {
            let elapsed = tick.saturating_sub(self.applied_tick) as f32;
            self.fields.blend = (elapsed / blend_ticks as f32).min(1.0);
        }
        self.fields.clone()
    }

    fn follow(&mut self, focus: Vec3, velocity: Vec2) {
        let wanted = window_origin(focus);
        let moved = self.origin.is_none_or(|origin| {
            let distance = (window_center(origin) - focus.floor().as_ivec3()).abs();
            (0..3).any(|axis| distance[axis] > RECENTER_DISTANCE[axis])
        });
        if moved && self.origin != Some(wanted) {
            self.origin = Some(wanted);
            self.needs_field = true;
            self.next_scan_tick = 0;
        }
        let sector = nearest_sector(velocity);
        let turned = self.sector.is_none_or(|known| {
            let [x, z] = sector_direction(known);
            let direction = velocity.normalize_or_zero();
            let limit = (SECTOR_HYSTERESIS * std::f32::consts::TAU / WIND_SECTORS as f32).cos();
            direction != Vec2::ZERO && x * direction.x + z * direction.y < limit
        });
        if turned && self.sector != Some(sector) {
            self.sector = Some(sector);
            self.needs_field = true;
        }
    }

    fn scan(&mut self, mirror: &MirrorManager) {
        let Some(origin) = self.origin else {
            return;
        };
        let wanted = window_chunks(origin);
        let known_count = self.pages.len();
        self.pages.retain(|coordinate, _| {
            wanted.contains(coordinate) && materialized_page(mirror, *coordinate).is_some()
        });
        self.needs_field |= self.pages.len() != known_count;
        self.stale_pages = wanted
            .into_iter()
            .filter(|coordinate| {
                materialized_page(mirror, *coordinate).is_some_and(|page| {
                    self.pages
                        .get(coordinate)
                        .is_none_or(|cached| cached.revision != PageRevision::of(page))
                })
            })
            .collect();
    }

    fn refresh_pages(&mut self, mirror: &MirrorManager) {
        let pages_per_tick = if self.pages_per_tick == 0 {
            PAGES_REFRESHED_PER_TICK
        } else {
            self.pages_per_tick
        };
        let kept = self.stale_pages.len().saturating_sub(pages_per_tick);
        for coordinate in self.stale_pages.split_off(kept) {
            let Some(page) = materialized_page(mirror, coordinate) else {
                continue;
            };
            let refreshed = CachedPage::build(page, &self.permeable_blocks);
            let unchanged = self
                .pages
                .get(&coordinate)
                .is_some_and(|known| known.solid == refreshed.solid);
            self.needs_field |= !unchanged;
            self.pages.insert(coordinate, refreshed);
        }
    }

    fn request(&mut self, tick: u64, mirror: &MirrorManager) {
        let (Some(origin), Some(sector)) = (self.origin, self.sector) else {
            return;
        };
        let scan_interval = if self.scan_interval_ticks == 0 {
            SCAN_INTERVAL_TICKS
        } else {
            self.scan_interval_ticks
        };
        let blend_ticks = scan_interval.clamp(10, BLEND_TICKS);
        let apply_delay_ticks = scan_interval.clamp(10, APPLY_DELAY_TICKS);
        if self.fields.current.is_some() && tick < self.applied_tick + blend_ticks {
            return;
        }
        let _zone = vox_tracy::zone_span("wind_field_request");
        let (columns, covered) = self.gather(origin, mirror);
        let input = WindFieldInput {
            origin,
            sector,
            columns,
            covered,
        };
        let identifier = self.solver.submit(input);
        self.pending = Some(PendingField {
            apply_tick: tick + apply_delay_ticks,
            identifier,
        });
        self.needs_field = false;
    }

    fn receive(&mut self, tick: u64, waits_for_field: bool) {
        let Some(pending) = self.pending.as_ref().filter(|pending| tick >= pending.apply_tick)
        else {
            return;
        };
        if let Some(field) = self.solver.take(pending.identifier, waits_for_field) {
            self.pending = None;
            self.applied_tick = tick;
            self.fields = WindFieldPair {
                previous: self.fields.current.take(),
                current: Some(Arc::new(field)),
                blend: 0.0,
            };
        }
    }

    fn gather(&self, origin: IVec3, mirror: &MirrorManager) -> (Box<[u64]>, Box<[bool]>) {
        let mut columns = vec![0u64; COLUMN_COUNT].into_boxed_slice();
        let mut covered = vec![false; COLUMN_COUNT].into_boxed_slice();
        let top_chunk = floor_div_i32(origin.y + WINDOW_BLOCKS[1] - 1, CHUNK_SIZE);
        for (coordinate, page) in &self.pages {
            let base = IVec3::from_array(*coordinate) * CHUNK_SIZE - origin;
            for_window_columns(base, |local_x, local_z, column| {
                let word = u64::from(page.solid[local_z | (local_x << 5)]);
                columns[column] |= if base.y >= 0 {
                    word.checked_shl(base.y as u32).unwrap_or(0)
                } else {
                    word.checked_shr(base.y.unsigned_abs()).unwrap_or(0)
                };
                let above = WINDOW_BLOCKS[1] - base.y;
                if (0..CHUNK_SIZE).contains(&above) && word >> above != 0 {
                    covered[column] = true;
                }
            });
        }
        for coordinate in window_chunks(origin)
            .into_iter()
            .filter(|coordinate| coordinate[1] == top_chunk)
        {
            for step in 1..=COVER_CHUNKS_ABOVE {
                let above = [coordinate[0], top_chunk + step, coordinate[2]];
                let Some(page) = materialized_page(mirror, above) else {
                    continue;
                };
                let base = IVec3::from_array(above) * CHUNK_SIZE - origin;
                for_window_columns(base, |local_x, local_z, column| {
                    covered[column] |=
                        page.heights[local_x | (local_z << 5)] != MIRROR_HEIGHT_EMPTY;
                });
            }
        }
        (columns, covered)
    }
}

impl CachedPage {
    fn build(page: &MirrorChunkPage, permeable_blocks: &[bool]) -> Self {
        let mut solid: Box<[u32]> = page.solid.to_vec().into_boxed_slice();
        for (column, word) in solid.iter_mut().enumerate() {
            if *word != 0 && *word != u32::MAX {
                let mut remaining = *word;
                while remaining != 0 {
                    let height = remaining.trailing_zeros();
                    remaining &= remaining - 1;
                    let block = page.ids[(column << 5) | height as usize];
                    if permeable_blocks
                        .get(usize::from(block))
                        .is_some_and(|permeable| *permeable)
                    {
                        *word &= !(1 << height);
                    }
                }
            }
        }
        Self {
            revision: PageRevision::of(page),
            solid,
        }
    }
}

impl PageRevision {
    fn of(page: &MirrorChunkPage) -> Self {
        Self {
            generation: page.generation,
            edit_seq: page.edit_seq,
        }
    }
}

impl Drop for WindJobCompletionGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut state = self.slot.state.lock();
        state.in_flight = false;
        self.slot.signal.notify_all();
    }
}

impl WindFieldSolver {
    fn configure_job_system(&mut self, job_system: Arc<JobSystem>) {
        self.job_system = Some(job_system);
    }

    fn submit(&mut self, input: WindFieldInput) -> u64 {
        self.next_identifier += 1;
        let identifier = self.next_identifier;
        let Some(job_system) = self.job_system.as_ref() else {
            let field = solve_wind_field(&input);
            let mut state = self.slot.state.lock();
            state.latest = Some((identifier, field));
            self.slot.signal.notify_all();
            return identifier;
        };
        let should_submit = {
            let mut state = self.slot.state.lock();
            if state.cancelled {
                false
            } else if state.in_flight {
                state.queued = Some((identifier, input.clone()));
                false
            } else {
                state.in_flight = true;
                true
            }
        };
        if should_submit {
            submit_wind_solve_job(job_system, &self.slot, identifier, input);
        }
        identifier
    }

    fn take(&self, identifier: u64, waits: bool) -> Option<WindField> {
        let mut state = self.slot.state.lock();
        loop {
            if let Some((finished, field)) = state.latest.take()
                && finished == identifier
            {
                return Some(field);
            }
            if !waits || (!state.in_flight && state.queued.is_none()) {
                return None;
            }
            self.slot.signal.wait(&mut state);
        }
    }

    fn reset(&mut self) {
        {
            let mut state = self.slot.state.lock();
            state.cancelled = true;
            state.queued = None;
            state.latest = None;
            self.slot.signal.notify_all();
        }
        self.slot = Arc::new(WindFieldSlot::default());
    }

    fn cancel_and_wait(&mut self) {
        let mut state = self.slot.state.lock();
        state.cancelled = true;
        state.queued = None;
        self.slot.signal.notify_all();
        while state.in_flight {
            self.slot.signal.wait(&mut state);
        }
    }
}

impl Drop for WindFieldSolver {
    fn drop(&mut self) {
        self.cancel_and_wait();
    }
}

fn submit_wind_solve_job(
    job_system: &Arc<JobSystem>,
    slot: &Arc<WindFieldSlot>,
    identifier: u64,
    input: WindFieldInput,
) {
    let worker_job_system = Arc::clone(job_system);
    let worker_slot = Arc::clone(slot);
    let submitted = job_system.submit(JobPriority::Simulation, move || {
        let mut completion_guard = WindJobCompletionGuard {
            slot: Arc::clone(&worker_slot),
            armed: true,
        };
        let field = solve_wind_field(&input);
        let next_request = {
            let mut state = worker_slot.state.lock();
            if state.cancelled {
                state.in_flight = false;
                state.queued = None;
                worker_slot.signal.notify_all();
                completion_guard.armed = false;
                None
            } else {
                state.latest = Some((identifier, field));
                if let Some((next_identifier, next_input)) = state.queued.take() {
                    worker_slot.signal.notify_all();
                    completion_guard.armed = false;
                    Some((next_identifier, next_input))
                } else {
                    state.in_flight = false;
                    worker_slot.signal.notify_all();
                    completion_guard.armed = false;
                    None
                }
            }
        };
        if let Some((next_identifier, next_input)) = next_request {
            submit_wind_solve_job(
                &worker_job_system,
                &worker_slot,
                next_identifier,
                next_input,
            );
        }
    });
    if !submitted {
        let mut state = slot.state.lock();
        state.in_flight = false;
        slot.signal.notify_all();
    }
}

pub(crate) fn sector_direction(sector: u32) -> [f32; 2] {
    let angle = f64::from(sector) * TAU / f64::from(WIND_SECTORS);
    [angle.cos() as f32, angle.sin() as f32]
}

pub(crate) fn solve_wind_field(input: &WindFieldInput) -> WindField {
    let _zone = vox_tracy::zone_span("wind_field_solve");
    let apertures = Apertures::from_columns(&input.columns);
    let direction = sector_direction(input.sector);
    let sky_floor = sky_floor(&input.columns, &input.covered);
    let shelter = shelter(&apertures, &sky_floor, direction);
    let velocity = conserve_mass(&apertures, &shelter, direction);
    let mut cells = vec![[0i8; 4]; WIND_CELL_COUNT].into_boxed_slice();
    for_cells(|x, y, z| {
        let index = padded_index(x, y, z);
        let averaged = std::array::from_fn(|axis| {
            0.5 * (velocity[axis][index] + velocity[axis][index - STRIDE[axis]])
        });
        cells[cell_index(x, y, z)] = encode_cell(averaged);
    });
    WindField {
        origin: input.origin,
        sector: input.sector,
        cells,
    }
}

pub(crate) const fn cell_index(x: usize, y: usize, z: usize) -> usize {
    x + WIND_GRID[0] * (z + WIND_GRID[2] * y)
}

impl Apertures {
    fn from_columns(columns: &[u64]) -> Self {
        let mut faces: [Vec<f32>; 3] = std::array::from_fn(|_| vec![0.0; PADDED_COUNT]);
        let open_column = |x: usize, z: usize| !columns[column_index(x, z)];
        for z in 0..WIND_GRID[2] {
            for x in 0..WIND_GRID[0] {
                let pairs = |axis: usize| -> [u64; 2] {
                    std::array::from_fn(|side| {
                        if axis == 0 {
                            let near = open_column(2 * x + 1, 2 * z + side);
                            if x + 1 < WIND_GRID[0] {
                                near & open_column(2 * x + 2, 2 * z + side)
                            } else {
                                near
                            }
                        } else {
                            let near = open_column(2 * x + side, 2 * z + 1);
                            if z + 1 < WIND_GRID[2] {
                                near & open_column(2 * x + side, 2 * z + 2)
                            } else {
                                near
                            }
                        }
                    })
                };
                let along_x = pairs(0);
                let along_z = pairs(1);
                let vertical: [u64; 4] = std::array::from_fn(|corner| {
                    let open = open_column(2 * x + (corner & 1), 2 * z + (corner >> 1));
                    open & ((open >> 1) | (1 << 63))
                });
                let low_x: [u64; 2] = std::array::from_fn(|side| open_column(0, 2 * z + side));
                let low_z: [u64; 2] = std::array::from_fn(|side| open_column(2 * x + side, 0));
                for y in 0..WIND_GRID[1] {
                    let index = padded_index(x, y, z);
                    faces[0][index] = open_share(&along_x, y);
                    faces[2][index] = open_share(&along_z, y);
                    faces[1][index] = vertical
                        .iter()
                        .map(|open| ((open >> (2 * y + 1)) & 1) as f32)
                        .sum::<f32>()
                        * 0.25;
                    if x == 0 {
                        faces[0][index - STRIDE[0]] = open_share(&low_x, y);
                    }
                    if z == 0 {
                        faces[2][index - STRIDE[2]] = open_share(&low_z, y);
                    }
                }
            }
        }
        Self { faces }
    }
}

fn shelter(apertures: &Apertures, sky_floor: &[usize], direction: [f32; 2]) -> Vec<f32> {
    let mut shelter = vec![1.0f32; PADDED_COUNT];
    let total = direction[0].abs() + direction[1].abs();
    let shares = direction.map(|axis| axis.abs() / total);
    let order = |step: usize, size: usize, forward: bool| {
        if forward { step } else { size - 1 - step }
    };
    let dominant = usize::from(shares[1] > shares[0]);
    let sizes = [WIND_GRID[0], WIND_GRID[2]];
    for outer in 0..sizes[dominant] {
        for inner in 0..sizes[1 - dominant] {
            let steps = if dominant == 0 {
                [outer, inner]
            } else {
                [inner, outer]
            };
            let x = order(steps[0], sizes[0], direction[0] >= 0.0);
            let z = order(steps[1], sizes[1], direction[1] >= 0.0);
            let first_open = sky_floor[x + z * WIND_GRID[0]];
            for y in 0..WIND_GRID[1] {
                let index = padded_index(x, y, z);
                let sees_sky = y >= first_open;
                let inflow = if sees_sky { 1.0 } else { COVERED_INFLOW };
                let mut value = 0.0;
                for (slot, (axis, side_axis)) in [(0usize, 2usize), (2, 0)].into_iter().enumerate()
                {
                    if shares[slot] <= 0.0 {
                        continue;
                    }
                                        let face = upwind_face(index, axis, direction[slot]);
                    let upwind = upwind_cell(index, axis, direction[slot]);
                    let arriving = if steps[slot] == 0 {
                        inflow
                    } else {
                        mixed_shelter(&shelter, apertures, upwind, side_axis, slot == dominant)
                    };
                    value += shares[slot] * apertures.faces[axis][face] * arriving;
                }
                if sees_sky {
                    value += (1.0 - value) * OPEN_SKY_RECOVERY;
                }
                shelter[index] = value;
            }
        }
    }
    shelter
}

fn mixed_shelter(
    shelter: &[f32],
    apertures: &Apertures,
    cell: usize,
    side_axis: usize,
    whole_plane_is_known: bool,
) -> f32 {
    let center = shelter[cell];
    let mut value = center * CORE_SHARE;
    for axis in [1, side_axis] {
        let stride = STRIDE[axis];
        for (face, neighbor) in [(cell - stride, cell - stride), (cell, cell + stride)] {
            let usable = axis == 1 || whole_plane_is_known;
            let open = if usable && !is_halo(neighbor) {
                apertures.faces[axis][face]
            } else {
                0.0
            };
            value += SIDE_SHARE * (center + (shelter[neighbor] - center) * open);
        }
    }
    value
}

fn conserve_mass(
    apertures: &Apertures,
    shelter: &[f32],
    direction: [f32; 2],
) -> [Vec<f32>; 3] {
    let mut velocity: [Vec<f32>; 3] = std::array::from_fn(|_| vec![0.0; PADDED_COUNT]);
    for (axis, share) in [(0usize, direction[0]), (2, direction[1])] {
        for_faces(axis, |index| {
            let sides = [index, index + STRIDE[axis]];
            let strength = match sides.map(is_halo) {
                [true, _] => shelter[sides[1]],
                [_, true] => shelter[sides[0]],
                _ => shelter[sides[0]].min(shelter[sides[1]]),
            };
            velocity[axis][index] = apertures.faces[axis][index] * share * strength;
        });
    }
    let mut inverse_diagonal = vec![0.0f32; PADDED_COUNT];
    let mut divergence = vec![0.0f32; PADDED_COUNT];
    for_cells(|x, y, z| {
        let index = padded_index(x, y, z);
        let mut diagonal = 0.0;
        for axis in 0..3 {
            let lower = index - STRIDE[axis];
            diagonal += apertures.faces[axis][index] + apertures.faces[axis][lower];
            divergence[index] += velocity[axis][index] - velocity[axis][lower];
        }
        if diagonal > 0.0 {
            inverse_diagonal[index] = 1.0 / diagonal;
        }
    });
    let pressure = solve_pressure(apertures, &inverse_diagonal, &divergence);
    for axis in 0..3 {
        for_faces(axis, |index| {
            velocity[axis][index] += apertures.faces[axis][index]
                * (pressure[index] - pressure[index + STRIDE[axis]]);
        });
    }
    velocity
}

fn solve_pressure(
    apertures: &Apertures,
    inverse_diagonal: &[f32],
    divergence: &[f32],
) -> Vec<f32> {
    let [faces_x, faces_y, faces_z] = &apertures.faces;
    let mut pressure = vec![0.0f32; PADDED_COUNT];
    for iteration in 1..=MAXIMUM_ITERATIONS {
        let mut largest_change = 0.0f32;
        for color in 0..2 {
            for y in 0..WIND_GRID[1] {
                for z in 0..WIND_GRID[2] {
                    let row = padded_index(0, y, z);
                    for index in (row + ((y + z + color) & 1)..row + WIND_GRID[0]).step_by(2) {
                        if inverse_diagonal[index] == 0.0 {
                            continue;
                        }
                        let gathered = faces_x[index] * pressure[index + STRIDE[0]]
                            + faces_x[index - STRIDE[0]] * pressure[index - STRIDE[0]]
                            + faces_y[index] * pressure[index + STRIDE[1]]
                            + faces_y[index - STRIDE[1]] * pressure[index - STRIDE[1]]
                            + faces_z[index] * pressure[index + STRIDE[2]]
                            + faces_z[index - STRIDE[2]] * pressure[index - STRIDE[2]];
                        let change = RELAXATION
                            * ((gathered - divergence[index]) * inverse_diagonal[index]
                                - pressure[index]);
                        pressure[index] += change;
                        largest_change = largest_change.max(change.abs());
                    }
                }
            }
        }
        if iteration % ITERATIONS_PER_CHECK == 0 && largest_change < CONVERGED_CHANGE {
            break;
        }
    }
    pressure
}

fn sky_floor(columns: &[u64], covered: &[bool]) -> Vec<usize> {
    let mut floors = vec![0usize; WIND_GRID[0] * WIND_GRID[2]];
    for z in 0..WIND_GRID[2] {
        for x in 0..WIND_GRID[0] {
            floors[x + z * WIND_GRID[0]] = (0..4)
                .map(|corner| column_index(2 * x + (corner & 1), 2 * z + (corner >> 1)))
                .map(|column| {
                    if covered[column] {
                        WIND_GRID[1]
                    } else {
                        ((64 - columns[column].leading_zeros()) as usize).div_ceil(2)
                    }
                })
                .max()
                .unwrap_or(0);
        }
    }
    floors
}

fn for_cells(mut visit: impl FnMut(usize, usize, usize)) {
    for y in 0..WIND_GRID[1] {
        for z in 0..WIND_GRID[2] {
            for x in 0..WIND_GRID[0] {
                visit(x, y, z);
            }
        }
    }
}

fn for_faces(axis: usize, mut visit: impl FnMut(usize)) {
    for_cells(|x, y, z| {
        let index = padded_index(x, y, z);
        if [x, y, z][axis] == 0 {
            visit(index - STRIDE[axis]);
        }
        visit(index);
    });
}

fn for_window_columns(base: IVec3, mut visit: impl FnMut(usize, usize, usize)) {
    let range = |start: i32, size: i32| (-start).max(0)..CHUNK_SIZE.min(size - start).max(0);
    for local_x in range(base.x, WINDOW_BLOCKS[0]) {
        for local_z in range(base.z, WINDOW_BLOCKS[2]) {
            let column = column_index((base.x + local_x) as usize, (base.z + local_z) as usize);
            visit(local_x as usize, local_z as usize, column);
        }
    }
}

fn open_share(open_columns: &[u64; 2], y: usize) -> f32 {
    open_columns
        .iter()
        .map(|open| ((open >> (2 * y)) & 3).count_ones() as f32)
        .sum::<f32>()
        * 0.25
}

fn upwind_cell(index: usize, axis: usize, direction: f32) -> usize {
    if direction >= 0.0 {
        index - STRIDE[axis]
    } else {
        index + STRIDE[axis]
    }
}

fn upwind_face(index: usize, axis: usize, direction: f32) -> usize {
    if direction >= 0.0 {
        index - STRIDE[axis]
    } else {
        index
    }
}

fn is_halo(index: usize) -> bool {
    let x = index % PADDED[0];
    let z = (index / PADDED[0]) % PADDED[2];
    let y = index / STRIDE[1];
    x == 0 || x > WIND_GRID[0] || z == 0 || z > WIND_GRID[2] || y == 0 || y > WIND_GRID[1]
}

const fn padded_index(x: usize, y: usize, z: usize) -> usize {
    (x + 1) + PADDED[0] * ((z + 1) + PADDED[2] * (y + 1))
}

const fn column_index(x: usize, z: usize) -> usize {
    x + z * WINDOW_BLOCKS[0] as usize
}

fn encode_cell(velocity: [f32; 3]) -> [i8; 4] {
    let encode = |value: f32| {
        ((value / WIND_FIELD_LIMIT).clamp(-1.0, 1.0) * f32::from(i8::MAX)).round() as i8
    };
    [encode(velocity[0]), encode(velocity[1]), encode(velocity[2]), 0]
}

fn decode_cell(cell: [i8; 4]) -> Vec3 {
    Vec3::new(f32::from(cell[0]), f32::from(cell[1]), f32::from(cell[2]))
        * (WIND_FIELD_LIMIT / f32::from(i8::MAX))
}

fn window_origin(focus: Vec3) -> IVec3 {
    let corner = focus.floor().as_ivec3() - IVec3::from_array(WINDOW_BLOCKS) / 2;
    IVec3::from_array(corner.to_array().map(|axis| {
        floor_div_i32(axis + WINDOW_STEP / 2, WINDOW_STEP) * WINDOW_STEP
    }))
}

fn window_center(origin: IVec3) -> IVec3 {
    origin + IVec3::from_array(WINDOW_BLOCKS) / 2
}

fn window_chunks(origin: IVec3) -> Vec<ChunkCoordinate> {
    let first = origin.to_array().map(|axis| floor_div_i32(axis, CHUNK_SIZE));
    let last: [i32; 3] = std::array::from_fn(|axis| {
        floor_div_i32(origin[axis] + WINDOW_BLOCKS[axis] - 1, CHUNK_SIZE)
    });
    let mut chunks = Vec::new();
    for x in first[0]..=last[0] {
        for y in first[1]..=last[1] {
            for z in first[2]..=last[2] {
                chunks.push([x, y, z]);
            }
        }
    }
    chunks
}

fn materialized_page(
    mirror: &MirrorManager,
    coordinate: ChunkCoordinate,
) -> Option<&MirrorChunkPage> {
    let page = &mirror.pool[*mirror.pages.get(&coordinate)?];
    (page.state == MirrorPageState::Materialized).then_some(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOOR: i32 = 8;
    const SOLIDS: [bool; 3] = [false, true, true];

    struct Scene {
        columns: Box<[u64]>,
    }

    impl Scene {
        fn ground() -> Self {
            Self {
                columns: vec![(1u64 << FLOOR) - 1; COLUMN_COUNT].into_boxed_slice(),
            }
        }

        fn fill(&mut self, first: [i32; 3], last: [i32; 3], solid: bool) {
            for z in first[2]..last[2] {
                for x in first[0]..last[0] {
                    for y in first[1]..last[1] {
                        let column = &mut self.columns[column_index(x as usize, z as usize)];
                        if solid {
                            *column |= 1 << y;
                        } else {
                            *column &= !(1 << y);
                        }
                    }
                }
            }
        }

        fn house(shift: i32, doors: &[[i32; 2]]) -> Self {
            let mut scene = Self::ground();
            let (low, high) = (52 + shift, 74 + shift);
            scene.fill([low, FLOOR, low], [high, 18, high], true);
            scene.fill([low + 1, FLOOR, low + 1], [high - 1, 17, high - 1], false);
            for [x, z] in doors {
                scene.fill([*x, FLOOR, *z], [x + 4, 12, z + 4], false);
            }
            scene
        }

        fn solve(&self, sector: u32) -> WindField {
            solve_wind_field(&WindFieldInput {
                origin: IVec3::ZERO,
                sector,
                columns: self.columns.clone(),
                covered: vec![false; COLUMN_COUNT].into_boxed_slice(),
            })
        }
    }

    fn speed(field: &WindField, x: i32, y: i32, z: i32) -> f32 {
        let index = cell_index((x / 2) as usize, (y / 2) as usize, (z / 2) as usize);
        decode_cell(field.cells[index]).length()
    }

    fn room_speed(field: &WindField, shift: i32) -> f32 {
        let samples: Vec<f32> = (58 + shift..68 + shift)
            .step_by(2)
            .flat_map(|x| (58 + shift..68 + shift).step_by(2).map(move |z| (x, z)))
            .map(|(x, z)| speed(field, x, 10, z))
            .collect();
        samples.iter().sum::<f32>() / samples.len() as f32
    }

    #[test]
    fn wind_field_is_free_over_open_ground() {
        for sector in 0..WIND_SECTORS {
            let field = Scene::ground().solve(sector);
            let [x, z] = sector_direction(sector);
            for position in [[10, 20, 10], [64, 10, 64], [120, 40, 100]] {
                let index = cell_index(position[0] / 2, position[1] / 2, position[2] / 2);
                let wind = decode_cell(field.cells[index]);
                assert!((wind - Vec3::new(x, 0.0, z)).length() < 0.08, "{sector} {wind}");
            }
        }
    }

    #[test]
    fn wind_field_leaves_a_closed_house_calm() {
        for shift in [0, 1] {
            let scene = Scene::house(shift, &[]);
            for sector in 0..WIND_SECTORS {
                let inside = room_speed(&scene.solve(sector), shift);
                assert!(inside < 0.02, "{shift} {sector} {inside}");
            }
        }
    }

    #[test]
    fn wind_field_crosses_two_open_doors() {
        for (sector, doors) in [
            (0, [[52, 60], [73, 60]]),
            (16, [[52, 60], [73, 60]]),
            (8, [[60, 52], [60, 73]]),
            (24, [[60, 52], [60, 73]]),
        ] {
            let one_door = Scene::house(0, &doors[..1]).solve(sector);
            let both = Scene::house(0, &doors).solve(sector);
            assert!(room_speed(&both, 0) > 0.2, "{sector} {}", room_speed(&both, 0));
            assert!(room_speed(&one_door, 0) < room_speed(&both, 0));
        }
    }

    #[test]
    fn wind_field_shelters_behind_a_wall() {
        let mut scene = Scene::ground();
        scene.fill([40, FLOOR, 20], [42, 24, 108], true);
        let field = scene.solve(0);
        assert!(speed(&field, 48, 12, 64) < 0.35);
        assert!(speed(&field, 48, 12, 64) < speed(&field, 110, 12, 64));
        assert!(speed(&field, 40, 30, 64) > 1.0);
    }

    #[test]
    fn wind_field_loses_strength_at_the_window_edge() {
        let field = Arc::new(Scene::house(0, &[]).solve(0));
        let pair = WindFieldPair {
            current: Some(field),
            previous: None,
            blend: 1.0,
        };
        let velocity = Vec2::new(20.0, 0.0);
        let inside = pair.relative_wind(Vec3::new(63.0, 11.0, 63.0), velocity);
        assert_eq!(inside.coverage, 0.6875);
        let outside = pair.relative_wind(Vec3::new(-5.0, 11.0, 63.0), velocity);
        assert_eq!(outside.coverage, 0.0);
        assert_eq!(outside.velocity, Vec3::new(20.0, 0.0, 0.0));
    }

    #[test]
    fn wind_field_tracker_is_repeatable_and_reacts_to_edits() {
        let run = |edited: bool| {
            let mut mirror = MirrorManager::new(8, 1);
            for coordinate in [[0, 0, 0], [0, 0, -1], [-1, 0, 0], [-1, 0, -1]] {
                let page = mirror.acquire_page(coordinate).expect("pagina");
                mirror.fill_empty(page, &SOLIDS);
                mirror.pool[page].edit_seq = 1;
            }
            let mut tracker = WindFieldTracker::default();
            tracker.configure_permeable_blocks(Arc::from([false, false, true]));
            let mut changes = Vec::new();
            for tick in 0..240 {
                if edited && tick == 90 {
                    let page = mirror.pages[&[0, 0, 0]];
                    for y in 0..20 {
                        for z in 0..20 {
                            crate::voxel_mirror::mirror_page_apply(
                                &mut mirror.pool[page],
                                [6, y, z],
                                1,
                                &SOLIDS,
                            );
                        }
                    }
                    mirror.pool[page].edit_seq = 2;
                }
                let pair =
                    tracker.advance(tick, Vec3::new(0.0, 16.0, 0.0), Vec2::X * 9.0, &mirror, true);
                let identity = pair.current.as_ref().map(|field| Arc::as_ptr(field) as usize);
                if changes.last().map(|(_, known, _)| *known) != Some(identity) {
                    changes.push((tick, identity, pair.current.clone()));
                }
            }
            changes
                .into_iter()
                .map(|(tick, _, field)| (tick, field.map(|field| field.cells.clone())))
                .collect::<Vec<_>>()
        };
        let quiet = run(false);
        let edited = run(true);
        assert_eq!(quiet.len(), 2);
        assert_eq!(edited.len(), 3);
        assert_eq!(edited, run(true));
        assert_ne!(edited[1].1, edited[2].1);
    }

    #[test]
    fn wind_field_ignores_permeable_blocks() {
        let mut mirror = MirrorManager::new(1, 1);
        let page = mirror.acquire_page([0, 0, 0]).expect("pagina");
        mirror.fill_empty(page, &SOLIDS);
        for (y, block) in [(3, 1), (4, 2)] {
            crate::voxel_mirror::mirror_page_apply(&mut mirror.pool[page], [2, y, 5], block, &SOLIDS);
        }
        let cached = CachedPage::build(&mirror.pool[page], &[false, false, true]);
        assert_eq!(cached.solid[5 | (2 << 5)], 1 << 3);
    }

    #[test]
    fn wind_field_tracker_runs_on_job_system() {
        let job_system = Arc::new(JobSystem::new(2));
        let mut mirror = MirrorManager::new(8, 1);
        for coordinate in [[0, 0, 0], [0, 0, -1], [-1, 0, 0], [-1, 0, -1]] {
            let page = mirror.acquire_page(coordinate).expect("pagina");
            mirror.fill_empty(page, &SOLIDS);
            mirror.pool[page].edit_seq = 1;
        }
        let mut tracker = WindFieldTracker::default();
        tracker.configure_job_system(Arc::clone(&job_system));
        tracker.configure_permeable_blocks(Arc::from([false, false, true]));
        let mut applied_count = 0usize;
        let mut last_field = None;
        for tick in 0..120 {
            let pair =
                tracker.advance(tick, Vec3::new(0.0, 16.0, 0.0), Vec2::X * 9.0, &mirror, true);
            let identity = pair.current.as_ref().map(|field| Arc::as_ptr(field) as usize);
            if identity.is_some() && identity != last_field {
                last_field = identity;
                applied_count += 1;
            }
        }
        tracker.stop_jobs();
        job_system.shutdown();
        assert!(applied_count >= 1);
    }
}
