use std::collections::HashMap;
use std::sync::Arc;

use bevy_ecs::prelude::Resource;
use serde_json::Value;

use crate::voxel_assets::VoxelAssets;
use crate::voxel_mirror::MirrorManager;

pub const DEFAULT_BLAST_RESISTANCE: f32 = 1.0;
const MAX_CONDITION_RADIUS: i32 = 8;
const MAX_CLEARANCE_VOLUME: u64 = 4_096;
const MAX_SKY_CHECK_HEIGHT: i32 = 128;

#[derive(Clone, Debug, PartialEq)]
pub enum WorldCondition {
    Always,
    All(Vec<WorldCondition>),
    Any(Vec<WorldCondition>),
    Not(Box<WorldCondition>),
    BlockAtOffset {
        offset: [i32; 3],
        block_id: Option<u32>,
        tag_hash: Option<u64>,
    },
    IsSolidAtOffset {
        offset: [i32; 3],
        expected: bool,
    },
    HasSkyAccess {
        max_check_height: i32,
    },
    NeighborCount {
        radius: i32,
        tag_hash: u64,
        min: u32,
        max: u32,
    },
    ClearanceBox {
        min: [i32; 3],
        max: [i32; 3],
        replaceable_tag_hash: u64,
    },
    AltitudeRange {
        min_y: i32,
        max_y: i32,
    },
    TimeOfDay {
        from: f32,
        to: f32,
    },
    PlayerBuilt {
        offset: [i32; 3],
        expected: bool,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SupportLostAction {
    #[default]
    Break,
    Replace(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExplosivePreset {
    pub power: f32,
    pub radius: f32,
    pub fuse_ticks: u32,
    pub chain_delay_ticks: u32,
    pub knockback_impulse: f32,
    pub entity_damage: f32,
    pub fire_chance: f32,
    pub trigger_on_broken: bool,
}

impl Default for ExplosivePreset {
    fn default() -> Self {
        Self {
            power: 4.0,
            radius: 4.0,
            fuse_ticks: 0,
            chain_delay_ticks: 15,
            knockback_impulse: 12.0,
            entity_damage: 20.0,
            fire_chance: 0.0,
            trigger_on_broken: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CompiledBlockRules {
    pub blast_resistance: f32,
    pub placement_condition_id: Option<u32>,
    pub support_condition_id: Option<u32>,
    pub support_lost_action: SupportLostAction,
    pub explosive: Option<ExplosivePreset>,
    pub random_tickers: Vec<Value>,
}

impl Default for CompiledBlockRules {
    fn default() -> Self {
        Self {
            blast_resistance: DEFAULT_BLAST_RESISTANCE,
            placement_condition_id: None,
            support_condition_id: None,
            support_lost_action: SupportLostAction::Break,
            explosive: None,
            random_tickers: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct CompiledConditionData {
    conditions: Vec<WorldCondition>,
    block_rules_by_id: Vec<Option<CompiledBlockRules>>,
    has_support_rules: bool,
}

#[derive(Resource, Clone, Debug, Default)]
pub struct WorldConditionCatalog {
    data: Arc<CompiledConditionData>,
    current_day_fraction: f32,
    provenance_snapshot:
        Option<Arc<parking_lot::RwLock<crate::block_provenance::BlockProvenanceSnapshot>>>,
}

impl WorldConditionCatalog {
    pub fn from_assets(assets: &VoxelAssets) -> Self {
        let mut catalog = Self::default();
        Arc::make_mut(&mut catalog.data)
            .block_rules_by_id
            .resize(assets.registry.len().max(1), None);

        let mut block_names = HashMap::with_capacity(assets.block_names.len());
        for (index, name) in assets.block_names.iter().enumerate() {
            block_names.insert(name.clone(), index as u32);
        }

        for rule_entry in &assets.block_rules {
            let Some(&block_id) = block_names.get(&rule_entry.block_name) else {
                continue;
            };
            let Ok(root) = serde_json::from_str::<Value>(&rule_entry.json_source) else {
                continue;
            };
            let Some(obj) = root.as_object() else {
                continue;
            };
            let mut compiled = CompiledBlockRules::default();
            if let Some(resistance) = obj.get("blast_resistance").and_then(Value::as_f64) {
                compiled.blast_resistance = (resistance as f32).max(0.0);
            }
            if let Some(placement_val) = obj.get("placement_rules")
                && let Some(cond) = parse_world_condition_json(placement_val, &block_names)
            {
                compiled.placement_condition_id = Some(catalog.register_condition(cond));
            }
            if let Some(support_obj) = obj.get("support_rules").and_then(Value::as_object) {
                if let Some(cond_val) = support_obj.get("condition")
                    && let Some(cond) = parse_world_condition_json(cond_val, &block_names)
                {
                    compiled.support_condition_id = Some(catalog.register_condition(cond));
                    Arc::make_mut(&mut catalog.data).has_support_rules = true;
                }
                if let Some(action_str) = support_obj.get("on_lost").and_then(Value::as_str) {
                    if action_str == "break" {
                        compiled.support_lost_action = SupportLostAction::Break;
                    } else if let Some(replace_name) =
                        support_obj.get("replace_block").and_then(Value::as_str)
                        && let Some(&replace_id) = block_names.get(replace_name)
                    {
                        compiled.support_lost_action = SupportLostAction::Replace(replace_id);
                    }
                }
            }
            if let Some(exp_obj) = obj.get("explosive").and_then(Value::as_object) {
                compiled.explosive = Some(ExplosivePreset {
                    power: exp_obj
                        .get("power")
                        .and_then(Value::as_f64)
                        .unwrap_or(4.0) as f32,
                    radius: exp_obj
                        .get("radius")
                        .and_then(Value::as_f64)
                        .unwrap_or(4.0) as f32,
                    fuse_ticks: exp_obj
                        .get("fuse_ticks")
                        .and_then(json_as_u64)
                        .unwrap_or(0) as u32,
                    chain_delay_ticks: exp_obj
                        .get("chain_delay_ticks")
                        .and_then(json_as_u64)
                        .unwrap_or(15) as u32,
                    knockback_impulse: exp_obj
                        .get("knockback_impulse")
                        .and_then(Value::as_f64)
                        .unwrap_or(12.0) as f32,
                    entity_damage: exp_obj
                        .get("entity_damage")
                        .and_then(Value::as_f64)
                        .unwrap_or(20.0) as f32,
                    fire_chance: exp_obj
                        .get("fire_chance")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    trigger_on_broken: exp_obj
                        .get("trigger_on_broken")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                });
            }
            if let Some(tickers_arr) = obj.get("random_tickers").and_then(Value::as_array) {
                compiled.random_tickers = tickers_arr.clone();
            }
            let idx = block_id as usize;
            let data = Arc::make_mut(&mut catalog.data);
            if idx >= data.block_rules_by_id.len() {
                data.block_rules_by_id.resize(idx + 1, None);
            }
            data.block_rules_by_id[idx] = Some(compiled);
        }

        catalog
    }

    pub fn register_condition(&mut self, condition: WorldCondition) -> u32 {
        let data = Arc::make_mut(&mut self.data);
        let id = data.conditions.len() as u32;
        data.conditions.push(condition);
        id
    }

    pub fn set_block_rules(&mut self, block_id: u32, rules: CompiledBlockRules) {
        let data = Arc::make_mut(&mut self.data);
        if rules.support_condition_id.is_some() {
            data.has_support_rules = true;
        }
        let idx = block_id as usize;
        if idx >= data.block_rules_by_id.len() {
            data.block_rules_by_id.resize(idx + 1, None);
        }
        data.block_rules_by_id[idx] = Some(rules);
    }

    pub fn block_rules(&self, block_id: u32) -> Option<&CompiledBlockRules> {
        self.data.block_rules_by_id.get(block_id as usize)?.as_ref()
    }

    pub fn blast_resistance(&self, block_id: u32) -> f32 {
        self.block_rules(block_id)
            .map(|rules| rules.blast_resistance)
            .unwrap_or(DEFAULT_BLAST_RESISTANCE)
    }

    pub fn has_any_support_rules(&self) -> bool {
        self.data.has_support_rules
    }

    pub fn block_rules_slice(&self) -> &[Option<CompiledBlockRules>] {
        &self.data.block_rules_by_id
    }

    pub fn set_day_fraction(&mut self, day_fraction: f32) {
        self.current_day_fraction = crate::world_clock::normalize_day_fraction(day_fraction);
    }

    pub fn set_provenance_snapshot(
        &mut self,
        snapshot: Arc<parking_lot::RwLock<crate::block_provenance::BlockProvenanceSnapshot>>,
    ) {
        self.provenance_snapshot = Some(snapshot);
    }

    pub fn evaluate_with_time(
        &self,
        condition_id: u32,
        coord: [i32; 3],
        mirror: &MirrorManager,
        block_tags: &HashMap<u64, Vec<u32>>,
        day_fraction: f32,
    ) -> bool {
        let _zone = vox_tracy::zone_span("world_condition_eval");
        let Some(condition) = self.data.conditions.get(condition_id as usize) else {
            return false;
        };
        eval_condition_node(
            condition,
            coord,
            mirror,
            block_tags,
            day_fraction,
            self.provenance_snapshot.as_deref(),
        )
    }

    pub fn evaluate(
        &self,
        condition_id: u32,
        coord: [i32; 3],
        mirror: &MirrorManager,
        block_tags: &HashMap<u64, Vec<u32>>,
    ) -> bool {
        self.evaluate_with_time(condition_id, coord, mirror, block_tags, self.current_day_fraction)
    }

    pub fn check_placement(
        &self,
        block_id: u32,
        coord: [i32; 3],
        mirror: &MirrorManager,
        block_tags: &HashMap<u64, Vec<u32>>,
    ) -> bool {
        let Some(rules) = self.block_rules(block_id) else {
            return true;
        };
        let Some(condition_id) = rules.placement_condition_id else {
            return true;
        };
        self.evaluate(condition_id, coord, mirror, block_tags)
    }

    pub fn check_support(
        &self,
        block_id: u32,
        coord: [i32; 3],
        mirror: &MirrorManager,
        block_tags: &HashMap<u64, Vec<u32>>,
    ) -> Option<SupportLostAction> {
        let rules = self.block_rules(block_id)?;
        let condition_id = rules.support_condition_id?;
        if self.evaluate(condition_id, coord, mirror, block_tags) {
            None
        } else {
            Some(rules.support_lost_action)
        }
    }
}

pub fn parse_world_condition_json(
    value: &Value,
    block_names: &HashMap<String, u32>,
) -> Option<WorldCondition> {
    let obj = value.as_object()?;
    if let Some(arr) = obj.get("all").and_then(Value::as_array) {
        let items = arr
            .iter()
            .filter_map(|item| parse_world_condition_json(item, block_names))
            .collect();
        return Some(WorldCondition::All(items));
    }
    if let Some(arr) = obj.get("any").and_then(Value::as_array) {
        let items = arr
            .iter()
            .filter_map(|item| parse_world_condition_json(item, block_names))
            .collect();
        return Some(WorldCondition::Any(items));
    }
    if let Some(inner) = obj.get("not") {
        return parse_world_condition_json(inner, block_names)
            .map(|cond| WorldCondition::Not(Box::new(cond)));
    }
    if let Some(offset_val) = obj.get("block_at_offset") {
        let offset = parse_ivec3(offset_val)?;
        let block_id = obj
            .get("block")
            .and_then(Value::as_str)
            .and_then(|name| block_names.get(name).copied());
        let tag_hash = obj
            .get("tag")
            .and_then(Value::as_str)
            .map(|tag| vox_mod_abi::fnv1a_64_hash(tag.as_bytes()));
        return Some(WorldCondition::BlockAtOffset {
            offset,
            block_id,
            tag_hash,
        });
    }
    if let Some(offset_val) = obj.get("is_solid_at_offset") {
        let offset = parse_ivec3(offset_val)?;
        let expected = obj.get("expected").and_then(Value::as_bool).unwrap_or(true);
        return Some(WorldCondition::IsSolidAtOffset { offset, expected });
    }
    if let Some(sky_val) = obj.get("has_sky_access") {
        let max_check_height = json_as_i64(sky_val).unwrap_or(32) as i32;
        return Some(WorldCondition::HasSkyAccess {
            max_check_height: max_check_height.clamp(1, MAX_SKY_CHECK_HEIGHT),
        });
    }
    if let Some(neighbor_obj) = obj.get("neighbor_count").and_then(Value::as_object) {
        let radius = neighbor_obj.get("radius").and_then(json_as_i64).unwrap_or(1) as i32;
        let tag = neighbor_obj.get("tag").and_then(Value::as_str)?;
        let min = neighbor_obj.get("min").and_then(json_as_u64).unwrap_or(0) as u32;
        let max = neighbor_obj
            .get("max")
            .and_then(json_as_u64)
            .unwrap_or(u32::MAX as u64) as u32;
        return Some(WorldCondition::NeighborCount {
            radius: radius.clamp(1, MAX_CONDITION_RADIUS),
            tag_hash: vox_mod_abi::fnv1a_64_hash(tag.as_bytes()),
            min,
            max,
        });
    }
    if let Some(clearance_obj) = obj.get("clearance_box").and_then(Value::as_object) {
        let min = parse_ivec3(clearance_obj.get("min")?)?;
        let max = parse_ivec3(clearance_obj.get("max")?)?;
        let replaceable_tag_hash = clearance_obj
            .get("replaceable_tag")
            .and_then(Value::as_str)
            .map(|tag| vox_mod_abi::fnv1a_64_hash(tag.as_bytes()))
            .unwrap_or(0);
        return Some(WorldCondition::ClearanceBox {
            min,
            max,
            replaceable_tag_hash,
        });
    }
    if let Some(alt_obj) = obj.get("altitude_range").and_then(Value::as_object) {
        let min_y = alt_obj.get("min_y").and_then(json_as_i64).unwrap_or(i32::MIN as i64) as i32;
        let max_y = alt_obj.get("max_y").and_then(json_as_i64).unwrap_or(i32::MAX as i64) as i32;
        return Some(WorldCondition::AltitudeRange { min_y, max_y });
    }
    if let Some(time_obj) = obj.get("time_of_day").and_then(Value::as_object) {
        let from = time_obj.get("from").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let to = time_obj.get("to").and_then(Value::as_f64).unwrap_or(1.0) as f32;
        return Some(WorldCondition::TimeOfDay {
            from: from.clamp(0.0, 1.0),
            to: to.clamp(0.0, 1.0),
        });
    }
    if let Some(pb_val) = obj.get("player_built") {
        if let Some(expected) = pb_val.as_bool() {
            return Some(WorldCondition::PlayerBuilt {
                offset: [0, 0, 0],
                expected,
            });
        }
        if let Some(pb_obj) = pb_val.as_object() {
            let offset = pb_obj
                .get("offset")
                .and_then(parse_ivec3)
                .unwrap_or([0, 0, 0]);
            let expected = pb_obj
                .get("expected")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            return Some(WorldCondition::PlayerBuilt { offset, expected });
        }
    }
    if obj.get("always").and_then(Value::as_bool) == Some(true) {
        return Some(WorldCondition::Always);
    }
    None
}

fn eval_condition_node(
    condition: &WorldCondition,
    coord: [i32; 3],
    mirror: &MirrorManager,
    block_tags: &HashMap<u64, Vec<u32>>,
    day_fraction: f32,
    provenance: Option<&parking_lot::RwLock<crate::block_provenance::BlockProvenanceSnapshot>>,
) -> bool {
    match condition {
        WorldCondition::Always => true,
        WorldCondition::All(items) => items.iter().all(|item| {
            eval_condition_node(item, coord, mirror, block_tags, day_fraction, provenance)
        }),
        WorldCondition::Any(items) => items.iter().any(|item| {
            eval_condition_node(item, coord, mirror, block_tags, day_fraction, provenance)
        }),
        WorldCondition::Not(inner) => {
            !eval_condition_node(inner, coord, mirror, block_tags, day_fraction, provenance)
        }
        WorldCondition::BlockAtOffset {
            offset,
            block_id,
            tag_hash,
        } => {
            let target = [
                coord[0] + offset[0],
                coord[1] + offset[1],
                coord[2] + offset[2],
            ];
            let Some(sample) = mirror.voxel_get(target) else {
                return false;
            };
            let sampled_id = u32::from(sample.block_id);
            if let Some(expected_id) = block_id {
                return sampled_id == *expected_id;
            }
            if let Some(hash) = tag_hash {
                return block_tags
                    .get(hash)
                    .is_some_and(|ids| ids.binary_search(&sampled_id).is_ok());
            }
            sampled_id != 0
        }
        WorldCondition::IsSolidAtOffset { offset, expected } => {
            let target = [
                coord[0] + offset[0],
                coord[1] + offset[1],
                coord[2] + offset[2],
            ];
            mirror
                .voxel_get(target)
                .is_some_and(|sample| sample.solid == *expected)
        }
        WorldCondition::HasSkyAccess { max_check_height } => {
            let height = (*max_check_height).clamp(1, MAX_SKY_CHECK_HEIGHT);
            for dy in 1..=height {
                let above = [coord[0], coord[1] + dy, coord[2]];
                match mirror.voxel_get(above) {
                    Some(sample) if sample.solid => return false,
                    Some(_) => continue,
                    None => return true,
                }
            }
            true
        }
        WorldCondition::NeighborCount {
            radius,
            tag_hash,
            min,
            max,
        } => {
            let clamped = (*radius).clamp(1, MAX_CONDITION_RADIUS);
            let Some(ids) = block_tags.get(tag_hash) else {
                return *min == 0;
            };
            let mut count = 0u32;
            for dx in -clamped..=clamped {
                for dy in -clamped..=clamped {
                    for dz in -clamped..=clamped {
                        if dx == 0 && dy == 0 && dz == 0 {
                            continue;
                        }
                        if let Some(sample) =
                            mirror.voxel_get([coord[0] + dx, coord[1] + dy, coord[2] + dz])
                            && ids.binary_search(&u32::from(sample.block_id)).is_ok()
                        {
                            count += 1;
                        }
                    }
                }
            }
            count >= *min && count <= *max
        }
        WorldCondition::ClearanceBox {
            min,
            max,
            replaceable_tag_hash,
        } => {
            let (lx, hx) = (min[0].min(max[0]), min[0].max(max[0]));
            let (ly, hy) = (min[1].min(max[1]), min[1].max(max[1]));
            let (lz, hz) = (min[2].min(max[2]), min[2].max(max[2]));
            let volume = (hx - lx + 1).max(0) as u64
                * (hy - ly + 1).max(0) as u64
                * (hz - lz + 1).max(0) as u64;
            if volume == 0 || volume > MAX_CLEARANCE_VOLUME {
                return false;
            }
            let replaceable = if *replaceable_tag_hash != 0 {
                block_tags.get(replaceable_tag_hash)
            } else {
                None
            };
            for dx in lx..=hx {
                for dy in ly..=hy {
                    for dz in lz..=hz {
                        let Some(sample) =
                            mirror.voxel_get([coord[0] + dx, coord[1] + dy, coord[2] + dz])
                        else {
                            return false;
                        };
                        let sampled_id = u32::from(sample.block_id);
                        if sampled_id == 0 {
                            continue;
                        }
                        let allowed = replaceable
                            .is_some_and(|ids| ids.binary_search(&sampled_id).is_ok());
                        if !allowed {
                            return false;
                        }
                    }
                }
            }
            true
        }
        WorldCondition::AltitudeRange { min_y, max_y } => coord[1] >= *min_y && coord[1] <= *max_y,
        WorldCondition::TimeOfDay { from, to } => time_of_day_in_range(day_fraction, *from, *to),
        WorldCondition::PlayerBuilt { offset, expected } => {
            let target = [
                coord[0] + offset[0],
                coord[1] + offset[1],
                coord[2] + offset[2],
            ];
            let is_built = provenance.is_some_and(|lock| lock.read().is_player_built(target));
            is_built == *expected
        }
    }
}

pub fn time_of_day_in_range(day_fraction: f32, from: f32, to: f32) -> bool {
    let time = crate::world_clock::normalize_day_fraction(day_fraction);
    let start = from.clamp(0.0, 1.0);
    let end = to.clamp(0.0, 1.0);
    if start <= end {
        time >= start && time <= end
    } else {
        time >= start || time <= end
    }
}

fn json_as_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_f64().map(|number| number.round() as i64))
}

fn json_as_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_f64().filter(|number| *number >= 0.0).map(|number| number.round() as u64))
}

fn parse_ivec3(value: &Value) -> Option<[i32; 3]> {
    let arr = value.as_array()?;
    if arr.len() < 3 {
        return None;
    }
    Some([
        json_as_i64(&arr[0])? as i32,
        json_as_i64(&arr[1])? as i32,
        json_as_i64(&arr[2])? as i32,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_composited_world_conditions_and_json_rules() {
        let mut mirror = MirrorManager::new(4, 2);
        let solid_table = [false, true, true, true, false];
        let idx = mirror.acquire_page([0, 0, 0]).unwrap();
        mirror.fill_empty(idx, &solid_table);
        mirror.journal_apply([0, 0, 0], [5, 5, 5], 1, &solid_table);
        mirror.journal_apply([0, 0, 0], [6, 5, 5], 2, &solid_table);
        mirror.journal_apply([0, 0, 0], [5, 6, 5], 4, &solid_table);

        let soil_hash = vox_mod_abi::fnv1a_64_hash(b"soil");
        let replaceable_hash = vox_mod_abi::fnv1a_64_hash(b"replaceable");
        let mut block_tags = HashMap::new();
        block_tags.insert(soil_hash, vec![1]);
        block_tags.insert(replaceable_hash, vec![4]);

        let mut block_names = HashMap::new();
        block_names.insert("core:terra".to_owned(), 1);
        block_names.insert("core:pedra".to_owned(), 2);
        block_names.insert("core:sapling".to_owned(), 4);

        let json: Value = serde_json::from_str(
            r#"{
                "all": [
                    { "block_at_offset": [0, -1, 0], "tag": "soil" },
                    { "has_sky_access": 16 },
                    { "altitude_range": { "min_y": 1, "max_y": 100 } },
                    { "not": { "block_at_offset": [0, -1, 0], "block": "core:pedra" } }
                ]
            }"#,
        )
        .unwrap();
        let condition = parse_world_condition_json(&json, &block_names).unwrap();
        let mut catalog = WorldConditionCatalog::default();
        let cond_id = catalog.register_condition(condition);
        catalog.set_block_rules(
            4,
            CompiledBlockRules {
                placement_condition_id: Some(cond_id),
                support_condition_id: Some(cond_id),
                ..Default::default()
            },
        );

        assert!(catalog.check_placement(4, [5, 6, 5], &mirror, &block_tags));
        assert!(!catalog.check_placement(4, [6, 6, 5], &mirror, &block_tags));
        assert_eq!(
            catalog.check_support(4, [5, 6, 5], &mirror, &block_tags),
            None
        );

        let clearance_id = catalog.register_condition(WorldCondition::ClearanceBox {
            min: [0, 0, 0],
            max: [0, 2, 0],
            replaceable_tag_hash: replaceable_hash,
        });
        assert!(catalog.evaluate(clearance_id, [5, 6, 5], &mirror, &block_tags));

        let neighbor_id = catalog.register_condition(WorldCondition::NeighborCount {
            radius: 1,
            tag_hash: soil_hash,
            min: 1,
            max: 2,
        });
        assert!(catalog.evaluate(neighbor_id, [5, 6, 5], &mirror, &block_tags));
        assert!(!catalog.evaluate(neighbor_id, [10, 10, 10], &mirror, &block_tags));

        let assets_json = VoxelAssets {
            block_names: vec![
                "core:air".to_owned(),
                "core:terra".to_owned(),
                "core:pedra".to_owned(),
            ],
            registry: vec![Default::default(); 3],
            block_rules: vec![vox_vpack::VpackBlockRule {
                block_name: "core:pedra".to_owned(),
                json_source: r#"{"blast_resistance":6.0}"#.to_owned(),
            }],
            ..Default::default()
        };
        let from_assets = WorldConditionCatalog::from_assets(&assets_json);
        assert_eq!(from_assets.blast_resistance(2), 6.0);
        assert_eq!(from_assets.blast_resistance(1), DEFAULT_BLAST_RESISTANCE);
    }

    #[test]
    fn time_of_day_normal_and_midnight_wrap_intervals() {
        let block_names = HashMap::new();
        let mirror = MirrorManager::new(1, 1);
        let block_tags = HashMap::new();

        let wrap_json = serde_json::json!({ "time_of_day": { "from": 0.75, "to": 0.25 } });
        let day_json = serde_json::json!({ "time_of_day": { "from": 0.25, "to": 0.75 } });
        let wrap_cond = parse_world_condition_json(&wrap_json, &block_names).unwrap();
        let day_cond = parse_world_condition_json(&day_json, &block_names).unwrap();

        let mut catalog = WorldConditionCatalog::default();
        let wrap_id = catalog.register_condition(wrap_cond);
        let day_id = catalog.register_condition(day_cond);

        assert!(catalog.evaluate_with_time(day_id, [0, 0, 0], &mirror, &block_tags, 0.50));
        assert!(!catalog.evaluate_with_time(day_id, [0, 0, 0], &mirror, &block_tags, 0.00));
        assert!(!catalog.evaluate_with_time(day_id, [0, 0, 0], &mirror, &block_tags, 0.90));

        assert!(catalog.evaluate_with_time(wrap_id, [0, 0, 0], &mirror, &block_tags, 0.80));
        assert!(catalog.evaluate_with_time(wrap_id, [0, 0, 0], &mirror, &block_tags, 0.00));
        assert!(catalog.evaluate_with_time(wrap_id, [0, 0, 0], &mirror, &block_tags, 0.25));
        assert!(!catalog.evaluate_with_time(wrap_id, [0, 0, 0], &mirror, &block_tags, 0.50));
        assert!(!catalog.evaluate_with_time(wrap_id, [0, 0, 0], &mirror, &block_tags, 0.74));
    }

    #[test]
    fn catalog_clone_shares_compiled_data_until_mutated() {
        let mut original = WorldConditionCatalog::default();
        original.set_block_rules(
            5,
            CompiledBlockRules {
                blast_resistance: 3.5,
                ..Default::default()
            },
        );
        let mut cloned = original.clone();
        assert!(Arc::ptr_eq(&original.data, &cloned.data));

        cloned.set_block_rules(
            5,
            CompiledBlockRules {
                blast_resistance: 9.0,
                ..Default::default()
            },
        );
        assert!(!Arc::ptr_eq(&original.data, &cloned.data));
        assert_eq!(original.blast_resistance(5), 3.5);
        assert_eq!(cloned.blast_resistance(5), 9.0);
    }
}
