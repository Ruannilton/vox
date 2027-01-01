use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use bytemuck::{Pod, Zeroable};

use crate::voxel_water_settlement::SETTLED_LEVELS_PER_VOXEL;

pub(crate) const RIVER_FALL_BLOCK_SIDE: i32 = 4;
pub(crate) const RIVER_FALL_FILM_LEVELS: i32 = SETTLED_LEVELS_PER_VOXEL / 8;
const LEVEL_GRID_SIDE: i32 = RIVER_FALL_BLOCK_SIDE + 2;
const PACKED_LEVEL_WORDS: usize = (LEVEL_GRID_SIDE * LEVEL_GRID_SIDE / 2) as usize;
const FLOW_OFFSETS: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub(crate) struct RiverFallBlock {
    pub(crate) world_x: i32,
    pub(crate) world_z: i32,
    // bit n = coluna x | z << 2 do bloco tem água escorrendo
    pub(crate) film_mask: u32,
    // bits 2n..2n+2 = direção da coluna n (0 = +x, 1 = -x, 2 = +z, 3 = -z)
    flow_directions: u32,
    // dois níveis de 16 bits por palavra, em 1/64 de voxel (0 = sem água), na grade 6x6 com uma coluna de borda
    packed_levels: [u32; PACKED_LEVEL_WORDS],
}

const _: () = assert!(std::mem::size_of::<RiverFallBlock>() == 88);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RiverFall {
    pub(crate) block: RiverFallBlock,
    pub(crate) source_voxel: [i32; 3],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Spillway {
    pub(crate) column: u32,
    pub(crate) source: u32,
    pub(crate) basin: u32,
}

pub(crate) struct FlowField<'field> {
    pub(crate) origin: [i32; 2],
    pub(crate) width: usize,
    pub(crate) terrain_tops: &'field [i32],
    pub(crate) surface_levels: &'field [i32],
    pub(crate) is_channel: &'field [bool],
    pub(crate) basin_of: &'field [u32],
}

struct FloodedColumns {
    visit_order: Vec<u32>,
    spillway_of: HashMap<u32, Spillway>,
}

impl RiverFallBlock {
    pub(crate) fn film_voxels(&self) -> impl Iterator<Item = (u32, [i32; 3])> + use<> {
        let block = *self;
        (0..(RIVER_FALL_BLOCK_SIDE * RIVER_FALL_BLOCK_SIDE) as u32)
            .filter(move |cell| (block.film_mask >> cell) & 1 != 0)
            .map(move |cell| {
                let local_x = cell as i32 % RIVER_FALL_BLOCK_SIDE;
                let local_z = cell as i32 / RIVER_FALL_BLOCK_SIDE;
                let world_y = surface_voxel_y(block.level_at(local_x, local_z));
                (
                    cell,
                    [block.world_x + local_x, world_y, block.world_z + local_z],
                )
            })
    }

    fn level_at(&self, local_x: i32, local_z: i32) -> i32 {
        let index = level_index(local_x, local_z);
        ((self.packed_levels[index / 2] >> (index % 2 * 16)) & 0xFFFF) as i32
    }

    fn set_level(&mut self, local_x: i32, local_z: i32, level: i32) {
        let index = level_index(local_x, local_z);
        self.packed_levels[index / 2] |= (level.clamp(0, 0xFFFF) as u32) << (index % 2 * 16);
    }
}

