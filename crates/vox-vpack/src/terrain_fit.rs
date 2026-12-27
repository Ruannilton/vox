use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

pub const DEFAULT_TERRAIN_FIT_MAX_FILL: i32 = 6;
pub const DEFAULT_TERRAIN_FIT_MAX_CUT: i32 = 4;
pub const DEFAULT_TERRAIN_FIT_MARGIN: i32 = 3;
pub const MAX_TERRAIN_FIT_FILL: i32 = 32;
pub const MAX_TERRAIN_FIT_CUT: i32 = 32;
pub const MAX_TERRAIN_FIT_MARGIN: i32 = 16;

pub const DEFAULT_ROAD_WIDTH: u32 = 3;
pub const DEFAULT_ROAD_MAX_SLOPE: u32 = 1;
pub const MAX_ROAD_WIDTH: u32 = 9;
pub const MAX_ROAD_MAX_SLOPE: u32 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TerrainFitMode {
    #[default]
    None,
    Foundation,
    Level,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerrainFitSpec {
    pub mode: TerrainFitMode,
    pub max_fill: i32,
    pub max_cut: i32,
    pub margin: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foundation_block: Option<String>,
}

impl Default for TerrainFitSpec {
    fn default() -> Self {
        Self {
            mode: TerrainFitMode::None,
            max_fill: DEFAULT_TERRAIN_FIT_MAX_FILL,
            max_cut: DEFAULT_TERRAIN_FIT_MAX_CUT,
            margin: DEFAULT_TERRAIN_FIT_MARGIN,
            foundation_block: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompiledTerrainFit {
    pub mode: TerrainFitMode,
    pub max_fill: i32,
    pub max_cut: i32,
    pub margin: i32,
    pub foundation_block_id: Option<u16>,
}

impl Default for CompiledTerrainFit {
    fn default() -> Self {
        Self {
            mode: TerrainFitMode::None,
            max_fill: DEFAULT_TERRAIN_FIT_MAX_FILL,
            max_cut: DEFAULT_TERRAIN_FIT_MAX_CUT,
            margin: DEFAULT_TERRAIN_FIT_MARGIN,
            foundation_block_id: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoadExitDirection {
    North,
    South,
    East,
    West,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StructureRoadSpec {
    pub enabled: bool,
    pub width: u32,
    pub max_slope: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exits: Vec<RoadExitDirection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bridge_block: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub biome_blocks: BTreeMap<String, String>,
}

impl Default for StructureRoadSpec {
    fn default() -> Self {
        Self {
            enabled: false,
            width: DEFAULT_ROAD_WIDTH,
            max_slope: DEFAULT_ROAD_MAX_SLOPE,
            exits: Vec::new(),
            block: None,
            bridge_block: None,
            biome_blocks: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledStructureRoads {
    pub enabled: bool,
    pub width: u32,
    pub max_slope: u32,
    pub exits: Vec<RoadExitDirection>,
    pub default_block_id: Option<u16>,
    pub bridge_block_id: Option<u16>,
    pub biome_block_ids: HashMap<u32, u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StructurePropertiesSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terrain_fit: Option<TerrainFitSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roads: Option<StructureRoadSpec>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub weathering: bool,
}

impl TerrainFitMode {
    pub fn is_none(self) -> bool {
        self == Self::None
    }
}

impl CompiledTerrainFit {
    pub fn effective_margin(&self) -> i32 {
        if self.mode == TerrainFitMode::None {
            0
        } else {
            self.margin.clamp(0, MAX_TERRAIN_FIT_MARGIN)
        }
    }
}

pub fn terrain_fit_smoothstep(value: f32) -> f32 {
    let clamped = value.clamp(0.0, 1.0);
    clamped * clamped * (3.0 - 2.0 * clamped)
}

pub fn compile_structure_properties(
    json_source: &str,
    block_names: &[String],
    biome_names: &[String],
) -> (CompiledTerrainFit, Option<CompiledStructureRoads>) {
    if json_source.trim().is_empty() {
        return (CompiledTerrainFit::default(), None);
    }
    let Ok(spec) = serde_json::from_str::<StructurePropertiesSpec>(json_source) else {
        return (CompiledTerrainFit::default(), None);
    };
    let resolve_block = |name: &str| -> Option<u16> {
        block_names
            .iter()
            .position(|candidate| candidate == name)
            .and_then(|index| u16::try_from(index).ok())
    };
    let resolve_biome = |name: &str| -> Option<u32> {
        biome_names
            .iter()
            .position(|candidate| candidate == name)
            .and_then(|index| u32::try_from(index).ok())
    };
    let terrain_fit = match spec.terrain_fit {
        Some(fit) => CompiledTerrainFit {
            mode: fit.mode,
            max_fill: fit.max_fill.clamp(0, MAX_TERRAIN_FIT_FILL),
            max_cut: fit.max_cut.clamp(0, MAX_TERRAIN_FIT_CUT),
            margin: fit.margin.clamp(0, MAX_TERRAIN_FIT_MARGIN),
            foundation_block_id: fit
                .foundation_block
                .as_deref()
                .and_then(resolve_block),
        },
        None => CompiledTerrainFit::default(),
    };
    let roads = spec.roads.filter(|road| road.enabled).map(|road| {
        let mut biome_block_ids = HashMap::new();
        for (biome_name, block_name) in &road.biome_blocks {
            if let (Some(biome_id), Some(block_id)) =
                (resolve_biome(biome_name), resolve_block(block_name))
            {
                biome_block_ids.insert(biome_id, block_id);
            }
        }
        CompiledStructureRoads {
            enabled: true,
            width: road.width.clamp(1, MAX_ROAD_WIDTH),
            max_slope: road.max_slope.clamp(1, MAX_ROAD_MAX_SLOPE),
            exits: road.exits,
            default_block_id: road.block.as_deref().and_then(resolve_block),
            bridge_block_id: road.bridge_block.as_deref().and_then(resolve_block),
            biome_block_ids,
        }
    });
    (terrain_fit, roads)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_terrain_fit_and_roads_from_json() {
        let json = r#"{
            "terrain_fit": {
                "mode": "foundation",
                "max_fill": 8,
                "max_cut": 3,
                "margin": 4,
                "foundation_block": "core:stone"
            },
            "roads": {
                "enabled": true,
                "width": 3,
                "max_slope": 2,
                "exits": ["north", "east"],
                "block": "core:path",
                "bridge_block": "core:planks",
                "biome_blocks": { "core:desert": "core:sandstone" }
            },
            "weathering": true
        }"#;
        let blocks = vec![
            "core:air".to_owned(),
            "core:stone".to_owned(),
            "core:path".to_owned(),
            "core:planks".to_owned(),
            "core:sandstone".to_owned(),
        ];
        let biomes = vec!["core:plains".to_owned(), "core:desert".to_owned()];
        let (fit, roads) = compile_structure_properties(json, &blocks, &biomes);
        assert_eq!(fit.mode, TerrainFitMode::Foundation);
        assert_eq!(fit.max_fill, 8);
        assert_eq!(fit.max_cut, 3);
        assert_eq!(fit.margin, 4);
        assert_eq!(fit.foundation_block_id, Some(1));
        let roads = roads.expect("roads habilitadas");
        assert_eq!(roads.width, 3);
        assert_eq!(roads.max_slope, 2);
        assert_eq!(roads.default_block_id, Some(2));
        assert_eq!(roads.bridge_block_id, Some(3));
        assert_eq!(roads.biome_block_ids.get(&1), Some(&4));
    }

    #[test]
    fn empty_properties_default_to_none() {
        let (fit, roads) = compile_structure_properties("", &[], &[]);
        assert_eq!(fit.mode, TerrainFitMode::None);
        assert_eq!(fit.effective_margin(), 0);
        assert!(roads.is_none());
    }
}
