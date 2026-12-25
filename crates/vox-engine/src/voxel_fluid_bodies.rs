use std::collections::{HashMap, HashSet, VecDeque};

use crate::voxel_fluid::{
    FLUID_BOUNDARY_OCEAN, FLUID_MASS_UNIT, FluidChunkStorage, FluidManager, fluid_chunk_and_local,
    fluid_local_index,
};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};

pub const WATER_BODY_CONNECT_MIN_MASS: u16 = 64;

const CARDINAL_NEIGHBORS_6: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterBodyState {
    Sleeping,
    Reservoir,
    Active,
}

#[derive(Clone, Debug)]
pub struct WaterBody {
    pub id: u32,
    pub fluid_id: u8,
    pub state: WaterBodyState,
    pub total_volume: u64,
    pub surface_y: f32,
    pub bounds_min: [i32; 3],
    pub bounds_max: [i32; 3],
    pub is_open_ocean: bool,
    pub touches_unloaded_boundary: bool,
    pub layer_areas: Vec<(i32, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterBodyTopologyEvent {
    SolidPlaced { world_voxel: [i32; 3] },
    FluidTouched { body_a: u32, body_b: u32 },
}

pub struct WaterBodyRegistry {
    pub bodies: HashMap<u32, WaterBody>,
    next_body_id: u32,
    pending_events: VecDeque<WaterBodyTopologyEvent>,
}

impl Default for WaterBodyRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl WaterBodyRegistry {
    pub fn new() -> Self {
        Self {
            bodies: HashMap::new(),
            next_body_id: 1,
            pending_events: VecDeque::new(),
        }
    }

    pub fn allocate_body(&mut self, fluid_id: u8, is_open_ocean: bool) -> u32 {
        let id = self.next_body_id;
        self.next_body_id = self.next_body_id.wrapping_add(1).max(1);
        self.bodies.insert(
            id,
            WaterBody {
                id,
                fluid_id,
                state: WaterBodyState::Sleeping,
                total_volume: 0,
                surface_y: 0.0,
                bounds_min: [i32::MAX; 3],
                bounds_max: [i32::MIN; 3],
                is_open_ocean,
                touches_unloaded_boundary: false,
                layer_areas: Vec::new(),
            },
        );
        id
    }

    pub fn enqueue_event(&mut self, event: WaterBodyTopologyEvent) {
        self.pending_events.push_back(event);
    }

    pub fn union_bodies(&mut self, body_a: u32, body_b: u32) -> u32 {
        if body_a == body_b || body_a == 0 || body_b == 0 {
            return body_a.max(body_b);
        }
        let Some(vol_a) = self.bodies.get(&body_a).map(|b| b.total_volume) else {
            return body_b;
        };
        let Some(vol_b) = self.bodies.get(&body_b).map(|b| b.total_volume) else {
            return body_a;
        };
        let (keep_id, drop_id) = if vol_a >= vol_b {
            (body_a, body_b)
        } else {
            (body_b, body_a)
        };
        if let Some(dropped) = self.bodies.remove(&drop_id)
            && let Some(kept) = self.bodies.get_mut(&keep_id)
        {
            kept.total_volume = kept.total_volume.saturating_add(dropped.total_volume);
            kept.is_open_ocean |= dropped.is_open_ocean;
            kept.touches_unloaded_boundary |= dropped.touches_unloaded_boundary;
            for axis in 0..3 {
                kept.bounds_min[axis] = kept.bounds_min[axis].min(dropped.bounds_min[axis]);
                kept.bounds_max[axis] = kept.bounds_max[axis].max(dropped.bounds_max[axis]);
            }
        }
        keep_id
    }

    pub fn remap_body_id_in_pages(manager: &mut FluidManager, old_id: u32, new_id: u32) {
        if old_id == new_id || old_id == 0 || new_id == 0 {
            return;
        }
        for page in &mut manager.pages {
            for entry in &mut page.local_to_global_body {
                if *entry == old_id {
                    *entry = new_id;
                }
            }
        }
    }

    pub fn label_chunk_and_merge(&mut self, manager: &mut FluidManager, coord: ChunkCoordinate) {
        let _zone = vox_tracy::zone_span("fluid_body_topology");
        let Some(FluidChunkStorage::Dense(page_index)) = manager.chunks.get(&coord).copied() else {
            return;
        };
        let origin = [
            coord[0] * CHUNK_SIZE,
            coord[1] * CHUNK_SIZE,
            coord[2] * CHUNK_SIZE,
        ];
        let mut queue = VecDeque::new();
        let mut visited = vec![false; (CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE) as usize];
        let mut merges: Vec<(u32, u32)> = Vec::new();

        for x in 0..CHUNK_SIZE as usize {
            for y in 0..CHUNK_SIZE as usize {
                for z in 0..CHUNK_SIZE as usize {
                    let idx = fluid_local_index(x, y, z);
                    if visited[idx] {
                        continue;
                    }
                    let mass = manager.pages[page_index].mass[idx];
                    let fluid_id = manager.pages[page_index].fluid_id[idx];
                    if fluid_id == 0 || mass < WATER_BODY_CONNECT_MIN_MASS {
                        continue;
                    }
                    let existing_global = manager.pages[page_index].global_body_of(idx);
                    if existing_global != 0 && self.bodies.contains_key(&existing_global) {
                        visited[idx] = true;
                        continue;
                    }
                    let global_id = self.allocate_body(fluid_id, false);
                    let local_id = manager.pages[page_index].intern_body_id(global_id);
                    let mut total_vol = 0u64;
                    let mut is_open = false;

                    visited[idx] = true;
                    queue.push_back((x, y, z));
                    while let Some((cx, cy, cz)) = queue.pop_front() {
                        let cidx = fluid_local_index(cx, cy, cz);
                        manager.pages[page_index].local_body_id[cidx] = local_id;
                        total_vol += manager.pages[page_index].mass[cidx] as u64;
                        if (manager.pages[page_index].boundary_flags[cidx] & FLUID_BOUNDARY_OCEAN)
                            != 0
                        {
                            is_open = true;
                        }
                        for offset in CARDINAL_NEIGHBORS_6 {
                            let nx = cx as i32 + offset[0];
                            let ny = cy as i32 + offset[1];
                            let nz = cz as i32 + offset[2];
                            if nx < 0
                                || ny < 0
                                || nz < 0
                                || nx >= CHUNK_SIZE
                                || ny >= CHUNK_SIZE
                                || nz >= CHUNK_SIZE
                            {
                                let nb_world = [origin[0] + nx, origin[1] + ny, origin[2] + nz];
                                let nb_sample = manager.fluid_sample_at(nb_world);
                                if nb_sample.fluid_id == fluid_id
                                    && nb_sample.mass >= WATER_BODY_CONNECT_MIN_MASS
                                    && nb_sample.body_id != 0
                                    && nb_sample.body_id != global_id
                                {
                                    merges.push((global_id, nb_sample.body_id));
                                }
                                continue;
                            }
                            let nidx = fluid_local_index(nx as usize, ny as usize, nz as usize);
                            if visited[nidx]
                                || manager.pages[page_index].fluid_id[nidx] != fluid_id
                                || manager.pages[page_index].mass[nidx]
                                    < WATER_BODY_CONNECT_MIN_MASS
                            {
                                continue;
                            }
                            visited[nidx] = true;
                            queue.push_back((nx as usize, ny as usize, nz as usize));
                        }
                    }

                    if let Some(body) = self.bodies.get_mut(&global_id) {
                        body.total_volume = total_vol;
                        body.is_open_ocean = is_open;
                        body.bounds_min = origin;
                        body.bounds_max = [
                            origin[0] + CHUNK_SIZE - 1,
                            origin[1] + CHUNK_SIZE - 1,
                            origin[2] + CHUNK_SIZE - 1,
                        ];
                    }
                }
            }
        }

        for (body_a, body_b) in merges {
            let kept = self.union_bodies(body_a, body_b);
            let dropped = if kept == body_a { body_b } else { body_a };
            Self::remap_body_id_in_pages(manager, dropped, kept);
        }
    }

    pub fn process_topology_events<F>(&mut self, manager: &mut FluidManager, is_solid: F) -> usize
    where
        F: Fn([i32; 3]) -> bool,
    {
        let _zone = vox_tracy::zone_span("fluid_body_topology");
        let mut splits = 0usize;
        while let Some(event) = self.pending_events.pop_front() {
            match event {
                WaterBodyTopologyEvent::FluidTouched { body_a, body_b } => {
                    let kept = self.union_bodies(body_a, body_b);
                    let dropped = if kept == body_a { body_b } else { body_a };
                    Self::remap_body_id_in_pages(manager, dropped, kept);
                }
                WaterBodyTopologyEvent::SolidPlaced { world_voxel } => {
                    let mut neighbors = Vec::new();
                    for offset in CARDINAL_NEIGHBORS_6 {
                        let neighbor = [
                            world_voxel[0] + offset[0],
                            world_voxel[1] + offset[1],
                            world_voxel[2] + offset[2],
                        ];
                        let sample = manager.fluid_sample_at(neighbor);
                        if sample.fluid_id != 0
                            && sample.mass >= WATER_BODY_CONNECT_MIN_MASS
                            && sample.body_id != 0
                        {
                            neighbors.push((neighbor, sample.body_id, sample.fluid_id));
                        }
                    }
                    if neighbors.len() < 2 {
                        continue;
                    }
                    let (seed_a, body_id, fluid_id) = neighbors[0];
                    for &(seed_b, other_id, _) in &neighbors[1..] {
                        if other_id != body_id {
                            continue;
                        }
                        if self.try_interleaved_bfs_split(
                            manager,
                            seed_a,
                            seed_b,
                            body_id,
                            fluid_id,
                            &is_solid,
                        ) {
                            splits += 1;
                        }
                    }
                }
            }
        }
        splits
    }

    pub fn enter_reservoir_mode(&mut self, body_id: u32, layer_areas: Vec<(i32, u32)>) {
        if let Some(body) = self.bodies.get_mut(&body_id) {
            body.layer_areas = layer_areas;
            body.state = WaterBodyState::Reservoir;
            body.surface_y = compute_reservoir_surface_y(&body.layer_areas, body.total_volume);
        }
    }

    pub fn step_reservoir_orifice(
        &mut self,
        body_id: u32,
        orifice_y: f32,
        orifice_area: f32,
    ) -> u64 {
        let Some(body) = self.bodies.get_mut(&body_id) else {
            return 0;
        };
        if body.state != WaterBodyState::Reservoir || body.total_volume == 0 {
            return 0;
        }
        let head = (body.surface_y - orifice_y).max(0.0);
        if head <= 0.0 {
            return 0;
        }
        let discharge = (orifice_area * (2.0 * 9.81 * head).sqrt() * 256.0) as u64;
        let outflow = discharge.max(1).min(body.total_volume);
        body.total_volume -= outflow;
        body.surface_y = compute_reservoir_surface_y(&body.layer_areas, body.total_volume);
        outflow
    }

    pub fn exit_reservoir_mode(&mut self, body_id: u32) {
        if let Some(body) = self.bodies.get_mut(&body_id) {
            body.state = WaterBodyState::Active;
        }
    }

    fn try_interleaved_bfs_split<F>(
        &mut self,
        manager: &mut FluidManager,
        seed_a: [i32; 3],
        seed_b: [i32; 3],
        body_id: u32,
        fluid_id: u8,
        is_solid: &F,
    ) -> bool
    where
        F: Fn([i32; 3]) -> bool,
    {
        let mut qa = VecDeque::from([seed_a]);
        let mut qb = VecDeque::from([seed_b]);
        let mut va = HashSet::from([seed_a]);
        let mut vb = HashSet::from([seed_b]);
        let mut vol_a = manager.fluid_sample_at(seed_a).mass as u64;
        let mut vol_b = manager.fluid_sample_at(seed_b).mass as u64;

        while !qa.is_empty() && !qb.is_empty() {
            if let Some(a) = qa.pop_front() {
                for offset in CARDINAL_NEIGHBORS_6 {
                    let n = [a[0] + offset[0], a[1] + offset[1], a[2] + offset[2]];
                    if vb.contains(&n) {
                        return false;
                    }
                    if va.contains(&n) || is_solid(n) {
                        continue;
                    }
                    let s = manager.fluid_sample_at(n);
                    if s.fluid_id == fluid_id
                        && s.mass >= WATER_BODY_CONNECT_MIN_MASS
                        && s.body_id == body_id
                    {
                        va.insert(n);
                        vol_a += s.mass as u64;
                        qa.push_back(n);
                    }
                }
            }
            if let Some(b) = qb.pop_front() {
                for offset in CARDINAL_NEIGHBORS_6 {
                    let n = [b[0] + offset[0], b[1] + offset[1], b[2] + offset[2]];
                    if va.contains(&n) {
                        return false;
                    }
                    if vb.contains(&n) || is_solid(n) {
                        continue;
                    }
                    let s = manager.fluid_sample_at(n);
                    if s.fluid_id == fluid_id
                        && s.mass >= WATER_BODY_CONNECT_MIN_MASS
                        && s.body_id == body_id
                    {
                        vb.insert(n);
                        vol_b += s.mass as u64;
                        qb.push_back(n);
                    }
                }
            }
        }

        let (smaller_cells, smaller_vol) = if qa.is_empty() && !qb.is_empty() {
            (va, vol_a)
        } else if qb.is_empty() && !qa.is_empty() {
            (vb, vol_b)
        } else if va.len() <= vb.len() {
            (va, vol_a)
        } else {
            (vb, vol_b)
        };

        let new_id = self.allocate_body(fluid_id, false);
        for cell in smaller_cells {
            let (coord, local) = fluid_chunk_and_local(cell);
            if let Some(FluidChunkStorage::Dense(page_index)) = manager.chunks.get(&coord).copied()
            {
                let page = &mut manager.pages[page_index];
                let local_id = page.intern_body_id(new_id);
                let idx = fluid_local_index(local[0], local[1], local[2]);
                page.local_body_id[idx] = local_id;
            }
        }
        if let Some(orig) = self.bodies.get_mut(&body_id) {
            orig.total_volume = orig.total_volume.saturating_sub(smaller_vol);
        }
        if let Some(created) = self.bodies.get_mut(&new_id) {
            created.total_volume = smaller_vol;
            created.is_open_ocean = false;
        }
        true
    }
}

fn compute_reservoir_surface_y(layer_areas: &[(i32, u32)], total_volume: u64) -> f32 {
    if layer_areas.is_empty() {
        return 0.0;
    }
    let mut remaining = total_volume as f32 / FLUID_MASS_UNIT as f32;
    for &(y, area) in layer_areas {
        let cap = area.max(1) as f32;
        if remaining <= cap {
            return y as f32 + remaining / cap;
        }
        remaining -= cap;
    }
    layer_areas.last().map(|&(y, _)| y as f32 + 1.0).unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaved_bfs_split_preserves_volume_and_larger_id() {
        let mut manager = FluidManager::new(4, 4096);
        let mut registry = WaterBodyRegistry::new();
        for x in 0..8 {
            for z in 0..3 {
                manager.add_mass([x, 1, z], 1, FLUID_MASS_UNIT as i32);
            }
        }
        registry.label_chunk_and_merge(&mut manager, [0, 0, 0]);
        assert_eq!(registry.bodies.len(), 1);
        let ocean_id = *registry.bodies.keys().next().unwrap();
        let initial_volume = registry.bodies[&ocean_id].total_volume;

        for z in 0..3 {
            manager.displace_solid_bfs([2, 1, z], |p| p[0] == 2 && p[1] == 1);
        }
        registry.enqueue_event(WaterBodyTopologyEvent::SolidPlaced {
            world_voxel: [2, 1, 1],
        });
        let splits = registry.process_topology_events(&mut manager, |p| p[0] == 2 && p[1] == 1);
        assert!(splits >= 1);
        assert!(registry.bodies.len() >= 2);
        let total_after: u64 = registry.bodies.values().map(|b| b.total_volume).sum();
        assert_eq!(total_after, initial_volume);
    }

    #[test]
    fn reservoir_mode_conserves_volume() {
        let mut registry = WaterBodyRegistry::new();
        let body_id = registry.allocate_body(1, false);
        let initial = 300 * FLUID_MASS_UNIT as u64;
        registry.bodies.get_mut(&body_id).unwrap().total_volume = initial;
        registry.enter_reservoir_mode(body_id, vec![(0, 100), (1, 100), (2, 100)]);
        let outflow = registry.step_reservoir_orifice(body_id, 1.0, 1.0);
        assert!(outflow > 0);
        assert_eq!(
            registry.bodies[&body_id].total_volume + outflow,
            initial
        );
        registry.exit_reservoir_mode(body_id);
        assert_eq!(registry.bodies[&body_id].state, WaterBodyState::Active);
    }
}