impl FlowField<'_> {
    fn neighbor(&self, column: u32, direction: usize) -> Option<u32> {
        let [offset_x, offset_z] = FLOW_OFFSETS[direction];
        self.column_index(
            column as i32 % self.width as i32 + offset_x,
            column as i32 / self.width as i32 + offset_z,
        )
    }

    fn column_index(&self, column_x: i32, column_z: i32) -> Option<u32> {
        let width = self.width as i32;
        let depth = (self.terrain_tops.len() / self.width) as i32;
        ((0..width).contains(&column_x) && (0..depth).contains(&column_z))
            .then(|| (column_x + column_z * width) as u32)
    }

    fn is_dry_channel(&self, column: u32) -> bool {
        self.is_channel[column as usize] && self.surface_levels[column as usize] == 0
    }

    fn flood(&self, spillways: &[Spillway]) -> FloodedColumns {
        let mut flooded = FloodedColumns {
            visit_order: Vec::new(),
            spillway_of: HashMap::new(),
        };
        for &spillway in spillways {
            if self.is_dry_channel(spillway.column) {
                flooded.visit(spillway.column, spillway);
            }
        }
        let mut cursor = 0;
        while cursor < flooded.visit_order.len() {
            let column = flooded.visit_order[cursor];
            let spillway = flooded.spillway_of[&column];
            cursor += 1;
            for direction in 0..FLOW_OFFSETS.len() {
                if let Some(neighbor) = self.neighbor(column, direction)
                    && self.is_dry_channel(neighbor)
                    && self.terrain_tops[neighbor as usize] <= self.terrain_tops[column as usize]
                {
                    flooded.visit(neighbor, spillway);
                }
            }
        }
        flooded
    }

    fn flow_directions(&self, flooded: &FloodedColumns) -> BTreeMap<u32, u32> {
        let fed_by_other_water = self.columns_fed_by_other_water(flooded);
        let mut directions = BTreeMap::new();
        self.trace_back_from(flooded, &mut directions, |column, neighbor| {
            self.surface_levels[neighbor as usize] < self.ground_level(column)
        });
        self.trace_back_from(flooded, &mut directions, |column, neighbor| {
            self.surface_levels[neighbor as usize] == self.ground_level(column)
                && (self.basin_of[neighbor as usize] != flooded.spillway_of[&column].basin
                    || fed_by_other_water.contains(&column))
        });
        directions
    }

    fn columns_fed_by_other_water(&self, flooded: &FloodedColumns) -> HashSet<u32> {
        let mut fed = HashSet::new();
        let mut pending = flooded.visit_order.clone();
        while let Some(column) = pending.pop() {
            let top = self.terrain_tops[column as usize];
            let basin = flooded.spillway_of[&column].basin;
            for direction in 0..FLOW_OFFSETS.len() {
                let Some(neighbor) = self.neighbor(column, direction) else {
                    continue;
                };
                let Some(neighbor_spillway) = flooded.spillway_of.get(&neighbor) else {
                    continue;
                };
                let neighbor_top = self.terrain_tops[neighbor as usize];
                let is_fed = neighbor_top < top
                    || (neighbor_top == top
                        && (fed.contains(&column) || neighbor_spillway.basin != basin));
                if is_fed && fed.insert(neighbor) {
                    pending.push(neighbor);
                }
            }
        }
        fed
    }

    fn trace_back_from(
        &self,
        flooded: &FloodedColumns,
        directions: &mut BTreeMap<u32, u32>,
        receives_water: impl Fn(u32, u32) -> bool,
    ) {
        let mut pending = VecDeque::new();
        for &column in &flooded.visit_order {
            if directions.contains_key(&column) {
                continue;
            }
            let outlet = (0..FLOW_OFFSETS.len()).find(|&direction| {
                self.neighbor(column, direction).is_some_and(|neighbor| {
                    self.surface_levels[neighbor as usize] > 0 && receives_water(column, neighbor)
                })
            });
            if let Some(direction) = outlet {
                directions.insert(column, direction as u32);
                pending.push_back(column);
            }
        }
        while let Some(column) = pending.pop_front() {
            for direction in 0..FLOW_OFFSETS.len() {
                if let Some(neighbor) = self.neighbor(column, direction)
                    && flooded.spillway_of.contains_key(&neighbor)
                    && !directions.contains_key(&neighbor)
                    && self.terrain_tops[neighbor as usize] >= self.terrain_tops[column as usize]
                {
                    directions.insert(neighbor, direction as u32 ^ 1);
                    pending.push_back(neighbor);
                }
            }
        }
    }

    fn ground_level(&self, column: u32) -> i32 {
        (self.terrain_tops[column as usize] + 1) * SETTLED_LEVELS_PER_VOXEL
    }

    fn visible_level(&self, column: u32, directions: &BTreeMap<u32, u32>) -> i32 {
        if directions.contains_key(&column) {
            self.ground_level(column) + RIVER_FALL_FILM_LEVELS
        } else {
            self.surface_levels[column as usize]
        }
    }

    fn empty_block(
        &self,
        block_x: i32,
        block_z: i32,
        directions: &BTreeMap<u32, u32>,
    ) -> RiverFallBlock {
        let mut block = RiverFallBlock {
            world_x: self.origin[0] + block_x * RIVER_FALL_BLOCK_SIDE,
            world_z: self.origin[1] + block_z * RIVER_FALL_BLOCK_SIDE,
            ..RiverFallBlock::default()
        };
        for local_z in -1..=RIVER_FALL_BLOCK_SIDE {
            for local_x in -1..=RIVER_FALL_BLOCK_SIDE {
                let level = self
                    .column_index(
                        block_x * RIVER_FALL_BLOCK_SIDE + local_x,
                        block_z * RIVER_FALL_BLOCK_SIDE + local_z,
                    )
                    .map_or(0, |column| self.visible_level(column, directions));
                block.set_level(local_x, local_z, level);
            }
        }
        block
    }

    fn source_voxel(&self, source: u32) -> [i32; 3] {
        let source = source as usize;
        [
            self.origin[0] + (source % self.width) as i32,
            surface_voxel_y(self.surface_levels[source]),
            self.origin[1] + (source / self.width) as i32,
        ]
    }
}

