use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tracing::info;
use vox_vpack::{PHYSICS_DEFAULT_FRICTION, PHYSICS_DEFAULT_RESTITUTION};

use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::floor_div_i32;
use crate::voxel_mirror::{
    MIRROR_HEIGHT_EMPTY, MirrorManager, MirrorPageState, mirror_chunk_and_local,
    mirror_index_from_local,
};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};

pub const PHYSICS_FIXED_DELTA_TIME: f32 = 1.0 / 60.0;
pub const PHYSICS_MAX_STEPS_PER_FRAME: u32 = 5;
pub const PHYSICS_MAX_FRAME_DELTA_TIME: f32 = 0.25;
pub const PHYSICS_GRAVITY: f32 = -24.0;
pub const PHYSICS_TERMINAL_VELOCITY: f32 = -60.0;
pub const PHYSICS_MAX_SUBSTEP: f32 = 0.4;
pub const PHYSICS_STEP_UP_HEIGHT: f32 = 1.0;
pub const PHYSICS_GROUND_EPSILON: f32 = 0.0001;
pub const PHYSICS_FRICTION_DAMPING: f32 = 10.0;
pub const JUMP_HEIGHT_VOXELS: f32 = 1.5;

pub const PHYSICS_HANDLE_INVALID: PhysicsHandle = PhysicsHandle(u32::MAX);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PhysicsHandle(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicsRayResult {
    Hit,
    Miss,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PhysicsBody {
    pub position: [f32; 3],
    pub size: [f32; 3],
    pub velocity: [f32; 3],
    pub grounded: bool,
    pub frozen: bool,
    pub allow_step_up: bool,
    pub frozen_materialized_snapshot: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct PhysicsBodySnapshot {
    pub position: [f32; 3],
    pub previous_position: [f32; 3],
    pub velocity: [f32; 3],
    pub size: [f32; 3],
    pub grounded: bool,
    pub frozen: bool,
    pub last_step_instant: Instant,
}

impl Default for PhysicsBodySnapshot {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            previous_position: [0.0; 3],
            velocity: [0.0; 3],
            size: [0.0; 3],
            grounded: false,
            frozen: false,
            last_step_instant: Instant::now(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum PhysicsCommand {
    SetVelocityXz {
        handle: PhysicsHandle,
        velocity_x: f32,
        velocity_z: f32,
    },
    SetPosition {
        handle: PhysicsHandle,
        position: [f32; 3],
    },
    Jump {
        handle: PhysicsHandle,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct PhysicsContact {
    pub voxel: [i32; 3],
    pub block_id: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct PhysicsRayHit {
    pub result: PhysicsRayResult,
    pub voxel: [i32; 3],
    pub block_id: u16,
    pub distance: f32,
    pub normal: [i32; 3],
    pub unknown_chunk: ChunkCoordinate,
}

impl Default for PhysicsRayHit {
    fn default() -> Self {
        Self {
            result: PhysicsRayResult::Miss,
            voxel: [0; 3],
            block_id: 0,
            distance: 0.0,
            normal: [0; 3],
            unknown_chunk: [0; 3],
        }
    }
}

#[derive(Clone, Debug)]
pub struct BlockPhysicsTables {
    pub solid: Vec<bool>,
    pub blocking: Vec<bool>,
    pub hittable: Vec<bool>,
    pub restitution: Vec<f32>,
}

impl BlockPhysicsTables {
    pub fn from_assets(assets: &VoxelAssets) -> Self {
        let count = assets.registry.len().max(assets.block_physics.len());
        let mut solid = Vec::with_capacity(count);
        let mut blocking = Vec::with_capacity(count);
        let mut hittable = Vec::with_capacity(count);
        let mut restitution = Vec::with_capacity(count);
        for block_id in 0..count as u32 {
            solid.push(assets.block_is_solid(block_id));
            blocking.push(assets.block_is_blocking(block_id));
            hittable.push(assets.block_is_hittable(block_id));
            restitution.push(assets.block_restitution(block_id));
        }
        Self {
            solid,
            blocking,
            hittable,
            restitution,
        }
    }

    pub fn is_blocking(&self, block_id: u32) -> bool {
        self.blocking.get(block_id as usize).copied().unwrap_or(false)
    }

    pub fn is_hittable(&self, block_id: u32) -> bool {
        self.hittable.get(block_id as usize).copied().unwrap_or(false)
    }

    pub fn restitution_for(&self, block_id: u32) -> f32 {
        self.restitution
            .get(block_id as usize)
            .copied()
            .unwrap_or(PHYSICS_DEFAULT_RESTITUTION)
    }
}

struct PhysicsSharedState {
    bodies: Vec<PhysicsBody>,
    free_handles: Vec<PhysicsHandle>,
    commands: Vec<PhysicsCommand>,
    published: Vec<PhysicsBodySnapshot>,
    last_step_instant: Instant,
    accumulator: f32,
    stats_steps: u64,
    stats_contacts: u64,
    stats_voxels: u64,
    stats_frozen_frames: u64,
    unknown_hits: u64,
}

pub struct PhysicsManager {
    state: Arc<Mutex<PhysicsSharedState>>,
    pending_requests: Arc<Mutex<HashSet<ChunkCoordinate>>>,
    pending_requests_count: Arc<AtomicI32>,
    stop_requested: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    tables: Arc<BlockPhysicsTables>,
}

impl PhysicsManager {
    pub fn start(
        mirror: Arc<Mutex<MirrorManager>>,
        tables: Arc<BlockPhysicsTables>,
    ) -> Self {
        let state = Arc::new(Mutex::new(PhysicsSharedState {
            bodies: Vec::with_capacity(16),
            free_handles: Vec::with_capacity(16),
            commands: Vec::with_capacity(16),
            published: Vec::with_capacity(16),
            last_step_instant: Instant::now(),
            accumulator: 0.0,
            stats_steps: 0,
            stats_contacts: 0,
            stats_voxels: 0,
            stats_frozen_frames: 0,
            unknown_hits: 0,
        }));
        let pending_requests = Arc::new(Mutex::new(HashSet::new()));
        let pending_requests_count = Arc::new(AtomicI32::new(0));
        let stop_requested = Arc::new(AtomicBool::new(false));

        let worker_state = Arc::clone(&state);
        let worker_mirror = Arc::clone(&mirror);
        let worker_tables = Arc::clone(&tables);
        let worker_requests = Arc::clone(&pending_requests);
        let worker_requests_count = Arc::clone(&pending_requests_count);
        let worker_stop = Arc::clone(&stop_requested);

        let worker = thread::Builder::new()
            .name("physics".to_owned())
            .spawn(move || {
                vox_tracy::set_thread_name("physics");
                let mut last_tick = Instant::now();
                let target_step = Duration::from_secs_f64(PHYSICS_FIXED_DELTA_TIME as f64);
                while !worker_stop.load(Ordering::Acquire) {
                    let elapsed = last_tick.elapsed();
                    if elapsed < target_step {
                        let remaining = target_step - elapsed;
                        if remaining > Duration::from_millis(4) {
                            thread::sleep(remaining - Duration::from_millis(3));
                        } else {
                            thread::yield_now();
                        }
                        continue;
                    }
                    last_tick = Instant::now();
                    let delta = (elapsed.as_secs_f32()).min(PHYSICS_MAX_FRAME_DELTA_TIME);
                    physics_tick_internal(
                        &worker_state,
                        &worker_mirror,
                        &worker_tables,
                        &worker_requests,
                        &worker_requests_count,
                        delta,
                    );
                }
            })
            .expect("falha ao iniciar thread physics");

        Self {
            state,
            pending_requests,
            pending_requests_count,
            stop_requested,
            worker: Some(worker),
            tables,
        }
    }

    pub fn stop_worker(&mut self) {
        self.stop_requested.store(true, Ordering::Release);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }

    pub fn body_create(&self, position: [f32; 3], size: [f32; 3], allow_step_up: bool) -> PhysicsHandle {
        let mut guard = self.state.lock();
        let body = PhysicsBody {
            position,
            size,
            velocity: [0.0; 3],
            grounded: false,
            frozen: false,
            allow_step_up,
            frozen_materialized_snapshot: 0,
        };
        let snapshot = PhysicsBodySnapshot {
            position,
            previous_position: position,
            velocity: [0.0; 3],
            size,
            grounded: false,
            frozen: false,
            last_step_instant: guard.last_step_instant,
        };
        if let Some(handle) = guard.free_handles.pop() {
            let index = handle.0 as usize;
            guard.bodies[index] = body;
            guard.published[index] = snapshot;
            return handle;
        }
        let handle = PhysicsHandle(guard.bodies.len() as u32);
        guard.bodies.push(body);
        guard.published.push(snapshot);
        handle
    }

    pub fn body_remove(&self, handle: PhysicsHandle) {
        if handle == PHYSICS_HANDLE_INVALID {
            return;
        }
        let mut guard = self.state.lock();
        let index = handle.0 as usize;
        if index < guard.bodies.len() {
            guard.bodies[index] = PhysicsBody::default();
            guard.published[index] = PhysicsBodySnapshot::default();
            guard.free_handles.push(handle);
        }
    }

    pub fn body_snapshot(&self, handle: PhysicsHandle) -> PhysicsBodySnapshot {
        if handle == PHYSICS_HANDLE_INVALID {
            return PhysicsBodySnapshot::default();
        }
        let guard = self.state.lock();
        let index = handle.0 as usize;
        if index >= guard.published.len() {
            return PhysicsBodySnapshot::default();
        }
        let mut snapshot = guard.published[index];
        snapshot.last_step_instant = guard.last_step_instant;
        snapshot
    }

    pub fn command_set_velocity_xz(&self, handle: PhysicsHandle, velocity_x: f32, velocity_z: f32) {
        let mut guard = self.state.lock();
        guard.commands.push(PhysicsCommand::SetVelocityXz {
            handle,
            velocity_x,
            velocity_z,
        });
    }

    pub fn command_set_position(&self, handle: PhysicsHandle, position: [f32; 3]) {
        let mut guard = self.state.lock();
        guard.commands.push(PhysicsCommand::SetPosition { handle, position });
        let index = handle.0 as usize;
        if index < guard.published.len() {
            guard.published[index].position = position;
            guard.published[index].previous_position = position;
            guard.published[index].velocity = [0.0; 3];
        }
        guard.last_step_instant = Instant::now();
    }

    pub fn command_jump(&self, handle: PhysicsHandle) {
        let mut guard = self.state.lock();
        guard.commands.push(PhysicsCommand::Jump { handle });
    }

    pub fn drain_requested_chunks(&self) -> Vec<ChunkCoordinate> {
        if self.pending_requests_count.load(Ordering::Acquire) == 0 {
            return Vec::new();
        }
        let mut guard = self.pending_requests.lock();
        let drained: Vec<ChunkCoordinate> = guard.drain().collect();
        self.pending_requests_count.store(0, Ordering::Release);
        drained
    }

    pub fn raycast(
        &self,
        mirror: &Mutex<MirrorManager>,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> PhysicsRayHit {
        physics_raycast_with_mirror(
            mirror,
            &self.tables,
            &self.pending_requests,
            &self.pending_requests_count,
            origin,
            direction,
            max_distance,
        )
    }
}

impl Drop for PhysicsManager {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

pub fn physics_aabb_voxels(position: [f32; 3], size: [f32; 3]) -> ([i32; 3], [i32; 3]) {
    let epsilon = PHYSICS_GROUND_EPSILON;
    let lower_bounds = [
        position[0].floor() as i32,
        position[1].floor() as i32,
        position[2].floor() as i32,
    ];
    let upper_bounds = [
        (position[0] + size[0] - epsilon).floor() as i32,
        (position[1] + size[1] - epsilon).floor() as i32,
        (position[2] + size[2] - epsilon).floor() as i32,
    ];
    (lower_bounds, upper_bounds)
}

pub fn physics_raycast_with_mirror(
    mirror_mutex: &Mutex<MirrorManager>,
    tables: &BlockPhysicsTables,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    origin: [f32; 3],
    direction: [f32; 3],
    max_distance: f32,
) -> PhysicsRayHit {
    let _zone = vox_tracy::zone_span("physics_raycast");
    if max_distance <= 0.0 {
        return PhysicsRayHit::default();
    }
    let length =
        (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2])
            .sqrt();
    if length < 1e-9 {
        return PhysicsRayHit::default();
    }
    let normalized = [
        direction[0] / length,
        direction[1] / length,
        direction[2] / length,
    ];

    let mut cell = [
        origin[0].floor() as i32,
        origin[1].floor() as i32,
        origin[2].floor() as i32,
    ];
    let mut step_direction = [1i32; 3];
    let mut t_max = [0.0f32; 3];
    let mut t_delta = [0.0f32; 3];
    for axis in 0..3 {
        if normalized[axis] < 0.0 {
            step_direction[axis] = -1;
        }
        if normalized[axis] != 0.0 {
            let boundary = cell[axis] as f32 + if step_direction[axis] > 0 { 1.0 } else { 0.0 };
            t_max[axis] = (boundary - origin[axis]) / normalized[axis];
            t_delta[axis] = (1.0 / normalized[axis]).abs();
        } else {
            t_max[axis] = f32::MAX / 4.0;
            t_delta[axis] = f32::MAX / 4.0;
        }
    }

    let mut traveled_distance = 0.0f32;
    let mut hit_normal = [0i32; 3];
    let mirror = mirror_mutex.lock();
    loop {
        let Some(sample) = mirror.voxel_get(cell) else {
            let (chunk_coordinate, _) = mirror_chunk_and_local(cell);
            drop(mirror);
            request_chunk(pending_requests, pending_requests_count, chunk_coordinate);
            return PhysicsRayHit {
                result: PhysicsRayResult::Unknown,
                unknown_chunk: chunk_coordinate,
                distance: traveled_distance,
                ..Default::default()
            };
        };
        if tables.is_hittable(sample.block_id as u32) {
            return PhysicsRayHit {
                result: PhysicsRayResult::Hit,
                voxel: cell,
                block_id: sample.block_id,
                distance: traveled_distance,
                normal: hit_normal,
                unknown_chunk: [0; 3],
            };
        }

        let mut stepping_axis = 0usize;
        if t_max[1] < t_max[0] {
            stepping_axis = 1;
        }
        if t_max[stepping_axis] > t_max[2] {
            stepping_axis = 2;
        }
        traveled_distance = t_max[stepping_axis];
        if traveled_distance > max_distance {
            break;
        }
        t_max[stepping_axis] += t_delta[stepping_axis];
        cell[stepping_axis] += step_direction[stepping_axis];
        hit_normal = [0; 3];
        hit_normal[stepping_axis] = -step_direction[stepping_axis];
    }
    PhysicsRayHit::default()
}

fn physics_tick_internal(
    state_mutex: &Mutex<PhysicsSharedState>,
    mirror_mutex: &Mutex<MirrorManager>,
    tables: &BlockPhysicsTables,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    frame_delta_time: f32,
) {
    let _zone = vox_tracy::zone_span("physics_tick");
    let mut state = state_mutex.lock();

    let commands = std::mem::take(&mut state.commands);
    for command in commands {
        match command {
            PhysicsCommand::SetVelocityXz {
                handle,
                velocity_x,
                velocity_z,
            } => {
                if let Some(body) = state.bodies.get_mut(handle.0 as usize) {
                    if body.size[0] > 0.0 {
                        body.velocity[0] = velocity_x;
                        body.velocity[2] = velocity_z;
                    }
                }
            }
            PhysicsCommand::SetPosition { handle, position } => {
                if let Some(body) = state.bodies.get_mut(handle.0 as usize) {
                    if body.size[0] > 0.0 {
                        body.position = position;
                        body.velocity = [0.0; 3];
                    }
                }
            }
            PhysicsCommand::Jump { handle } => {
                if let Some(body) = state.bodies.get_mut(handle.0 as usize) {
                    if body.size[0] > 0.0 && body.grounded && !body.frozen {
                        body.velocity[1] = (2.0 * PHYSICS_GRAVITY.abs() * JUMP_HEIGHT_VOXELS).sqrt();
                        info!(
                            "VS-20 PULO: impulso v0={:.3} u/s em y={:.2}",
                            body.velocity[1], body.position[1]
                        );
                    }
                }
            }
        }
    }

    state.accumulator += frame_delta_time.min(PHYSICS_MAX_FRAME_DELTA_TIME);
    let mut step_count = 0u32;
    if state.accumulator >= PHYSICS_FIXED_DELTA_TIME {
        let mirror = mirror_mutex.lock();
        while state.accumulator >= PHYSICS_FIXED_DELTA_TIME
            && step_count < PHYSICS_MAX_STEPS_PER_FRAME
        {
            let body_count = state.bodies.len();
            for body_index in 0..body_count {
                let body_copy = state.bodies[body_index];
                if body_copy.size[0] <= 0.0 {
                    continue;
                }
                if body_copy.frozen
                    && body_copy.frozen_materialized_snapshot == mirror.stats_materialized_total
                {
                    continue;
                }
                let mut body = body_copy;
                physics_step_body(
                    &mut state,
                    &mirror,
                    tables,
                    pending_requests,
                    pending_requests_count,
                    &mut body,
                );
                state.bodies[body_index] = body;
            }
            state.accumulator -= PHYSICS_FIXED_DELTA_TIME;
            step_count += 1;
        }
    }

    if state.accumulator >= PHYSICS_FIXED_DELTA_TIME {
        state.accumulator = 0.0;
    }

    if step_count > 0 {
        state.last_step_instant = Instant::now();
        for index in 0..state.bodies.len() {
            let body = state.bodies[index];
            let snapshot = &mut state.published[index];
            snapshot.previous_position = snapshot.position;
            snapshot.position = body.position;
            snapshot.velocity = body.velocity;
            snapshot.size = body.size;
            snapshot.grounded = body.grounded;
            snapshot.frozen = body.frozen;
        }
    }
    state.stats_steps += step_count as u64;
}

fn physics_step_body(
    state: &mut PhysicsSharedState,
    mirror: &MirrorManager,
    tables: &BlockPhysicsTables,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    body: &mut PhysicsBody,
) {
    let delta_seconds = PHYSICS_FIXED_DELTA_TIME;
    let initial_position = body.position;
    let initial_velocity = body.velocity;
    let initial_grounded = body.grounded;
    let unknown_before = state.unknown_hits;

    body.velocity[1] = (body.velocity[1] + PHYSICS_GRAVITY * delta_seconds).max(PHYSICS_TERMINAL_VELOCITY);
    let grounded = physics_ground_probe(
        state,
        mirror,
        tables,
        pending_requests,
        pending_requests_count,
        body,
    );
    if grounded && body.velocity[1] < 0.0 {
        body.velocity[1] = 0.0;
    }
    if grounded {
        let damping = (1.0 - PHYSICS_DEFAULT_FRICTION * PHYSICS_FRICTION_DAMPING * delta_seconds).max(0.0);
        body.velocity[0] *= damping;
        body.velocity[2] *= damping;
    }

    let mut contacts = Vec::new();
    let mut vertical_moved = false;
    for axis in 0..3 {
        let delta = body.velocity[axis] * delta_seconds;
        if delta.abs() < 1e-9 {
            continue;
        }
        if axis == 1 {
            vertical_moved = true;
        }
        let contacts_before = contacts.len();
        let (moved_distance, is_blocked) = physics_sweep_axis(
            state,
            mirror,
            tables,
            pending_requests,
            pending_requests_count,
            body,
            axis,
            delta,
            Some(&mut contacts),
        );
        if !is_blocked || contacts.len() == contacts_before {
            continue;
        }
        let contact = contacts[contacts.len() - 1];
        let restitution = tables.restitution_for(contact.block_id as u32);
        if restitution > 0.0 && body.velocity[axis].abs() > 1.0 {
            body.velocity[axis] = -body.velocity[axis] * restitution;
        } else {
            body.velocity[axis] = 0.0;
        }
        if body.allow_step_up && axis != 1 && moved_distance.abs() < delta.abs() && grounded {
            body.position[axis] = initial_position[axis] + moved_distance;
            if physics_step_up(
                state,
                mirror,
                tables,
                pending_requests,
                pending_requests_count,
                body,
                axis,
                delta - moved_distance,
            ) {
                contacts.pop();
                vertical_moved = true;
                continue;
            }
            body.position[axis] = initial_position[axis] + moved_distance;
        }
    }

    if vertical_moved {
        body.grounded = physics_ground_probe(
            state,
            mirror,
            tables,
            pending_requests,
            pending_requests_count,
            body,
        );
        if body.grounded && body.velocity[1] < 0.0 {
            body.velocity[1] = 0.0;
        }
    } else {
        body.grounded = grounded;
    }

    if state.unknown_hits > unknown_before {
        body.position = initial_position;
        body.velocity = initial_velocity;
        body.grounded = initial_grounded;
        body.frozen = true;
        body.frozen_materialized_snapshot = mirror.stats_materialized_total;
        state.stats_frozen_frames += 1;
        return;
    }
    body.frozen = false;
}

#[allow(clippy::too_many_arguments)]
fn physics_sweep_axis(
    state: &mut PhysicsSharedState,
    mirror: &MirrorManager,
    tables: &BlockPhysicsTables,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    body: &mut PhysicsBody,
    axis: usize,
    delta: f32,
    mut contact_list: Option<&mut Vec<PhysicsContact>>,
) -> (f32, bool) {
    let mut moved_distance = 0.0f32;
    let mut remaining_distance = delta;
    while remaining_distance.abs() > 1e-9 {
        let substep = remaining_distance.clamp(-PHYSICS_MAX_SUBSTEP, PHYSICS_MAX_SUBSTEP);
        let candidate_coordinate = body.position[axis] + substep;
        let mut clamped_position = 0.0f32;
        let mut has_clamping = false;
        let mut contact = PhysicsContact {
            voxel: [0; 3],
            block_id: 0,
        };
        let mut test_position = body.position;
        test_position[axis] = candidate_coordinate;
        let (lower_bounds, upper_bounds) = physics_aabb_voxels(test_position, body.size);
        for x in lower_bounds[0]..=upper_bounds[0] {
            for y in lower_bounds[1]..=upper_bounds[1] {
                for z in lower_bounds[2]..=upper_bounds[2] {
                    state.stats_voxels += 1;
                    let voxel = [x, y, z];
                    let (is_blocking, is_known, block_id) =
                        physics_voxel_query(mirror, tables, voxel);
                    if !is_known {
                        record_unknown(state, pending_requests, pending_requests_count, voxel);
                        return (moved_distance, true);
                    }
                    if !is_blocking {
                        continue;
                    }
                    let clamped_candidate = if substep > 0.0 {
                        (voxel[axis] as f32 - body.size[axis]).max(body.position[axis])
                    } else {
                        (voxel[axis] as f32 + 1.0).min(body.position[axis])
                    };
                    if !has_clamping
                        || (substep > 0.0 && clamped_candidate < clamped_position)
                        || (substep < 0.0 && clamped_candidate > clamped_position)
                    {
                        clamped_position = clamped_candidate;
                        contact = PhysicsContact { voxel, block_id };
                        has_clamping = true;
                    }
                }
            }
        }
        if has_clamping {
            moved_distance += clamped_position - body.position[axis];
            body.position[axis] = clamped_position;
            if let Some(list) = contact_list.as_mut() {
                list.push(contact);
            }
            state.stats_contacts += 1;
            return (moved_distance, true);
        }
        body.position[axis] = candidate_coordinate;
        moved_distance += substep;
        remaining_distance -= substep;
    }
    (moved_distance, false)
}

#[allow(clippy::too_many_arguments)]
fn physics_step_up(
    state: &mut PhysicsSharedState,
    mirror: &MirrorManager,
    tables: &BlockPhysicsTables,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    body: &mut PhysicsBody,
    axis: usize,
    delta: f32,
) -> bool {
    let initial_position = body.position;
    let mut elevated = body.position;
    elevated[1] += PHYSICS_STEP_UP_HEIGHT;
    if !physics_aabb_free(
        state,
        mirror,
        tables,
        pending_requests,
        pending_requests_count,
        body.size,
        elevated,
    ) {
        return false;
    }
    body.position = elevated;
    let (moved_distance, is_blocked) = physics_sweep_axis(
        state,
        mirror,
        tables,
        pending_requests,
        pending_requests_count,
        body,
        axis,
        delta,
        None,
    );
    if is_blocked || moved_distance.abs() < delta.abs() * 0.5 {
        body.position = initial_position;
        return false;
    }
    let (_, down_blocked) = physics_sweep_axis(
        state,
        mirror,
        tables,
        pending_requests,
        pending_requests_count,
        body,
        1,
        -PHYSICS_STEP_UP_HEIGHT,
        None,
    );
    if !down_blocked {
        body.position = initial_position;
        return false;
    }
    true
}

fn physics_aabb_free(
    state: &mut PhysicsSharedState,
    mirror: &MirrorManager,
    tables: &BlockPhysicsTables,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    size: [f32; 3],
    test_position: [f32; 3],
) -> bool {
    let (lower_bounds, upper_bounds) = physics_aabb_voxels(test_position, size);
    for x in lower_bounds[0]..=upper_bounds[0] {
        for y in lower_bounds[1]..=upper_bounds[1] {
            for z in lower_bounds[2]..=upper_bounds[2] {
                state.stats_voxels += 1;
                let (is_blocking, is_known, _) = physics_voxel_query(mirror, tables, [x, y, z]);
                if !is_known {
                    record_unknown(state, pending_requests, pending_requests_count, [x, y, z]);
                    return false;
                }
                if is_blocking {
                    return false;
                }
            }
        }
    }
    true
}

fn physics_support_probe(
    state: &mut PhysicsSharedState,
    mirror: &MirrorManager,
    tables: &BlockPhysicsTables,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    body: &PhysicsBody,
) -> bool {
    let mut probe_position = body.position;
    probe_position[1] -= PHYSICS_GROUND_EPSILON * 2.0;
    let (lower_bounds, upper_bounds) = physics_aabb_voxels(probe_position, body.size);
    for x in lower_bounds[0]..=upper_bounds[0] {
        for y in lower_bounds[1]..=upper_bounds[1] {
            for z in lower_bounds[2]..=upper_bounds[2] {
                state.stats_voxels += 1;
                let (is_blocking, is_known, _) = physics_voxel_query(mirror, tables, [x, y, z]);
                if !is_known {
                    record_unknown(state, pending_requests, pending_requests_count, [x, y, z]);
                    return false;
                }
                if is_blocking {
                    return true;
                }
            }
        }
    }
    false
}

fn physics_ground_probe(
    state: &mut PhysicsSharedState,
    mirror: &MirrorManager,
    tables: &BlockPhysicsTables,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    body: &PhysicsBody,
) -> bool {
    if body.velocity[1] > 0.0 {
        return physics_support_probe(
            state,
            mirror,
            tables,
            pending_requests,
            pending_requests_count,
            body,
        );
    }
    let epsilon = PHYSICS_GROUND_EPSILON;
    let min_x = body.position[0].floor() as i32;
    let min_z = body.position[2].floor() as i32;
    let max_x = (body.position[0] + body.size[0] - epsilon).floor() as i32;
    let max_z = (body.position[2] + body.size[2] - epsilon).floor() as i32;
    let chunk_y = floor_div_i32(body.position[1].floor() as i32, CHUNK_SIZE);
    let chunk_x0 = floor_div_i32(min_x, CHUNK_SIZE);
    let chunk_x1 = floor_div_i32(max_x, CHUNK_SIZE);
    let chunk_z0 = floor_div_i32(min_z, CHUNK_SIZE);
    let chunk_z1 = floor_div_i32(max_z, CHUNK_SIZE);

    if chunk_x0 != chunk_x1 || chunk_z0 != chunk_z1 {
        return physics_support_probe(
            state,
            mirror,
            tables,
            pending_requests,
            pending_requests_count,
            body,
        );
    }

    let mut topmost_height = (i32::MIN / 2) as f32;
    let mut is_usable = true;
    for x in min_x..=max_x {
        for z in min_z..=max_z {
            let local_x = (x - chunk_x0 * CHUNK_SIZE) as u32;
            let local_z = (z - chunk_z0 * CHUNK_SIZE) as u32;
            state.stats_voxels += 1;
            let Some(height) = mirror.height_get([chunk_x0, chunk_y, chunk_z0], local_x, local_z)
            else {
                is_usable = false;
                break;
            };
            if height == MIRROR_HEIGHT_EMPTY {
                is_usable = false;
                break;
            }
            let world_top = (chunk_y * CHUNK_SIZE + height as i32 + 1) as f32;
            topmost_height = topmost_height.max(world_top);
        }
        if !is_usable {
            break;
        }
    }

    if is_usable
        && body.position[1] + epsilon >= topmost_height
        && (body.position[1] - topmost_height).abs() <= epsilon * 2.0
    {
        return true;
    }
    physics_support_probe(
        state,
        mirror,
        tables,
        pending_requests,
        pending_requests_count,
        body,
    )
}

fn physics_voxel_query(
    mirror: &MirrorManager,
    tables: &BlockPhysicsTables,
    voxel_position: [i32; 3],
) -> (bool, bool, u16) {
    let (chunk_coordinate, local) = mirror_chunk_and_local(voxel_position);
    let Some(&page_index) = mirror.pages.get(&chunk_coordinate) else {
        return (false, false, 0);
    };
    let page = &mirror.pool[page_index];
    if page.state != MirrorPageState::Materialized {
        return (false, false, 0);
    }
    let index = mirror_index_from_local(local);
    let block_id = page.ids[index as usize];
    (tables.is_blocking(block_id as u32), true, block_id)
}

fn record_unknown(
    state: &mut PhysicsSharedState,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    voxel: [i32; 3],
) {
    let (chunk_coordinate, _) = mirror_chunk_and_local(voxel);
    state.unknown_hits += 1;
    request_chunk(pending_requests, pending_requests_count, chunk_coordinate);
}

fn request_chunk(
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    chunk_coordinate: ChunkCoordinate,
) {
    let mut guard = pending_requests.lock();
    if guard.insert(chunk_coordinate) {
        pending_requests_count.fetch_add(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_physics_aabb_and_raycast_hit() {
        let tables = BlockPhysicsTables {
            solid: vec![false, true],
            blocking: vec![false, true],
            hittable: vec![false, true],
            restitution: vec![0.0, 0.0],
        };
        let mut mirror = MirrorManager::new(2, 2);
        let page_index = mirror.acquire_page([0, 0, 0]).unwrap();
        mirror.fill_empty(page_index, &tables.solid);
        mirror.journal_apply([0, 0, 0], [5, 2, 0], 1, &tables.solid);

        let mirror_mutex = Mutex::new(mirror);
        let pending = Mutex::new(HashSet::new());
        let pending_count = AtomicI32::new(0);
        let hit = physics_raycast_with_mirror(
            &mirror_mutex,
            &tables,
            &pending,
            &pending_count,
            [0.5, 2.5, 0.5],
            [1.0, 0.0, 0.0],
            12.0,
        );
        assert_eq!(hit.result, PhysicsRayResult::Hit);
        assert_eq!(hit.voxel, [5, 2, 0]);
        assert_eq!(hit.normal, [-1, 0, 0]);
    }
}
