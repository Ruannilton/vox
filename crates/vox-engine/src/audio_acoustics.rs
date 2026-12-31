use std::collections::{HashMap, VecDeque};
use std::f32::consts::TAU;
use std::sync::Arc;

use glam::{IVec3, Vec3};
use parking_lot::{Condvar, Mutex};
use vox_audio::FULL_BANDWIDTH_HZ;
use vox_vpack::audio::{AcousticMaterial, AudioCatalog};

use crate::config::AcousticQuality;
use crate::job_system::{JobPriority, JobSystem};
use crate::voxel_mirror::{
    MirrorChunkPage, MirrorManager, MirrorPageState, mirror_bit_test, mirror_chunk_and_local,
    mirror_index_from_local,
};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};

pub(crate) const ACOUSTIC_SOURCE_LIMIT: usize = 64;
const PAGE_RADIUS: i32 = 2;
const PAGES_REFRESHED_PER_UPDATE: usize = 4;
const CHUNK_VOXELS: usize = (CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE) as usize;
const LISTENER_RAYS: usize = 48;
const LISTENER_RAY_BLOCKS: f32 = 48.0;
const OCCLUSION_RAYS: usize = 5;
const OCCLUSION_SPREAD: f32 = 0.45;
const OCCLUSION_RAY_BLOCKS: f32 = 64.0;
const SILENT_TRANSMISSION: f32 = 0.01;
const COARSE_CELL_BLOCKS: i32 = 2;
const COARSE_RADIUS: i32 = 12;
const COARSE_SIDE: usize = (COARSE_RADIUS * 2 + 1) as usize;
const COARSE_COUNT: usize = COARSE_SIDE * COARSE_SIDE * COARSE_SIDE;
const WINDOW_SIDE: usize = COARSE_SIDE * COARSE_CELL_BLOCKS as usize;
const UNREACHED: u8 = u8::MAX;
const DIFFRACTION_GAIN: f32 = 0.8;
const DIFFRACTION_DETOUR_BLOCKS: f32 = 10.0;
const DIFFRACTION_LOWPASS_HZ: f32 = 7_000.0;
const DIFFRACTION_LOWPASS_FLOOR_HZ: f32 = 900.0;
const REVERB_SECONDS: [f32; 2] = [0.2, 5.0];
const ROOM_BLOCKS: [f32; 2] = [2.0, 60.0];
const SABINE_FACTOR: f32 = 0.02;
const NEIGHBORHOOD: [[i32; 3]; 7] = [
    [0, 0, 0],
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SourceAcoustics {
    pub(crate) gain: f32,
    pub(crate) lowpass_hz: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ListenerAcoustics {
    pub(crate) sky_fraction: f32,
    pub(crate) openness: f32,
    pub(crate) room_size: f32,
    pub(crate) absorption: f32,
    pub(crate) reverb_seconds: f32,
    pub(crate) reverb_level: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AcousticSolution {
    pub(crate) listener: Option<ListenerAcoustics>,
    pub(crate) sources: HashMap<u64, SourceAcoustics>,
}

#[derive(Clone)]
pub(crate) struct AcousticRequest {
    listener: Vec3,
    sources: Vec<(u64, Vec3)>,
    pages: HashMap<ChunkCoordinate, Arc<AcousticPage>>,
    materials: Arc<[AcousticMaterial]>,
    quality: AcousticQuality,
}

#[derive(Debug)]
struct AcousticPage {
    revision: (u32, u32),
    occluding: Box<[u32]>,
    materials: Box<[u8]>,
}

pub(crate) struct AcousticTracker {
    catalog: Arc<AudioCatalog>,
    permeable_blocks: Arc<[bool]>,
    materials: Arc<[AcousticMaterial]>,
    pages: HashMap<ChunkCoordinate, Arc<AcousticPage>>,
    solver: AcousticSolver,
}

#[derive(Default)]
struct AcousticSolver {
    job_system: Option<Arc<JobSystem>>,
    slot: Arc<SolverSlot>,
}

#[derive(Default)]
struct SolverSlot {
    state: Mutex<SolverState>,
    signal: Condvar,
}

#[derive(Default)]
struct SolverState {
    latest: Option<AcousticSolution>,
    queued: Option<AcousticRequest>,
    in_flight: bool,
    cancelled: bool,
}

struct InFlightGuard {
    slot: Arc<SolverSlot>,
    is_armed: bool,
}

struct RayHit {
    distance: f32,
    material: u8,
}

struct CoarsePaths {
    origin: IVec3,
    steps: Vec<u8>,
}

struct OccupancyWindow {
    columns: Vec<u64>,
}

impl Default for SourceAcoustics {
    fn default() -> Self {
        Self {
            gain: 1.0,
            lowpass_hz: FULL_BANDWIDTH_HZ,
        }
    }
}

impl AcousticTracker {
    pub(crate) fn new(catalog: Arc<AudioCatalog>, permeable_blocks: Arc<[bool]>) -> Self {
        let materials = catalog.materials.clone().into();
        Self {
            catalog,
            permeable_blocks,
            materials,
            pages: HashMap::new(),
            solver: AcousticSolver::default(),
        }
    }

    pub(crate) fn configure_job_system(&mut self, job_system: Arc<JobSystem>) {
        self.solver.job_system = Some(job_system);
    }

    pub(crate) fn stop_jobs(&self) {
        self.solver.cancel_and_wait();
    }

    pub(crate) fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub(crate) fn occluder(&self, listener: Vec3, quality: AcousticQuality) -> AcousticRequest {
        AcousticRequest {
            listener,
            sources: Vec::new(),
            pages: self.pages.clone(),
            materials: Arc::clone(&self.materials),
            quality,
        }
    }

    pub(crate) fn take_solution(&self) -> Option<AcousticSolution> {
        self.solver.slot.state.lock().latest.take()
    }

    pub(crate) fn update(
        &mut self,
        mirror: &parking_lot::RwLock<MirrorManager>,
        listener: Vec3,
        mut sources: Vec<(u64, Vec3)>,
        quality: AcousticQuality,
    ) {
        let _zone = vox_tracy::zone_span("audio_acoustics_request");
        self.refresh_pages(&mirror.read(), listener);
        sources.truncate(ACOUSTIC_SOURCE_LIMIT);
        self.solver.submit(AcousticRequest {
            sources,
            ..self.occluder(listener, quality)
        });
    }

    fn refresh_pages(&mut self, mirror: &MirrorManager, listener: Vec3) {
        let (center, _) = mirror_chunk_and_local(listener.floor().as_ivec3().to_array());
        self.pages.retain(|coordinate, _| {
            (0..3).all(|axis| (coordinate[axis] - center[axis]).abs() <= PAGE_RADIUS)
                && materialized_page(mirror, *coordinate).is_some()
        });
        let mut stale: Vec<(i32, ChunkCoordinate)> = chunks_around(center)
            .filter(|coordinate| {
                materialized_page(mirror, *coordinate).is_some_and(|page| {
                    self.pages
                        .get(coordinate)
                        .is_none_or(|known| known.revision != (page.generation, page.edit_seq))
                })
            })
            .map(|coordinate| {
                let distance =
                    (IVec3::from_array(coordinate) - IVec3::from_array(center)).length_squared();
                (distance, coordinate)
            })
            .collect();
        stale.sort_unstable();
        for (_, coordinate) in stale.into_iter().take(PAGES_REFRESHED_PER_UPDATE) {
            if let Some(page) = materialized_page(mirror, coordinate) {
                self.pages.insert(
                    coordinate,
                    Arc::new(AcousticPage::build(
                        page,
                        &self.permeable_blocks,
                        &self.catalog.material_by_block,
                    )),
                );
            }
        }
    }
}

impl AcousticPage {
    fn build(page: &MirrorChunkPage, permeable_blocks: &[bool], block_materials: &[u8]) -> Self {
        let mut occluding: Box<[u32]> = page.solid.to_vec().into_boxed_slice();
        let mut materials = vec![0u8; CHUNK_VOXELS].into_boxed_slice();
        for (column, word) in occluding.iter_mut().enumerate() {
            let mut remaining = *word;
            while remaining != 0 {
                let height = remaining.trailing_zeros();
                remaining &= remaining - 1;
                let index = (column << 5) | height as usize;
                let block = usize::from(page.ids[index]);
                if permeable_blocks
                    .get(block)
                    .is_some_and(|permeable| *permeable)
                {
                    *word &= !(1 << height);
                } else {
                    materials[index] = block_materials.get(block).copied().unwrap_or(0);
                }
            }
        }
        Self {
            revision: (page.generation, page.edit_seq),
            occluding,
            materials,
        }
    }
}

impl AcousticRequest {
    fn material_at(&self, voxel: IVec3) -> Option<u8> {
        let (chunk, local) = mirror_chunk_and_local(voxel.to_array());
        let page = self.pages.get(&chunk)?;
        let index = mirror_index_from_local(local);
        mirror_bit_test(&page.occluding, index).then(|| page.materials[index as usize])
    }

    fn material(&self, index: u8) -> AcousticMaterial {
        self.materials
            .get(usize::from(index))
            .copied()
            .unwrap_or_default()
    }

    fn solve(&self) -> AcousticSolution {
        let _zone = vox_tracy::zone_span("audio_acoustics_solve");
        if self.quality == AcousticQuality::Off {
            return AcousticSolution {
                listener: None,
                sources: self
                    .sources
                    .iter()
                    .map(|(key, _)| (*key, SourceAcoustics::default()))
                    .collect(),
            };
        }
        let paths = (self.quality == AcousticQuality::Full && !self.sources.is_empty())
            .then(|| CoarsePaths::solve(self));
        AcousticSolution {
            listener: Some(self.solve_listener()),
            sources: self
                .sources
                .iter()
                .map(|(key, position)| {
                    let direct = self.occlude(*position);
                    let acoustics = paths
                        .as_ref()
                        .and_then(|paths| paths.diffract(self.listener, *position))
                        .map_or(direct, |around| combine(direct, around));
                    (*key, acoustics)
                })
                .collect(),
        }
    }

    fn solve_listener(&self) -> ListenerAcoustics {
        let mut upward = 0.0f32;
        let mut upward_open = 0.0f32;
        let mut open = 0.0f32;
        let mut distance_sum = 0.0f32;
        let mut absorption_sum = 0.0f32;
        let mut reflectivity_sum = 0.0f32;
        for index in 0..LISTENER_RAYS {
            let direction = fibonacci_direction(index, LISTENER_RAYS);
            let hit = self.first_hit(self.listener, direction, LISTENER_RAY_BLOCKS);
            if direction.y > 0.0 {
                upward += 1.0;
            }
            let Some(hit) = hit else {
                open += 1.0;
                if direction.y > 0.0 {
                    upward_open += 1.0;
                }
                continue;
            };
            let material = self.material(hit.material);
            distance_sum += hit.distance;
            absorption_sum += material.absorption;
            reflectivity_sum += material.reflectivity;
        }
        let openness = open / LISTENER_RAYS as f32;
        let hits = (LISTENER_RAYS as f32 - open).max(1.0);
        let mean_distance = distance_sum / hits;
        let absorption = absorption_sum / hits;
        let effective = (absorption * (1.0 - openness) + openness).clamp(0.02, 1.0);
        let enclosed = 1.0 - openness;
        ListenerAcoustics {
            sky_fraction: upward_open / upward.max(1.0),
            openness,
            room_size: (mean_distance * 2.0).clamp(ROOM_BLOCKS[0], ROOM_BLOCKS[1]),
            absorption,
            reverb_seconds: (SABINE_FACTOR * mean_distance * 2.0 / effective)
                .clamp(REVERB_SECONDS[0], REVERB_SECONDS[1]),
            reverb_level: enclosed * enclosed * reflectivity_sum / hits,
        }
    }

    fn first_hit(&self, origin: Vec3, direction: Vec3, limit: f32) -> Option<RayHit> {
        let start = origin.floor().as_ivec3();
        let mut found = None;
        walk_voxels(origin, direction, limit, |voxel, distance| {
            if voxel == start {
                return true;
            }
            found = self
                .material_at(voxel)
                .map(|material| RayHit { distance, material });
            found.is_none()
        });
        found
    }

    pub(crate) fn occlude(&self, source: Vec3) -> SourceAcoustics {
        let offset = source - self.listener;
        let distance = offset.length();
        if distance < 1.0 || self.quality == AcousticQuality::Off {
            return SourceAcoustics::default();
        }
        let direction = offset / distance;
        let side = direction.any_orthonormal_vector();
        let up = direction.cross(side);
        let spread = [
            Vec3::ZERO,
            side * OCCLUSION_SPREAD,
            -side * OCCLUSION_SPREAD,
            up * OCCLUSION_SPREAD,
            -up * OCCLUSION_SPREAD,
        ];
        let mut gain = 0.0f32;
        let mut weighted_lowpass = 0.0f32;
        for shift in spread {
            let ray = self.transmit(source, source + shift);
            gain += ray.gain;
            weighted_lowpass += ray.gain * ray.lowpass_hz.ln();
        }
        SourceAcoustics {
            gain: gain / OCCLUSION_RAYS as f32,
            lowpass_hz: if gain > 0.0 {
                (weighted_lowpass / gain).exp()
            } else {
                DIFFRACTION_LOWPASS_FLOOR_HZ
            },
        }
    }

    fn transmit(&self, source: Vec3, target: Vec3) -> SourceAcoustics {
        let offset = target - self.listener;
        let distance = offset.length().min(OCCLUSION_RAY_BLOCKS);
        let listener_voxel = self.listener.floor().as_ivec3();
        let source_voxel = source.floor().as_ivec3();
        let mut result = SourceAcoustics::default();
        walk_voxels(
            self.listener,
            offset.normalize_or_zero(),
            distance,
            |voxel, _| {
                if voxel == listener_voxel || voxel == source_voxel {
                    return true;
                }
                if let Some(index) = self.material_at(voxel) {
                    let material = self.material(index);
                    result.gain *= material.transmission;
                    result.lowpass_hz = result.lowpass_hz.min(material.lowpass_hz.max(20.0));
                }
                result.gain > SILENT_TRANSMISSION
            },
        );
        if result.gain <= SILENT_TRANSMISSION {
            result.gain = 0.0;
        }
        result
    }
}

impl OccupancyWindow {
    fn gather(request: &AcousticRequest, origin: IVec3) -> Self {
        let mut columns = vec![0u64; WINDOW_SIDE * WINDOW_SIDE];
        for (coordinate, page) in &request.pages {
            let base = IVec3::from_array(*coordinate) * CHUNK_SIZE - origin;
            let range = |axis: usize| {
                let first = (-base[axis]).max(0);
                let last = (WINDOW_SIDE as i32 - base[axis]).min(CHUNK_SIZE);
                first..last
            };
            if base.y >= WINDOW_SIDE as i32 || base.y <= -CHUNK_SIZE {
                continue;
            }
            for local_x in range(0) {
                for local_z in range(2) {
                    let word = u64::from(page.occluding[(local_z | (local_x << 5)) as usize]);
                    let column =
                        (base.x + local_x) as usize * WINDOW_SIDE + (base.z + local_z) as usize;
                    columns[column] |= if base.y >= 0 {
                        word << base.y
                    } else {
                        word >> -base.y
                    };
                }
            }
        }
        Self { columns }
    }

    fn open_pair(&self, near: IVec3, far: IVec3) -> bool {
        [near, far].into_iter().all(|voxel| {
            let column = voxel.x as usize * WINDOW_SIDE + voxel.z as usize;
            (self.columns[column] >> voxel.y) & 1 == 0
        })
    }

    fn is_face_open(&self, cell: IVec3, axis: usize) -> bool {
        let base = cell * COARSE_CELL_BLOCKS;
        let mut step = IVec3::ZERO;
        step[axis] = 1;
        let [first, second] = [(axis + 1) % 3, (axis + 2) % 3];
        (0..4).any(|corner| {
            let mut near = base + step;
            near[first] += corner & 1;
            near[second] += corner >> 1;
            self.open_pair(near, near + step)
        })
    }
}

impl CoarsePaths {
    fn solve(request: &AcousticRequest) -> Self {
        let _zone = vox_tracy::zone_span("audio_diffraction");
        let center = coarse_cell(request.listener);
        let origin = center - IVec3::splat(COARSE_RADIUS);
        let window = OccupancyWindow::gather(request, origin * COARSE_CELL_BLOCKS);
        let mut steps = vec![UNREACHED; COARSE_COUNT];
        let start = IVec3::splat(COARSE_RADIUS);
        steps[coarse_index(start)] = 0;
        let mut frontier = VecDeque::from([start]);
        while let Some(cell) = frontier.pop_front() {
            let known = steps[coarse_index(cell)];
            if known + 1 >= COARSE_SIDE as u8 * 2 {
                continue;
            }
            for axis in 0..3 {
                for direction in [-1, 1] {
                    let mut next = cell;
                    next[axis] += direction;
                    if next[axis] < 0
                        || next[axis] >= COARSE_SIDE as i32
                        || steps[coarse_index(next)] != UNREACHED
                    {
                        continue;
                    }
                    if window.is_face_open(if direction > 0 { cell } else { next }, axis) {
                        steps[coarse_index(next)] = known + 1;
                        frontier.push_back(next);
                    }
                }
            }
        }
        Self { origin, steps }
    }

    fn diffract(&self, listener: Vec3, source: Vec3) -> Option<SourceAcoustics> {
        let local = coarse_cell(source) - self.origin;
        let steps = NEIGHBORHOOD
            .into_iter()
            .filter_map(|offset| {
                let cell = local + IVec3::from_array(offset);
                let is_inside = cell.min_element() >= 0 && cell.max_element() < COARSE_SIDE as i32;
                let steps = is_inside.then(|| self.steps[coarse_index(cell)])?;
                (steps != UNREACHED)
                    .then(|| i32::from(steps) + offset.iter().map(|axis| axis.abs()).sum::<i32>())
            })
            .min()?;
        let straight = (coarse_cell(source) - coarse_cell(listener))
            .abs()
            .element_sum();
        let detour = ((steps - straight).max(0) * COARSE_CELL_BLOCKS) as f32;
        let bend = 1.0 + detour / DIFFRACTION_DETOUR_BLOCKS;
        Some(SourceAcoustics {
            gain: DIFFRACTION_GAIN / bend,
            lowpass_hz: (DIFFRACTION_LOWPASS_HZ / bend).max(DIFFRACTION_LOWPASS_FLOOR_HZ),
        })
    }
}

impl AcousticSolver {
    fn submit(&self, request: AcousticRequest) {
        let Some(job_system) = self.job_system.as_ref() else {
            let solution = request.solve();
            self.slot.state.lock().latest = Some(solution);
            return;
        };
        {
            let mut state = self.slot.state.lock();
            if state.cancelled {
                return;
            }
            if state.in_flight {
                state.queued = Some(request);
                return;
            }
            state.in_flight = true;
        }
        let slot = Arc::clone(&self.slot);
        let submitted = job_system.submit(JobPriority::Simulation, move || {
            let mut guard = InFlightGuard {
                slot,
                is_armed: true,
            };
            let mut current = Some(request);
            while let Some(request) = current.take() {
                let solution = request.solve();
                let mut state = guard.slot.state.lock();
                if !state.cancelled {
                    state.latest = Some(solution);
                    current = state.queued.take();
                }
                if current.is_none() {
                    state.in_flight = false;
                    guard.slot.signal.notify_all();
                    guard.is_armed = false;
                }
            }
        });
        if !submitted {
            self.slot.state.lock().in_flight = false;
        }
    }

    fn cancel_and_wait(&self) {
        let mut state = self.slot.state.lock();
        state.cancelled = true;
        state.queued = None;
        while state.in_flight {
            self.slot.signal.wait(&mut state);
        }
    }
}

impl Drop for AcousticSolver {
    fn drop(&mut self) {
        self.cancel_and_wait();
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if self.is_armed {
            self.slot.state.lock().in_flight = false;
            self.slot.signal.notify_all();
        }
    }
}

fn combine(direct: SourceAcoustics, around: SourceAcoustics) -> SourceAcoustics {
    let bent = around.gain * (1.0 - direct.gain);
    let total = direct.gain + bent;
    if total <= 0.0 {
        return direct;
    }
    let lowpass = (direct.gain * direct.lowpass_hz.ln() + bent * around.lowpass_hz.ln()) / total;
    SourceAcoustics {
        gain: total,
        lowpass_hz: lowpass.exp(),
    }
}

fn walk_voxels(
    origin: Vec3,
    direction: Vec3,
    limit: f32,
    mut visit: impl FnMut(IVec3, f32) -> bool,
) {
    let mut voxel = origin.floor().as_ivec3();
    let step = direction.signum().as_ivec3();
    let mut crossing = [f32::INFINITY; 3];
    let mut span = [f32::INFINITY; 3];
    for axis in 0..3 {
        if direction[axis].abs() > 1.0e-6 {
            let edge = voxel[axis] as f32 + if direction[axis] > 0.0 { 1.0 } else { 0.0 };
            crossing[axis] = (edge - origin[axis]) / direction[axis];
            span[axis] = 1.0 / direction[axis].abs();
        }
    }
    let mut distance = 0.0;
    while distance <= limit && visit(voxel, distance) {
        let axis = (0..3)
            .min_by(|left, right| crossing[*left].total_cmp(&crossing[*right]))
            .unwrap_or(0);
        distance = crossing[axis];
        if !distance.is_finite() {
            return;
        }
        voxel[axis] += step[axis];
        crossing[axis] += span[axis];
    }
}

fn fibonacci_direction(index: usize, count: usize) -> Vec3 {
    const GOLDEN_TURN: f32 = 0.618_034;
    let height = 1.0 - 2.0 * (index as f32 + 0.5) / count as f32;
    let radius = (1.0 - height * height).max(0.0).sqrt();
    let angle = (index as f32 * GOLDEN_TURN).fract() * TAU;
    Vec3::new(radius * angle.cos(), height, radius * angle.sin())
}

fn coarse_cell(position: Vec3) -> IVec3 {
    (position / COARSE_CELL_BLOCKS as f32).floor().as_ivec3()
}

fn coarse_index(cell: IVec3) -> usize {
    (cell.x as usize * COARSE_SIDE + cell.z as usize) * COARSE_SIDE + cell.y as usize
}

fn chunks_around(center: ChunkCoordinate) -> impl Iterator<Item = ChunkCoordinate> {
    let side = PAGE_RADIUS * 2 + 1;
    (0..side * side * side).map(move |index| {
        [
            center[0] + index % side - PAGE_RADIUS,
            center[1] + index / side % side - PAGE_RADIUS,
            center[2] + index / (side * side) - PAGE_RADIUS,
        ]
    })
}

fn materialized_page(
    mirror: &MirrorManager,
    coordinate: ChunkCoordinate,
) -> Option<&MirrorChunkPage> {
    mirror
        .pages
        .get(&coordinate)
        .and_then(|index| mirror.pool.get(*index))
        .filter(|page| page.state == MirrorPageState::Materialized)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STONE: AcousticMaterial = AcousticMaterial {
        absorption: 0.05,
        transmission: 0.05,
        lowpass_hz: 400.0,
        reflectivity: 0.9,
    };

    fn request(
        listener: Vec3,
        sources: &[Vec3],
        quality: AcousticQuality,
        is_solid: impl Fn([i32; 3]) -> bool,
    ) -> AcousticRequest {
        let mut pages = HashMap::new();
        for coordinate in chunks_around([0, 0, 0]) {
            let mut occluding = vec![0u32; CHUNK_VOXELS / 32].into_boxed_slice();
            for index in 0..CHUNK_VOXELS {
                let local = [index >> 10, index & 31, (index >> 5) & 31];
                let world =
                    std::array::from_fn(|axis| coordinate[axis] * CHUNK_SIZE + local[axis] as i32);
                if is_solid(world) {
                    occluding[index >> 5] |= 1 << (index & 31);
                }
            }
            pages.insert(
                coordinate,
                Arc::new(AcousticPage {
                    revision: (0, 0),
                    occluding,
                    materials: vec![0; CHUNK_VOXELS].into_boxed_slice(),
                }),
            );
        }
        AcousticRequest {
            listener,
            sources: (0u64..).zip(sources.iter().copied()).collect(),
            pages,
            materials: vec![STONE].into(),
            quality,
        }
    }

    fn is_wall_with_door([x, y, z]: [i32; 3]) -> bool {
        y < 0 || (x == 6 && y < 20 && !(z == 8 && y < 2))
    }

    #[test]
    fn audio_acoustics_wall_muffles_and_air_does_not() {
        let listener = Vec3::new(1.5, 1.5, 1.5);
        let source = Vec3::new(11.5, 1.5, 1.5);
        let open = request(listener, &[source], AcousticQuality::Occlusion, |voxel| {
            voxel[1] < 0
        })
        .solve();
        let closed = request(
            listener,
            &[source],
            AcousticQuality::Occlusion,
            is_wall_with_door,
        )
        .solve();
        assert!(open.sources[&0].gain > 0.99);
        assert!(open.sources[&0].lowpass_hz > 17_000.0);
        assert!(closed.sources[&0].gain < 0.1);
        assert!(closed.sources[&0].lowpass_hz < 500.0);
    }

    #[test]
    fn audio_acoustics_sound_passes_around_the_door_without_jumps() {
        let listener = Vec3::new(1.5, 1.5, 1.5);
        let sources: Vec<Vec3> = (0..40)
            .map(|step| Vec3::new(11.5, 1.5, 1.5 + step as f32 * 0.25))
            .collect();
        let through = request(listener, &sources, AcousticQuality::Full, is_wall_with_door).solve();
        let sealed = request(listener, &sources[..1], AcousticQuality::Full, |voxel| {
            voxel[1] < 0 || voxel[0] == 6
        })
        .solve();
        assert!(through.sources[&0].gain > 0.25);
        assert!(sealed.sources[&0].gain < 0.1);
        for step in 1..sources.len() as u64 {
            let change = through.sources[&step].gain - through.sources[&(step - 1)].gain;
            assert!(change.abs() < 0.35, "salto de {change} no passo {step}");
        }
    }

    #[test]
    fn audio_acoustics_tells_open_sky_from_room_and_cave() {
        let listener = Vec3::new(0.5, 1.5, 0.5);
        let solve = |is_solid: &dyn Fn([i32; 3]) -> bool| {
            request(listener, &[], AcousticQuality::Full, is_solid)
                .solve()
                .listener
                .unwrap()
        };
        let sky = solve(&|[_, y, _]| y < 0);
        let room = solve(&|[x, y, z]| y < 0 || y > 3 || x.abs() > 3 || z.abs() > 3);
        let cave = solve(&|[x, y, z]| y < 0 || y > 14 || x.abs() > 14 || z.abs() > 14);
        assert!(sky.sky_fraction > 0.95 && sky.reverb_level < 0.3);
        assert_eq!(room.sky_fraction, 0.0);
        assert_eq!(cave.sky_fraction, 0.0);
        assert!(cave.room_size > room.room_size * 2.0);
        assert!(cave.reverb_seconds > room.reverb_seconds * 1.5);
        assert!(room.reverb_seconds > sky.reverb_seconds);
    }

    #[test]
    fn audio_acoustics_unknown_chunks_do_not_block() {
        let mut unknown = request(
            Vec3::splat(0.5),
            &[Vec3::new(20.5, 0.5, 0.5)],
            AcousticQuality::Occlusion,
            |_| true,
        );
        unknown.pages.clear();
        assert!(unknown.solve().sources[&0].gain > 0.99);
    }

    #[test]
    fn audio_acoustics_solver_keeps_only_the_latest_request() {
        let job_system = Arc::new(JobSystem::new(1));
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let held_gate = Arc::clone(&gate);
        assert!(job_system.submit(JobPriority::Simulation, move || {
            let mut is_open = held_gate.0.lock();
            while !*is_open {
                held_gate.1.wait(&mut is_open);
            }
        }));
        let mut solver = AcousticSolver::default();
        solver.job_system = Some(Arc::clone(&job_system));
        for step in 1..=3 {
            let sources = vec![Vec3::new(5.0, 1.0, 1.0); step];
            solver.submit(request(
                Vec3::ONE,
                &sources,
                AcousticQuality::Occlusion,
                |_| false,
            ));
        }
        *gate.0.lock() = true;
        gate.1.notify_all();
        let mut state = solver.slot.state.lock();
        while state.in_flight {
            solver.slot.signal.wait(&mut state);
        }
        assert!(state.queued.is_none());
        assert_eq!(state.latest.take().unwrap().sources.len(), 3);
        drop(state);
        solver.cancel_and_wait();
        job_system.shutdown();
    }

    #[test]
    fn audio_acoustics_permeable_blocks_let_sound_through() {
        let mut mirror = MirrorManager::new(4, 4);
        let page_index = mirror.acquire_page([0, 0, 0]).unwrap();
        mirror.fill_empty(page_index, &[false, true, true]);
        let page = &mut mirror.pool[page_index];
        for (height, block) in [(3usize, 1u16), (4, 2)] {
            page.ids[height] = block;
            page.solid[0] |= 1 << height;
        }
        let built = AcousticPage::build(page, &[false, false, true], &[0, 1, 1]);
        assert_eq!(built.occluding[0], 1 << 3);
        assert_eq!(built.materials[3], 1);
    }
}