impl FloodedColumns {
    fn visit(&mut self, column: u32, spillway: Spillway) {
        if let std::collections::hash_map::Entry::Vacant(entry) = self.spillway_of.entry(column) {
            entry.insert(spillway);
            self.visit_order.push(column);
        }
    }
}

pub(crate) fn find_river_falls(field: &FlowField, spillways: &[Spillway]) -> Vec<RiverFall> {
    let _zone = vox_tracy::zone_span("river_falls");
    let flooded = field.flood(spillways);
    let directions = field.flow_directions(&flooded);
    let mut falls: BTreeMap<(i32, i32, u32), RiverFall> = BTreeMap::new();
    for (&column, &direction) in &directions {
        let spillway = flooded.spillway_of[&column];
        let column_x = column as i32 % field.width as i32;
        let column_z = column as i32 / field.width as i32;
        let block_x = column_x / RIVER_FALL_BLOCK_SIDE;
        let block_z = column_z / RIVER_FALL_BLOCK_SIDE;
        let fall = falls
            .entry((block_z, block_x, spillway.basin))
            .or_insert_with(|| RiverFall {
                block: field.empty_block(block_x, block_z, &directions),
                source_voxel: field.source_voxel(spillway.source),
            });
        let cell = column_x % RIVER_FALL_BLOCK_SIDE
            + column_z % RIVER_FALL_BLOCK_SIDE * RIVER_FALL_BLOCK_SIDE;
        fall.block.film_mask |= 1 << cell;
        fall.block.flow_directions |= direction << (cell * 2);
    }
    falls.into_values().collect()
}

pub(crate) fn has_film_at(sorted_falls: &[RiverFall], world_x: i32, world_z: i32) -> bool {
    let block_x = world_x.div_euclid(RIVER_FALL_BLOCK_SIDE) * RIVER_FALL_BLOCK_SIDE;
    let block_z = world_z.div_euclid(RIVER_FALL_BLOCK_SIDE) * RIVER_FALL_BLOCK_SIDE;
    let cell = world_x - block_x + (world_z - block_z) * RIVER_FALL_BLOCK_SIDE;
    let position_of = |fall: &RiverFall| (fall.block.world_z, fall.block.world_x);
    let first = sorted_falls.partition_point(|fall| position_of(fall) < (block_z, block_x));
    sorted_falls[first..]
        .iter()
        .take_while(|fall| position_of(fall) == (block_z, block_x))
        .any(|fall| (fall.block.film_mask >> cell) & 1 != 0)
}

fn level_index(local_x: i32, local_z: i32) -> usize {
    (local_x + 1 + (local_z + 1) * LEVEL_GRID_SIDE) as usize
}

fn surface_voxel_y(level: i32) -> i32 {
    (level - 1).div_euclid(SETTLED_LEVELS_PER_VOXEL)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 12;
    const DEPTH: usize = 8;

    struct TestValley {
        terrain_tops: Vec<i32>,
        surface_levels: Vec<i32>,
        is_channel: Vec<bool>,
        basin_of: Vec<u32>,
    }

    impl TestValley {
        fn stepped() -> Self {
            let profile = [30, 17, 17, 20, 20, 16, 16, 9, 9, 9, 30, 30];
            let mut valley = Self {
                terrain_tops: vec![30; WIDTH * DEPTH],
                surface_levels: vec![0; WIDTH * DEPTH],
                is_channel: vec![false; WIDTH * DEPTH],
                basin_of: vec![0; WIDTH * DEPTH],
            };
            for column_z in 2..6 {
                for (column_x, top) in profile.into_iter().enumerate() {
                    let column = column_x + column_z * WIDTH;
                    valley.terrain_tops[column] = top;
                    valley.is_channel[column] = top < 30;
                    valley.basin_of[column] = u32::from(top == 9);
                    valley.surface_levels[column] = match top {
                        17 => 21 * SETTLED_LEVELS_PER_VOXEL,
                        9 => 12 * SETTLED_LEVELS_PER_VOXEL,
                        _ => 0,
                    };
                }
            }
            valley
        }

        fn field(&self) -> FlowField<'_> {
            FlowField {
                origin: [-512, 512],
                width: WIDTH,
                terrain_tops: &self.terrain_tops,
                surface_levels: &self.surface_levels,
                is_channel: &self.is_channel,
                basin_of: &self.basin_of,
            }
        }
    }

    fn sill_spillways() -> Vec<Spillway> {
        (2..6)
            .map(|column_z| Spillway {
                column: 3 + column_z * WIDTH as u32,
                source: 2 + column_z * WIDTH as u32,
                basin: 0,
            })
            .collect()
    }

    #[test]
    fn river_falls_connect_an_overflowing_pool_to_the_lower_water() {
        let valley = TestValley::stepped();
        let falls = find_river_falls(&valley.field(), &sill_spillways());
        let film: u32 = falls
            .iter()
            .map(|fall| fall.block.film_mask.count_ones())
            .sum();
        assert_eq!(film, 4 * 4);
        for world_z in 514..518 {
            for world_x in [-509, -508, -507, -506] {
                assert!(has_film_at(&falls, world_x, world_z));
            }
            assert!(!has_film_at(&falls, -510, world_z));
            assert!(!has_film_at(&falls, -505, world_z));
        }
        assert!(
            falls
                .iter()
                .all(|fall| { fall.source_voxel[0] == -510 && fall.source_voxel[1] == 20 })
        );
    }

    #[test]
    fn river_falls_store_the_water_around_each_block() {
        let valley = TestValley::stepped();
        let falls = find_river_falls(&valley.field(), &sill_spillways());
        let fall = falls
            .iter()
            .find(|fall| (fall.block.world_x, fall.block.world_z) == (-508, 512))
            .unwrap();
        let film_level = |top: i32| (top + 1) * SETTLED_LEVELS_PER_VOXEL + RIVER_FALL_FILM_LEVELS;
        assert_eq!(fall.block.level_at(-1, 2), film_level(20));
        assert_eq!(fall.block.level_at(0, 2), film_level(20));
        assert_eq!(fall.block.level_at(1, 2), film_level(16));
        assert_eq!(fall.block.level_at(3, 2), 12 * SETTLED_LEVELS_PER_VOXEL);
        assert_eq!(fall.block.level_at(0, 0), 0);
        let film: Vec<[i32; 3]> = fall
            .block
            .film_voxels()
            .map(|(_, film_voxel)| film_voxel)
            .collect();
        assert!(film.contains(&[-508, 21, 514]) && film.contains(&[-507, 17, 515]));
        assert_eq!(fall.block.flow_directions, 0);
    }

    #[test]
    fn river_falls_ignore_a_sill_without_lower_water() {
        let mut valley = TestValley::stepped();
        for level in &mut valley.surface_levels {
            if *level == 12 * SETTLED_LEVELS_PER_VOXEL {
                *level = 0;
            }
        }
        assert!(find_river_falls(&valley.field(), &sill_spillways()).is_empty());
        assert!(find_river_falls(&TestValley::stepped().field(), &[]).is_empty());
    }

    #[test]
    fn river_falls_cover_a_flat_sill_between_two_level_pools() {
        let mut valley = TestValley::stepped();
        for column in 0..WIDTH * DEPTH {
            if valley.is_channel[column] && valley.surface_levels[column] == 0 {
                valley.terrain_tops[column] = 20;
            } else if valley.basin_of[column] == 1 {
                valley.surface_levels[column] = 21 * SETTLED_LEVELS_PER_VOXEL;
            }
        }
        let falls = find_river_falls(&valley.field(), &sill_spillways());
        assert!(has_film_at(&falls, -509, 514) && has_film_at(&falls, -506, 514));
        valley.basin_of.fill(0);
        assert!(find_river_falls(&valley.field(), &sill_spillways()).is_empty());
    }

    #[test]
    fn river_falls_reach_a_pool_through_its_own_flooded_rim() {
        let mut valley = TestValley::stepped();
        for column in 0..WIDTH * DEPTH {
            if valley.basin_of[column] == 1 {
                valley.surface_levels[column] = 17 * SETTLED_LEVELS_PER_VOXEL;
            }
        }
        let mut spillways = sill_spillways();
        spillways.extend((2..6).map(|column_z| Spillway {
            column: 6 + column_z * WIDTH as u32,
            source: 7 + column_z * WIDTH as u32,
            basin: 1,
        }));
        let falls = find_river_falls(&valley.field(), &spillways);
        assert!(has_film_at(&falls, -509, 514) && has_film_at(&falls, -506, 514));
    }

    #[test]
    fn river_falls_never_climb_or_leave_the_channel() {
        let mut valley = TestValley::stepped();
        let raised = 4 + 3 * WIDTH;
        let bank = 5 + 4 * WIDTH;
        valley.terrain_tops[raised] = 22;
        valley.is_channel[bank] = false;
        let falls = find_river_falls(&valley.field(), &sill_spillways());
        assert!(!has_film_at(&falls, -512 + 4, 512 + 3));
        assert!(!has_film_at(&falls, -512 + 5, 512 + 4));
        assert!(has_film_at(&falls, -512 + 3, 512 + 3));
    }
}
