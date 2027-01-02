use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use vox_vpack::terrain_fit::{StructureRoadSpec, TerrainFitSpec};
use vox_vpack::texture_animation::{TextureReference, is_texture_sheet};
use vox_vpack::vmod::{VmodEntryKind, has_wasm_magic, is_valid_mod_id};
use vox_vpack::{
    BIOME_DEFAULT_DISTORTION, BIOME_DEFAULT_HUMIDITY_FREQUENCY, BIOME_DEFAULT_SEED,
    BIOME_DEFAULT_SUBSURFACE_DEPTH, BIOME_DEFAULT_TEMPERATURE_FREQUENCY,
    BIOME_DEFAULT_TRANSITION_THRESHOLD, BIOME_NOISE_OP_ADD, BIOME_NOISE_OP_SUBTRACT,
    BIOME_NOISE_TYPE_CELLULAR, BIOME_NOISE_TYPE_PERLIN, BIOME_NOISE_TYPE_SIMPLEX,
    MAX_ASSET_TEXTURE_DIM, MAX_STRUCTURE_EXTENT_XZ, MAX_STRUCTURE_EXTENT_Y, NoiseGraphDocument,
    PHYSICS_DEFAULT_FRICTION, PHYSICS_DEFAULT_RESTITUTION, compile_noise_graphs,
};

use crate::atmosphere_model::{BiomeAtmosphereSpec, BlockBiomeTintSpec};
use crate::disk_index::DiskIndex;
use crate::item_folders::ProjectFolders;
use crate::mob_spawn_model::spawn_problems;
use crate::audio_model::{AudioAsset, SoundSampleAsset, validate_sounds};
use crate::ore_model::{OreAsset, validate_ores};
use crate::vegetation_model::VegetationAsset;
use crate::vegetation_rules::validate_vegetation;
use vox_vpack::caves::{CaveConfigDocument, CaveNoiseType, CompiledCaveConfig};
use crate::wfc_structure::{WfcStructureAsset, validate_wfc_structures};

pub use crate::ecs_model::*;

const DEFAULT_CAVE_DEPTH: [u32; 2] = [0, 160];
const DEFAULT_CAVE_ALTITUDE: [i32; 2] = [0, 32_767];
const BIOME_FIELDS: [&str; 25] = [
    "name",
    "climate",
    "base_height",
    "ideal_height",
    "height_weight",
    "surface_block",
    "subsurface_block",
    "deep_block",
    "floor_block",
    "wall_block",
    "ceiling_block",
    "floor_depth",
    "subsurface_depth",
    "plant_block",
    "generator",
    "custom_params",
    "layers",
    "structures",
    "underground",
    "depth",
    "altitude",
    "climate_weight",
    "cave_modifier",
    "surface_biomes",
    "atmosphere",
];
const STATIC_STRUCTURE_FIELDS: [&str; 16] = [
    "name",
    "kind",
    "handler",
    "random_yaw",
    "size",
    "anchor_offset",
    "events",
    "tick_interval_ms",
    "carve_air",
    "weathering",
    "terrain_fit",
    "roads",
    "components",
    "palette",
    "layers_y",
    "voxels",
];
const PROCEDURAL_STRUCTURE_FIELDS: [&str; 15] = [
    "name",
    "kind",
    "handler",
    "random_yaw",
    "events",
    "tick_interval_ms",
    "carve_air",
    "weathering",
    "terrain_fit",
    "roads",
    "components",
    "max_extents",
    "anchor_offset",
    "palette",
    "params",
];

pub const STRUCTURE_EVENTS: [&str; 4] = ["on_spawn", "on_broken", "on_replaced", "on_tick"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldgenConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipeline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_biome_generator: Option<String>,
    #[serde(default)]
    pub terrain_graph: String,
    #[serde(default)]
    pub erosion_graph: String,
    #[serde(default)]
    pub temperature_graph: String,
    #[serde(default)]
    pub humidity_graph: String,
    #[serde(default = "default_sea_level")]
    pub sea_level: f32,
    #[serde(default = "default_lapse_rate")]
    pub lapse_rate: f32,
    #[serde(default = "default_height_scale")]
    pub height_scale: f32,
    #[serde(default = "default_cliff_slope_threshold")]
    pub cliff_slope_threshold: f32,
    pub seed: u32,
    pub distortion_strength: f32,
    pub transition_threshold: f32,
    pub temperature_frequency: f32,
    pub humidity_frequency: f32,
    pub world_offset: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caves: Option<CaveConfigDocument>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underground_biomes: Option<UndergroundBiomesWorldgenConfig>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UndergroundBiomesWorldgenConfig {
    #[serde(default)]
    pub climate: UndergroundClimateConfig,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UndergroundClimateConfig {
    #[serde(default = "default_ug_temp_frequency")]
    pub temperature_frequency: f32,
    #[serde(default = "default_ug_hum_frequency")]
    pub humidity_frequency: f32,
    #[serde(default = "default_ug_weird_frequency")]
    pub weirdness_frequency: f32,
    #[serde(default = "default_ug_vertical_scale")]
    pub vertical_scale: f32,
    #[serde(default)]
    pub noise_type: CaveNoiseType,
    #[serde(default = "default_ug_octaves")]
    pub octaves: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature_graph: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub humidity_graph: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weirdness_graph: Option<String>,
    #[serde(default)]
    pub seed_offset: u32,
}

impl Default for UndergroundClimateConfig {
    fn default() -> Self {
        Self {
            temperature_frequency: default_ug_temp_frequency(),
            humidity_frequency: default_ug_hum_frequency(),
            weirdness_frequency: default_ug_weird_frequency(),
            vertical_scale: default_ug_vertical_scale(),
            noise_type: CaveNoiseType::Simplex,
            octaves: default_ug_octaves(),
            temperature_graph: None,
            humidity_graph: None,
            weirdness_graph: None,
            seed_offset: 0,
        }
    }
}

fn default_ug_temp_frequency() -> f32 {
    0.004
}

fn default_ug_hum_frequency() -> f32 {
    0.0045
}

fn default_ug_weird_frequency() -> f32 {
    0.005
}

fn default_ug_vertical_scale() -> f32 {
    1.5
}

fn default_ug_octaves() -> u32 {
    2
}

impl Default for WorldgenConfig {
    fn default() -> Self {
        Self {
            pipeline: None,
            default_biome_generator: None,
            terrain_graph: String::new(),
            erosion_graph: String::new(),
            temperature_graph: String::new(),
            humidity_graph: String::new(),
            sea_level: default_sea_level(),
            lapse_rate: default_lapse_rate(),
            height_scale: default_height_scale(),
            cliff_slope_threshold: default_cliff_slope_threshold(),
            seed: BIOME_DEFAULT_SEED,
            distortion_strength: BIOME_DEFAULT_DISTORTION,
            transition_threshold: BIOME_DEFAULT_TRANSITION_THRESHOLD,
            temperature_frequency: BIOME_DEFAULT_TEMPERATURE_FREQUENCY,
            humidity_frequency: BIOME_DEFAULT_HUMIDITY_FREQUENCY,
            world_offset: [0.0, 0.0],
            caves: None,
            underground_biomes: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub block_order: Vec<String>,
    pub worldgen: Option<WorldgenConfig>,
}

impl Default for ModManifest {
    fn default() -> Self {
        Self {
            id: "meu_mod".to_string(),
            name: "Meu Mod Vox".to_string(),
            version: "0.1.0".to_string(),
            dependencies: Vec::new(),
            block_order: Vec::new(),
            worldgen: Some(WorldgenConfig::default()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockMeshSpec {
    BuiltinCube,
    BuiltinCross,
    BuiltinInsetCube { inset: f32 },
    Vmesh(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockTextureSpec {
    All(TextureReference),
    TopSidesBottom {
        top: TextureReference,
        sides: TextureReference,
        bottom: TextureReference,
    },
    SixFaces {
        top: TextureReference,
        bottom: TextureReference,
        front: TextureReference,
        back: TextureReference,
        left: TextureReference,
        right: TextureReference,
    },
}

impl BlockTextureSpec {
    pub fn faces(&self) -> [&TextureReference; 6] {
        match self {
            Self::All(reference) => [reference; 6],
            Self::TopSidesBottom { top, sides, bottom } => [sides, sides, top, bottom, sides, sides],
            Self::SixFaces {
                top,
                bottom,
                front,
                back,
                left,
                right,
            } => [right, left, top, bottom, front, back],
        }
    }

    pub fn primary(&self) -> &TextureReference {
        match self {
            Self::All(reference) => reference,
            Self::TopSidesBottom { top, .. } | Self::SixFaces { top, .. } => top,
        }
    }

    pub fn is_animated(&self) -> bool {
        self.faces().iter().any(|face| face.animation.is_some())
    }

    pub fn slots(&self) -> Vec<&TextureReference> {
        match self {
            Self::All(reference) => vec![reference],
            Self::TopSidesBottom { top, sides, bottom } => vec![top, sides, bottom],
            Self::SixFaces {
                top,
                bottom,
                front,
                back,
                left,
                right,
            } => vec![top, bottom, front, back, left, right],
        }
    }

    pub fn slot_mut(&mut self, slot: usize) -> &mut TextureReference {
        match self {
            Self::All(reference) => reference,
            Self::TopSidesBottom { top, sides, bottom } => match slot {
                0 => top,
                1 => sides,
                _ => bottom,
            },
            Self::SixFaces {
                top,
                bottom,
                front,
                back,
                left,
                right,
            } => match slot {
                0 => top,
                1 => bottom,
                2 => front,
                3 => back,
                4 => left,
                _ => right,
            },
        }
    }

    fn to_json_value(&self) -> Value {
        match self {
            Self::All(reference) => reference.to_json(),
            Self::TopSidesBottom { top, sides, bottom } => json!({
                "top": top.to_json(),
                "sides": sides.to_json(),
                "bottom": bottom.to_json(),
            }),
            Self::SixFaces {
                top,
                bottom,
                front,
                back,
                left,
                right,
            } => json!({
                "top": top.to_json(),
                "bottom": bottom.to_json(),
                "front": front.to_json(),
                "back": back.to_json(),
                "left": left.to_json(),
                "right": right.to_json(),
            }),
        }
    }

    fn from_json_value(value: &Value) -> Result<Self, String> {
        let Some(object) = value.as_object().filter(|object| !is_texture_sheet(object)) else {
            return read_texture_reference("texture", value).map(Self::All);
        };
        let read_face = |key: &str| -> Result<Option<TextureReference>, String> {
            object
                .get(key)
                .map(|face| read_texture_reference(&format!("texture.{key}"), face))
                .transpose()
        };
        if let Some(all) = read_face("all")? {
            return Ok(Self::All(all));
        }
        let sides = read_face("sides")?;
        let face = |key: &str| -> Result<TextureReference, String> {
            Ok(read_face(key)?.or_else(|| sides.clone()).unwrap_or_default())
        };
        let has_single_sides = ["front", "back", "left", "right"]
            .iter()
            .all(|key| !object.contains_key(*key));
        if let Some(sides) = sides.clone().filter(|_| has_single_sides) {
            return Ok(Self::TopSidesBottom {
                top: face("top")?,
                bottom: face("bottom")?,
                sides,
            });
        }
        Ok(Self::SixFaces {
            top: face("top")?,
            bottom: face("bottom")?,
            front: face("front")?,
            back: face("back")?,
            left: face("left")?,
            right: face("right")?,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockPhysicsSpec {
    pub blocking: bool,
    pub hittable: bool,
    pub friction: f32,
    pub restitution: f32,
    pub collision_shape: Option<String>,
    pub hittable_explicit: bool,
}

impl Default for BlockPhysicsSpec {
    fn default() -> Self {
        Self {
            blocking: true,
            hittable: true,
            friction: PHYSICS_DEFAULT_FRICTION,
            restitution: PHYSICS_DEFAULT_RESTITUTION,
            collision_shape: None,
            hittable_explicit: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    Point,
    Spot,
    Directional,
    Aura,
}

impl LightKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Point => "point",
            Self::Spot => "spot",
            Self::Directional => "directional",
            Self::Aura => "aura",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "point" => Some(Self::Point),
            "spot" => Some(Self::Spot),
            "directional" => Some(Self::Directional),
            "aura" => Some(Self::Aura),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockLightSpec {
    pub kind: LightKind,
    pub color: [f32; 3],
    pub intensity: f32,
    pub range: f32,
    pub offset: [f32; 3],
    pub direction: [f32; 3],
    pub inner_angle: f32,
    pub outer_angle: f32,
    pub source_radius: f32,
    pub softness: f32,
    pub half_width: f32,
    pub half_height: f32,
    pub extents: [f32; 3],
    pub aura_box: bool,
    pub cast_shadows: bool,
    pub local_rotation: bool,
    pub flicker: f32,
    pub flicker_hz: f32,
    pub pulse: f32,
    pub pulse_hz: f32,
    pub dynamic: bool,
}

impl Default for BlockLightSpec {
    fn default() -> Self {
        Self {
            kind: LightKind::Point,
            color: [1.0, 0.85, 0.6],
            intensity: 3.0,
            range: 8.0,
            offset: [0.5, 0.5, 0.5],
            direction: [0.0, -1.0, 0.0],
            inner_angle: 20.0,
            outer_angle: 40.0,
            source_radius: 0.08,
            softness: 0.4,
            half_width: 1.0,
            half_height: 1.0,
            extents: [0.5, 0.5, 0.5],
            aura_box: true,
            cast_shadows: true,
            local_rotation: true,
            flicker: 0.0,
            flicker_hz: 8.0,
            pulse: 0.0,
            pulse_hz: 2.0,
            dynamic: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockFuelSpec {
    pub capacity: f32,
    pub burn_rate_per_tick: f32,
    pub depleted_block: String,
    pub modulate_light: bool,
    pub low_fuel_threshold: f32,
    pub min_light_scale: f32,
    pub tick_period: u32,
}

impl Default for BlockFuelSpec {
    fn default() -> Self {
        Self {
            capacity: 3600.0,
            burn_rate_per_tick: 1.0,
            depleted_block: String::new(),
            modulate_light: true,
            low_fuel_threshold: 0.25,
            min_light_scale: 0.2,
            tick_period: 30,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockExplosiveSpec {
    pub power: f32,
    pub radius: f32,
    pub fuse_ticks: u32,
    pub chain_delay_ticks: u32,
    pub knockback_impulse: f32,
    pub entity_damage: f32,
    pub fire_chance: f32,
    pub trigger_on_broken: bool,
}

impl Default for BlockExplosiveSpec {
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

#[derive(Clone, Debug, PartialEq)]
pub struct BlockRandomTickerSpec {
    pub ticker: String,
    pub mean_interval_seconds: f32,
    pub extra: Map<String, Value>,
}

pub fn format_mtth_preview(mean_interval_seconds: f32) -> String {
    if mean_interval_seconds <= 0.0 {
        return "imediato".to_string();
    }
    let probability_percent =
        ((1.0 - (-1.0 / (mean_interval_seconds * 60.0)).exp()) * 100.0).clamp(0.0, 100.0);
    if mean_interval_seconds >= 60.0 {
        let minutes = mean_interval_seconds / 60.0;
        format!("~{minutes:.1} min · p={probability_percent:.4}%/tick")
    } else {
        format!("~{mean_interval_seconds:.0} s · p={probability_percent:.4}%/tick")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockAsset {
    pub name: String,
    pub subvoxel: bool,
    pub mesh: BlockMeshSpec,
    pub texture: BlockTextureSpec,
    pub solid: bool,
    pub transparent: bool,
    pub translucent: bool,
    pub cull_neighbors: bool,
    pub render_inner_faces: bool,
    pub cull_same_block: bool,
    pub cast_shadows: bool,
    pub roughness: f32,
    pub metallic: f32,
    pub opacity: f32,
    pub absorption: f32,
    pub emission: [f32; 3],
    pub physics: BlockPhysicsSpec,
    pub light: Option<BlockLightSpec>,
    pub light_reference: Option<String>,
    pub fuel: Option<BlockFuelSpec>,
    pub blast_resistance: Option<f32>,
    pub placement_rules: Option<Value>,
    pub support_rules: Option<Value>,
    pub explosive: Option<BlockExplosiveSpec>,
    pub random_tickers: Vec<BlockRandomTickerSpec>,
    pub biome_tint: Option<BlockBiomeTintSpec>,
    pub particles: Option<Value>,
    pub wind: Option<Value>,
    pub foliage: Option<Value>,
    pub tags: Vec<String>,
    pub custom_components: BTreeMap<String, Value>,
}

impl BlockAsset {
    pub fn default_new(name: String, default_texture: String) -> Self {
        Self {
            name,
            subvoxel: false,
            mesh: BlockMeshSpec::BuiltinCube,
            texture: BlockTextureSpec::All(TextureReference::still(default_texture)),
            solid: true,
            transparent: false,
            translucent: false,
            cull_neighbors: true,
            render_inner_faces: false,
            cull_same_block: false,
            cast_shadows: true,
            roughness: 0.85,
            metallic: 0.0,
            opacity: 1.0,
            absorption: 0.0,
            emission: [0.0, 0.0, 0.0],
            physics: BlockPhysicsSpec::default(),
            light: None,
            light_reference: None,
            fuel: None,
            blast_resistance: None,
            placement_rules: None,
            support_rules: None,
            explosive: None,
            random_tickers: Vec::new(),
            biome_tint: None,
            particles: None,
            wind: None,
            foliage: None,
            tags: Vec::new(),
            custom_components: BTreeMap::new(),
        }
    }

    pub fn to_json_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("name".to_string(), json!(self.name));
        if self.subvoxel {
            object.insert("subvoxel".to_string(), json!(true));
        } else {
            let mesh_value = match &self.mesh {
                BlockMeshSpec::BuiltinCube => json!("builtin:cube"),
                BlockMeshSpec::BuiltinCross => json!("builtin:cross"),
                BlockMeshSpec::BuiltinInsetCube { inset } => {
                    json!({ "builtin": "inset_cube", "inset": inset })
                }
                BlockMeshSpec::Vmesh(path) => json!(path),
            };
            object.insert("mesh".to_string(), mesh_value);

            object.insert("texture".to_string(), self.texture.to_json_value());
        }

        if self.transparent {
            object.insert("transparent".to_string(), json!(true));
        }
        if self.translucent {
            object.insert("translucent".to_string(), json!(true));
        }
        if !self.solid {
            object.insert("solid".to_string(), json!(false));
        }
        if self.cull_neighbors != (self.solid && !self.transparent) {
            object.insert("cull_neighbors".to_string(), json!(self.cull_neighbors));
        }
        if self.render_inner_faces {
            object.insert("render_inner_faces".to_string(), json!(true));
        }
        if self.cull_same_block {
            object.insert("cull_same_block".to_string(), json!(true));
        }
        if !self.cast_shadows {
            object.insert("cast_shadows".to_string(), json!(false));
        }
        if (self.roughness - 0.85).abs() > 1e-4 {
            object.insert("roughness".to_string(), json!(self.roughness));
        }
        if self.metallic.abs() > 1e-4 {
            object.insert("metallic".to_string(), json!(self.metallic));
        }
        if (self.opacity - 1.0).abs() > 1e-4 {
            object.insert("opacity".to_string(), json!(self.opacity));
        }
        if self.absorption > 1e-4 {
            object.insert("absorption".to_string(), json!(self.absorption));
        }
        if !self.tags.is_empty() {
            object.insert("tags".to_string(), json!(self.tags));
        }
        if self.emission[0] > 0.0 || self.emission[1] > 0.0 || self.emission[2] > 0.0 {
            object.insert("emission".to_string(), json!(self.emission));
        }
        if let Some(ref_name) = &self.light_reference {
            object.insert("light".to_string(), json!(ref_name));
        } else if let Some(light) = &self.light {
            let mut light_obj = Map::new();
            light_obj.insert("type".to_string(), json!(light.kind.as_str()));
            light_obj.insert("color".to_string(), json!(light.color));
            light_obj.insert("intensity".to_string(), json!(light.intensity));
            light_obj.insert("range".to_string(), json!(light.range));
            light_obj.insert("offset".to_string(), json!(light.offset));
            light_obj.insert("softness".to_string(), json!(light.softness));
            light_obj.insert("cast_shadows".to_string(), json!(light.cast_shadows));
            if !light.local_rotation {
                light_obj.insert("local_rotation".to_string(), json!(false));
            }
            match light.kind {
                LightKind::Point => {
                    light_obj.insert("source_radius".to_string(), json!(light.source_radius));
                }
                LightKind::Spot => {
                    light_obj.insert("direction".to_string(), json!(light.direction));
                    light_obj.insert("inner_angle".to_string(), json!(light.inner_angle));
                    light_obj.insert("outer_angle".to_string(), json!(light.outer_angle));
                    light_obj.insert("source_radius".to_string(), json!(light.source_radius));
                }
                LightKind::Directional => {
                    light_obj.insert("direction".to_string(), json!(light.direction));
                    light_obj.insert("half_width".to_string(), json!(light.half_width));
                    light_obj.insert("half_height".to_string(), json!(light.half_height));
                }
                LightKind::Aura => {
                    light_obj.insert(
                        "aura_shape".to_string(),
                        json!(if light.aura_box { "box" } else { "ellipsoid" }),
                    );
                    light_obj.insert("extents".to_string(), json!(light.extents));
                }
            }
            if light.flicker > 0.0 {
                light_obj.insert("flicker".to_string(), json!(light.flicker));
                light_obj.insert("flicker_hz".to_string(), json!(light.flicker_hz));
            }
            if light.pulse > 0.0 {
                light_obj.insert("pulse".to_string(), json!(light.pulse));
                light_obj.insert("pulse_hz".to_string(), json!(light.pulse_hz));
            }
            if light.dynamic {
                light_obj.insert("dynamic".to_string(), json!(true));
            }
            object.insert("light".to_string(), Value::Object(light_obj));
        }

        let default_blocking = self.solid;
        if self.physics.collision_shape.is_some()
            || self.physics.blocking != default_blocking
            || !self.physics.hittable
            || self.physics.hittable_explicit
            || (self.physics.friction - PHYSICS_DEFAULT_FRICTION).abs() > 1e-4
            || (self.physics.restitution - PHYSICS_DEFAULT_RESTITUTION).abs() > 1e-4
        {
            let mut phys_obj = Map::new();
            if let Some(shape) = &self.physics.collision_shape {
                phys_obj.insert("collision_shape".to_string(), json!(shape));
            } else {
                phys_obj.insert("blocking".to_string(), json!(self.physics.blocking));
            }
            if !self.physics.hittable || self.physics.hittable_explicit {
                phys_obj.insert("hittable".to_string(), json!(self.physics.hittable));
            }
            if (self.physics.friction - PHYSICS_DEFAULT_FRICTION).abs() > 1e-4 {
                phys_obj.insert("friction".to_string(), json!(self.physics.friction));
            }
            if (self.physics.restitution - PHYSICS_DEFAULT_RESTITUTION).abs() > 1e-4 {
                phys_obj.insert("restitution".to_string(), json!(self.physics.restitution));
            }
            object.insert("physics".to_string(), Value::Object(phys_obj));
        }

        if let Some(fuel) = &self.fuel {
            let mut fuel_obj = Map::new();
            fuel_obj.insert("capacity".to_string(), json!(fuel.capacity));
            fuel_obj.insert(
                "burn_rate_per_tick".to_string(),
                json!(fuel.burn_rate_per_tick),
            );
            if !fuel.depleted_block.is_empty() {
                fuel_obj.insert("depleted_block".to_string(), json!(fuel.depleted_block));
            }
            fuel_obj.insert("modulate_light".to_string(), json!(fuel.modulate_light));
            fuel_obj.insert(
                "low_fuel_threshold".to_string(),
                json!(fuel.low_fuel_threshold),
            );
            fuel_obj.insert("min_light_scale".to_string(), json!(fuel.min_light_scale));
            fuel_obj.insert("tick_period".to_string(), json!(fuel.tick_period));
            object.insert("fuel".to_string(), Value::Object(fuel_obj));
        }

        if let Some(resistance) = self.blast_resistance {
            object.insert("blast_resistance".to_string(), json!(resistance));
        }
        if let Some(placement) = &self.placement_rules {
            object.insert("placement_rules".to_string(), placement.clone());
        }
        if let Some(support) = &self.support_rules {
            object.insert("support_rules".to_string(), support.clone());
        }
        if let Some(explosive) = &self.explosive {
            let mut exp_obj = Map::new();
            exp_obj.insert("power".to_string(), json!(explosive.power));
            exp_obj.insert("radius".to_string(), json!(explosive.radius));
            exp_obj.insert("fuse_ticks".to_string(), json!(explosive.fuse_ticks));
            exp_obj.insert(
                "chain_delay_ticks".to_string(),
                json!(explosive.chain_delay_ticks),
            );
            exp_obj.insert(
                "knockback_impulse".to_string(),
                json!(explosive.knockback_impulse),
            );
            exp_obj.insert("entity_damage".to_string(), json!(explosive.entity_damage));
            exp_obj.insert("fire_chance".to_string(), json!(explosive.fire_chance));
            exp_obj.insert(
                "trigger_on_broken".to_string(),
                json!(explosive.trigger_on_broken),
            );
            object.insert("explosive".to_string(), Value::Object(exp_obj));
        }
        if !self.random_tickers.is_empty() {
            let arr: Vec<Value> = self
                .random_tickers
                .iter()
                .map(|entry| {
                    let mut map = entry.extra.clone();
                    map.insert("ticker".to_string(), json!(entry.ticker));
                    map.insert(
                        "mean_interval_seconds".to_string(),
                        json!(entry.mean_interval_seconds),
                    );
                    Value::Object(map)
                })
                .collect();
            object.insert("random_tickers".to_string(), Value::Array(arr));
        }
        if let Some(tint) = &self.biome_tint {
            object.insert("biome_tint".to_string(), tint.to_json_value());
        }
        if let Some(particles) = &self.particles {
            object.insert("particles".to_string(), particles.clone());
        }
        if let Some(wind) = &self.wind {
            object.insert("wind".to_string(), wind.clone());
        }
        if let Some(foliage) = &self.foliage {
            object.insert("foliage".to_string(), foliage.clone());
        }

        if !self.custom_components.is_empty() {
            let mut comp_obj = Map::new();
            for (k, v) in &self.custom_components {
                comp_obj.insert(k.clone(), v.clone());
            }
            object.insert("components".to_string(), Value::Object(comp_obj));
        }

        Value::Object(object)
    }

    pub fn from_json_value(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "bloco JSON deve ser objeto".to_string())?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "bloco sem campo 'name'".to_string())?
            .to_string();

        let mesh = match obj.get("mesh") {
            Some(Value::String(s)) => match s.as_str() {
                "builtin:cube" => BlockMeshSpec::BuiltinCube,
                "builtin:cross" => BlockMeshSpec::BuiltinCross,
                other => BlockMeshSpec::Vmesh(other.to_string()),
            },
            Some(Value::Object(mesh_obj)) => {
                let inset = mesh_obj
                    .get("inset")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0625) as f32;
                BlockMeshSpec::BuiltinInsetCube { inset }
            }
            _ => BlockMeshSpec::BuiltinCube,
        };

        let texture = match obj.get("texture") {
            Some(value) if !value.is_null() => BlockTextureSpec::from_json_value(value)
                .map_err(|error| format!("bloco '{name}': {error}"))?,
            _ => BlockTextureSpec::All(TextureReference::default()),
        };

        let subvoxel = obj
            .get("subvoxel")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let solid = obj.get("solid").and_then(Value::as_bool).unwrap_or(true);
        let transparent = obj
            .get("transparent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let translucent = obj
            .get("translucent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let cull_neighbors = obj
            .get("cull_neighbors")
            .and_then(Value::as_bool)
            .unwrap_or(solid && !transparent);
        let render_inner_faces = obj
            .get("render_inner_faces")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let cull_same_block = obj
            .get("cull_same_block")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let cast_shadows = obj
            .get("cast_shadows")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let roughness = obj
            .get("roughness")
            .and_then(Value::as_f64)
            .map(|value| (value as f32).clamp(0.04, 1.0))
            .unwrap_or(0.85);
        let metallic = obj
            .get("metallic")
            .and_then(Value::as_f64)
            .map(|value| (value as f32).clamp(0.0, 1.0))
            .unwrap_or(0.0);
        let opacity = obj
            .get("opacity")
            .and_then(Value::as_f64)
            .map(|value| (value as f32).clamp(0.0, 1.0))
            .unwrap_or(1.0);
        let absorption = obj
            .get("absorption")
            .and_then(Value::as_f64)
            .map(|value| (value as f32).clamp(0.0, 16.0))
            .unwrap_or(0.0);
        let emission = parse_vec3_opt(obj.get("emission")).unwrap_or([0.0, 0.0, 0.0]);

        let mut physics = BlockPhysicsSpec {
            blocking: solid,
            hittable: true,
            friction: PHYSICS_DEFAULT_FRICTION,
            restitution: PHYSICS_DEFAULT_RESTITUTION,
            collision_shape: None,
            hittable_explicit: false,
        };
        if let Some(phys_obj) = obj.get("physics").and_then(Value::as_object) {
            if let Some(shape) = phys_obj.get("collision_shape").and_then(Value::as_str) {
                physics.collision_shape = Some(shape.to_string());
                physics.blocking = shape != "none";
            }
            if let Some(b) = phys_obj.get("blocking").and_then(Value::as_bool) {
                physics.blocking = b;
            }
            if let Some(h) = phys_obj.get("hittable").and_then(Value::as_bool) {
                physics.hittable = h;
                physics.hittable_explicit = true;
            }
            if let Some(f) = phys_obj.get("friction").and_then(Value::as_f64) {
                physics.friction = f as f32;
            }
            if let Some(r) = phys_obj.get("restitution").and_then(Value::as_f64) {
                physics.restitution = r as f32;
            }
        }

        let mut light = None;
        let mut light_reference = None;
        if let Some(light_val) = obj.get("light") {
            if let Some(ref_name) = light_val.as_str() {
                light_reference = Some(ref_name.to_string());
            } else if let Some(light_obj) = light_val.as_object() {
                let kind = light_obj
                    .get("type")
                    .and_then(Value::as_str)
                    .and_then(LightKind::from_str)
                    .unwrap_or(LightKind::Point);
                let mut spec = BlockLightSpec {
                    kind,
                    ..BlockLightSpec::default()
                };
                if let Some(v) = parse_vec3_opt(light_obj.get("color")) {
                    spec.color = v;
                }
                if let Some(v) = light_obj.get("intensity").and_then(Value::as_f64) {
                    spec.intensity = v as f32;
                }
                if let Some(v) = light_obj.get("range").and_then(Value::as_f64) {
                    spec.range = v as f32;
                }
                if let Some(v) = parse_vec3_opt(light_obj.get("offset")) {
                    spec.offset = v;
                }
                if let Some(v) = parse_vec3_opt(light_obj.get("direction")) {
                    spec.direction = v;
                }
                if let Some(v) = light_obj.get("inner_angle").and_then(Value::as_f64) {
                    spec.inner_angle = v as f32;
                }
                if let Some(v) = light_obj.get("outer_angle").and_then(Value::as_f64) {
                    spec.outer_angle = v as f32;
                }
                if let Some(v) = light_obj.get("source_radius").and_then(Value::as_f64) {
                    spec.source_radius = v as f32;
                }
                if let Some(v) = light_obj.get("softness").and_then(Value::as_f64) {
                    spec.softness = v as f32;
                }
                if let Some(v) = light_obj.get("half_width").and_then(Value::as_f64) {
                    spec.half_width = v as f32;
                }
                if let Some(v) = light_obj.get("half_height").and_then(Value::as_f64) {
                    spec.half_height = v as f32;
                }
                if let Some(v) = parse_vec3_opt(light_obj.get("extents")) {
                    spec.extents = v;
                }
                if let Some(s) = light_obj.get("aura_shape").and_then(Value::as_str) {
                    spec.aura_box = s != "ellipsoid";
                }
                if let Some(b) = light_obj.get("cast_shadows").and_then(Value::as_bool) {
                    spec.cast_shadows = b;
                }
                if let Some(b) = light_obj.get("local_rotation").and_then(Value::as_bool) {
                    spec.local_rotation = b;
                }
                if let Some(v) = light_obj.get("flicker").and_then(Value::as_f64) {
                    spec.flicker = v as f32;
                }
                if let Some(v) = light_obj.get("flicker_hz").and_then(Value::as_f64) {
                    spec.flicker_hz = v as f32;
                }
                if let Some(v) = light_obj.get("pulse").and_then(Value::as_f64) {
                    spec.pulse = v as f32;
                }
                if let Some(v) = light_obj.get("pulse_hz").and_then(Value::as_f64) {
                    spec.pulse_hz = v as f32;
                }
                if let Some(b) = light_obj.get("dynamic").and_then(Value::as_bool) {
                    spec.dynamic = b;
                }
                light = Some(spec);
            }
        }

        let fuel = obj.get("fuel").and_then(Value::as_object).map(|fuel_obj| {
            let defaults = BlockFuelSpec::default();
            BlockFuelSpec {
                capacity: fuel_obj
                    .get("capacity")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .unwrap_or(defaults.capacity),
                burn_rate_per_tick: fuel_obj
                    .get("burn_rate_per_tick")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .unwrap_or(defaults.burn_rate_per_tick),
                depleted_block: fuel_obj
                    .get("depleted_block")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                modulate_light: fuel_obj
                    .get("modulate_light")
                    .and_then(Value::as_bool)
                    .unwrap_or(defaults.modulate_light),
                low_fuel_threshold: fuel_obj
                    .get("low_fuel_threshold")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .unwrap_or(defaults.low_fuel_threshold),
                min_light_scale: fuel_obj
                    .get("min_light_scale")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .unwrap_or(defaults.min_light_scale),
                tick_period: fuel_obj
                    .get("tick_period")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32)
                    .unwrap_or(defaults.tick_period),
            }
        });

        let blast_resistance = obj
            .get("blast_resistance")
            .and_then(Value::as_f64)
            .map(|v| v as f32);
        let placement_rules = obj.get("placement_rules").cloned();
        let support_rules = obj.get("support_rules").cloned();
        let explosive = obj
            .get("explosive")
            .and_then(Value::as_object)
            .map(|exp_obj| {
                let defaults = BlockExplosiveSpec::default();
                BlockExplosiveSpec {
                    power: exp_obj
                        .get("power")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32)
                        .unwrap_or(defaults.power),
                    radius: exp_obj
                        .get("radius")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32)
                        .unwrap_or(defaults.radius),
                    fuse_ticks: exp_obj
                        .get("fuse_ticks")
                        .and_then(Value::as_u64)
                        .map(|v| v as u32)
                        .unwrap_or(defaults.fuse_ticks),
                    chain_delay_ticks: exp_obj
                        .get("chain_delay_ticks")
                        .and_then(Value::as_u64)
                        .map(|v| v as u32)
                        .unwrap_or(defaults.chain_delay_ticks),
                    knockback_impulse: exp_obj
                        .get("knockback_impulse")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32)
                        .unwrap_or(defaults.knockback_impulse),
                    entity_damage: exp_obj
                        .get("entity_damage")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32)
                        .unwrap_or(defaults.entity_damage),
                    fire_chance: exp_obj
                        .get("fire_chance")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32)
                        .unwrap_or(defaults.fire_chance),
                    trigger_on_broken: exp_obj
                        .get("trigger_on_broken")
                        .and_then(Value::as_bool)
                        .unwrap_or(defaults.trigger_on_broken),
                }
            });
        let random_tickers = obj
            .get("random_tickers")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let map = item.as_object()?;
                        let ticker = map.get("ticker").and_then(Value::as_str)?.to_string();
                        let mean_interval_seconds = map
                            .get("mean_interval_seconds")
                            .and_then(Value::as_f64)
                            .unwrap_or(60.0) as f32;
                        let mut extra = map.clone();
                        extra.remove("ticker");
                        extra.remove("mean_interval_seconds");
                        Some(BlockRandomTickerSpec {
                            ticker,
                            mean_interval_seconds,
                            extra,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let tags = obj
            .get("tags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();

        let custom_components = obj
            .get("components")
            .and_then(Value::as_object)
            .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();

        Ok(Self {
            name,
            subvoxel,
            mesh,
            texture,
            solid,
            transparent,
            translucent,
            cull_neighbors,
            render_inner_faces,
            cull_same_block,
            cast_shadows,
            roughness,
            metallic,
            opacity,
            absorption,
            emission,
            physics,
            light,
            light_reference,
            fuel,
            blast_resistance,
            placement_rules,
            support_rules,
            explosive,
            random_tickers,
            biome_tint: obj
                .get("biome_tint")
                .and_then(BlockBiomeTintSpec::from_json_value),
            particles: obj.get("particles").cloned(),
            wind: obj.get("wind").cloned(),
            foliage: obj.get("foliage").cloned(),
            tags,
            custom_components,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseType {
    Simplex,
    Perlin,
    Cellular,
}

impl NoiseType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Simplex => "simplex",
            Self::Perlin => "perlin",
            Self::Cellular => "cellular",
        }
    }

    pub fn to_vpack_u32(self) -> u32 {
        match self {
            Self::Simplex => BIOME_NOISE_TYPE_SIMPLEX,
            Self::Perlin => BIOME_NOISE_TYPE_PERLIN,
            Self::Cellular => BIOME_NOISE_TYPE_CELLULAR,
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "simplex" => Some(Self::Simplex),
            "perlin" => Some(Self::Perlin),
            "cellular" => Some(Self::Cellular),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseOp {
    Add,
    Subtract,
}

impl NoiseOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Subtract => "subtract",
        }
    }

    pub fn to_vpack_u32(self) -> u32 {
        match self {
            Self::Add => BIOME_NOISE_OP_ADD,
            Self::Subtract => BIOME_NOISE_OP_SUBTRACT,
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value {
            "add" | "adicao" => Some(Self::Add),
            "subtract" | "subtracao" => Some(Self::Subtract),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BiomeNoiseLayerSpec {
    pub name: String,
    pub amplitude: f32,
    pub frequency: f32,
    pub octaves: u32,
    pub noise_type: NoiseType,
    pub op: NoiseOp,
}

impl Default for BiomeNoiseLayerSpec {
    fn default() -> Self {
        Self {
            name: "Camada".to_string(),
            amplitude: 12.0,
            frequency: 0.01,
            octaves: 3,
            noise_type: NoiseType::Simplex,
            op: NoiseOp::Add,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BiomeStructureSpawn {
    pub structure: String,
    pub chance_per_mille: u32,
    pub min_terrain_y: i32,
    pub max_terrain_y: i32,
}

impl Default for BiomeStructureSpawn {
    fn default() -> Self {
        Self {
            structure: String::new(),
            chance_per_mille: 25,
            min_terrain_y: 16,
            max_terrain_y: 64,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BiomeAsset {
    pub name: String,
    pub temperature: f32,
    pub humidity: f32,
    pub base_height: f32,
    pub ideal_height: f32,
    pub height_weight: f32,
    pub surface_block: String,
    pub subsurface_block: String,
    pub deep_block: String,
    pub subsurface_depth: u32,
    pub plant_block: Option<String>,
    pub generator: Option<String>,
    pub custom_params: Vec<f32>,
    pub layers: Vec<BiomeNoiseLayerSpec>,
    pub structures: Vec<BiomeStructureSpawn>,
    pub is_underground: bool,
    pub cave_depth: [u32; 2],
    pub cave_altitude: [i32; 2],
    pub weirdness: f32,
    pub climate_weight: f32,
    pub floor_block: Option<String>,
    pub wall_block: Option<String>,
    pub ceiling_block: Option<String>,
    pub floor_depth: u32,
    pub cave_width_scale: f32,
    pub cave_carving: bool,
    pub surface_biomes: Vec<String>,
    pub atmosphere: Option<BiomeAtmosphereSpec>,
    pub other_fields: Map<String, Value>,
}

impl BiomeAsset {
    pub fn default_new(name: String, default_block: String) -> Self {
        Self {
            name,
            temperature: 0.2,
            humidity: 0.2,
            base_height: 32.0,
            ideal_height: 0.0,
            height_weight: 0.0,
            surface_block: default_block.clone(),
            subsurface_block: default_block.clone(),
            deep_block: default_block,
            subsurface_depth: BIOME_DEFAULT_SUBSURFACE_DEPTH,
            plant_block: None,
            generator: None,
            custom_params: Vec::new(),
            layers: vec![BiomeNoiseLayerSpec::default()],
            structures: Vec::new(),
            is_underground: false,
            cave_depth: DEFAULT_CAVE_DEPTH,
            cave_altitude: DEFAULT_CAVE_ALTITUDE,
            weirdness: 0.0,
            climate_weight: 1.0,
            floor_block: None,
            wall_block: None,
            ceiling_block: None,
            floor_depth: 1,
            cave_width_scale: 1.0,
            cave_carving: true,
            surface_biomes: Vec::new(),
            atmosphere: None,
            other_fields: Map::new(),
        }
    }

    pub fn to_json_value(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("name".to_string(), json!(self.name));
        obj.insert(
            "climate".to_string(),
            if self.is_underground && self.weirdness.abs() > 1e-6 {
                json!({
                    "temperature": self.temperature,
                    "humidity": self.humidity,
                    "weirdness": self.weirdness,
                })
            } else {
                json!({ "temperature": self.temperature, "humidity": self.humidity })
            },
        );
        obj.insert("base_height".to_string(), json!(self.base_height));
        if self.ideal_height.abs() > 1e-6 || self.height_weight.abs() > 1e-6 {
            obj.insert("ideal_height".to_string(), json!(self.ideal_height));
            obj.insert("height_weight".to_string(), json!(self.height_weight));
        }
        obj.insert("surface_block".to_string(), json!(self.surface_block));
        obj.insert("subsurface_block".to_string(), json!(self.subsurface_block));
        obj.insert("deep_block".to_string(), json!(self.deep_block));
        obj.insert("subsurface_depth".to_string(), json!(self.subsurface_depth));
        if let Some(plant) = &self.plant_block
            && !plant.is_empty()
        {
            obj.insert("plant_block".to_string(), json!(plant));
        }
        if let Some(generator) = self
            .generator
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            obj.insert("generator".to_string(), json!(generator));
        }
        if !self.custom_params.is_empty() {
            obj.insert("custom_params".to_string(), json!(self.custom_params));
        }
        let layers_json: Vec<Value> = self
            .layers
            .iter()
            .map(|layer| {
                let mut m = Map::new();
                if !layer.name.trim().is_empty() {
                    m.insert("name".to_string(), json!(layer.name));
                }
                m.insert("amplitude".to_string(), json!(layer.amplitude));
                m.insert("frequency".to_string(), json!(layer.frequency));
                m.insert("octaves".to_string(), json!(layer.octaves));
                m.insert("type".to_string(), json!(layer.noise_type.as_str()));
                m.insert("op".to_string(), json!(layer.op.as_str()));
                Value::Object(m)
            })
            .collect();
        obj.insert("layers".to_string(), Value::Array(layers_json));

        if !self.structures.is_empty() {
            let structures_json: Vec<Value> = self
                .structures
                .iter()
                .map(|entry| {
                    json!({
                        "structure": entry.structure,
                        "chance_per_mille": entry.chance_per_mille,
                        "min_terrain_y": entry.min_terrain_y,
                        "max_terrain_y": entry.max_terrain_y,
                    })
                })
                .collect();
            obj.insert("structures".to_string(), Value::Array(structures_json));
        }
        if self.is_underground {
            obj.insert("underground".to_string(), json!(true));
            obj.insert(
                "depth".to_string(),
                json!({ "min": self.cave_depth[0], "max": self.cave_depth[1] }),
            );
            if self.cave_altitude != DEFAULT_CAVE_ALTITUDE {
                obj.insert(
                    "altitude".to_string(),
                    json!({ "min": self.cave_altitude[0], "max": self.cave_altitude[1] }),
                );
            }
            if (self.climate_weight - 1.0).abs() > 1e-6 {
                obj.insert("climate_weight".to_string(), json!(self.climate_weight));
            }
            if let Some(floor) = &self.floor_block
                && !floor.is_empty()
            {
                obj.insert("floor_block".to_string(), json!(floor));
            }
            if let Some(wall) = &self.wall_block
                && !wall.is_empty()
            {
                obj.insert("wall_block".to_string(), json!(wall));
            }
            if let Some(ceiling) = &self.ceiling_block
                && !ceiling.is_empty()
            {
                obj.insert("ceiling_block".to_string(), json!(ceiling));
            }
            obj.insert("floor_depth".to_string(), json!(self.floor_depth));
            if (self.cave_width_scale - 1.0).abs() > 1e-6 || !self.cave_carving {
                obj.insert(
                    "cave_modifier".to_string(),
                    json!({
                        "width_scale": self.cave_width_scale,
                        "carving": self.cave_carving,
                    }),
                );
            }
            if !self.surface_biomes.is_empty() {
                obj.insert("surface_biomes".to_string(), json!(self.surface_biomes));
            }
        }
        if let Some(atmosphere) = &self.atmosphere {
            obj.insert("atmosphere".to_string(), atmosphere.to_json_value());
        }
        for (key, value) in &self.other_fields {
            obj.insert(key.clone(), value.clone());
        }
        Value::Object(obj)
    }

    pub fn from_json_value(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "bioma JSON deve ser objeto".to_string())?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "bioma sem campo 'name'".to_string())?
            .to_string();
        let climate = obj.get("climate").and_then(Value::as_object);
        let temperature = climate
            .and_then(|c| c.get("temperature"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32;
        let humidity = climate
            .and_then(|c| c.get("humidity"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32;
        let base_height = obj
            .get("base_height")
            .and_then(Value::as_f64)
            .unwrap_or(32.0) as f32;
        let ideal_height = obj
            .get("ideal_height")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32;
        let height_weight = obj
            .get("height_weight")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32;
        let surface_block = obj
            .get("surface_block")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let subsurface_block = obj
            .get("subsurface_block")
            .and_then(Value::as_str)
            .unwrap_or(&surface_block)
            .to_string();
        let deep_block = obj
            .get("deep_block")
            .and_then(Value::as_str)
            .unwrap_or(&subsurface_block)
            .to_string();
        let subsurface_depth = obj
            .get("subsurface_depth")
            .and_then(Value::as_u64)
            .unwrap_or(BIOME_DEFAULT_SUBSURFACE_DEPTH as u64) as u32;
        let plant_block = obj
            .get("plant_block")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let generator = obj
            .get("generator")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let custom_params = obj
            .get("custom_params")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_f64().map(|n| n as f32))
                    .collect()
            })
            .unwrap_or_default();

        let mut layers = Vec::new();
        if let Some(layers_array) = obj.get("layers").and_then(Value::as_array) {
            for (layer_idx, item) in layers_array.iter().enumerate() {
                if let Some(layer_obj) = item.as_object() {
                    let layer_name = layer_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("Camada {}", layer_idx + 1));
                    let amplitude = layer_obj
                        .get("amplitude")
                        .and_then(Value::as_f64)
                        .unwrap_or(10.0) as f32;
                    let frequency = layer_obj
                        .get("frequency")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.01) as f32;
                    let octaves = layer_obj
                        .get("octaves")
                        .and_then(Value::as_u64)
                        .unwrap_or(1)
                        .clamp(1, 8) as u32;
                    let noise_type = layer_obj
                        .get("type")
                        .and_then(Value::as_str)
                        .and_then(NoiseType::from_str)
                        .unwrap_or(NoiseType::Simplex);
                    let op = layer_obj
                        .get("op")
                        .and_then(Value::as_str)
                        .and_then(NoiseOp::from_str)
                        .unwrap_or(NoiseOp::Add);
                    layers.push(BiomeNoiseLayerSpec {
                        name: layer_name,
                        amplitude,
                        frequency,
                        octaves,
                        noise_type,
                        op,
                    });
                }
            }
        }

        let mut structures = Vec::new();
        if let Some(structures_array) = obj.get("structures").and_then(Value::as_array) {
            for item in structures_array {
                if let Some(entry_obj) = item.as_object() {
                    let structure = entry_obj
                        .get("structure")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let chance_per_mille = entry_obj
                        .get("chance_per_mille")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .min(1000) as u32;
                    let min_terrain_y = entry_obj
                        .get("min_terrain_y")
                        .and_then(Value::as_i64)
                        .unwrap_or(1) as i32;
                    let max_terrain_y = entry_obj
                        .get("max_terrain_y")
                        .and_then(Value::as_i64)
                        .unwrap_or(32767) as i32;
                    structures.push(BiomeStructureSpawn {
                        structure,
                        chance_per_mille,
                        min_terrain_y,
                        max_terrain_y,
                    });
                }
            }
        }

        Ok(Self {
            name,
            temperature,
            humidity,
            base_height,
            ideal_height,
            height_weight,
            surface_block,
            subsurface_block,
            deep_block,
            subsurface_depth,
            plant_block,
            generator,
            custom_params,
            layers,
            structures,
            is_underground: obj
                .get("underground")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            cave_depth: std::array::from_fn(|side| {
                obj.get("depth")
                    .and_then(|depth| depth.get(["min", "max"][side]))
                    .and_then(Value::as_f64)
                    .map_or(DEFAULT_CAVE_DEPTH[side], |depth| {
                        (depth.max(0.0) as u32).min(DEFAULT_CAVE_DEPTH[1])
                    })
            }),
            cave_altitude: std::array::from_fn(|side| {
                obj.get("altitude")
                    .and_then(|alt| alt.get(["min", "max"][side]))
                    .and_then(Value::as_f64)
                    .map_or(DEFAULT_CAVE_ALTITUDE[side], |alt| alt as i32)
            }),
            weirdness: climate
                .and_then(|c| c.get("weirdness"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0) as f32,
            climate_weight: obj
                .get("climate_weight")
                .and_then(Value::as_f64)
                .unwrap_or(1.0) as f32,
            floor_block: obj
                .get("floor_block")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            wall_block: obj
                .get("wall_block")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            ceiling_block: obj
                .get("ceiling_block")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            floor_depth: obj
                .get("floor_depth")
                .and_then(Value::as_u64)
                .unwrap_or(1) as u32,
            cave_width_scale: obj
                .get("cave_modifier")
                .and_then(|m| m.get("width_scale"))
                .and_then(Value::as_f64)
                .unwrap_or(1.0) as f32,
            cave_carving: obj
                .get("cave_modifier")
                .and_then(|m| m.get("carving"))
                .and_then(Value::as_bool)
                .unwrap_or(true),
            surface_biomes: obj
                .get("surface_biomes")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            atmosphere: obj
                .get("atmosphere")
                .map(|atmosphere| BiomeAtmosphereSpec::from_json_value(atmosphere, base_height)),
            other_fields: unknown_fields(obj, &BIOME_FIELDS),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructureSerializationMode {
    LayersY,
    Voxels,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StaticStructureAsset {
    pub name: String,
    pub handler: Option<String>,
    pub size: [u32; 3],
    pub anchor_offset: [i32; 3],
    pub random_yaw: bool,
    pub events: Vec<String>,
    pub tick_interval_ms: u32,
    pub carve_air: bool,
    pub weathering: bool,
    pub terrain_fit: Option<TerrainFitSpec>,
    pub roads: Option<StructureRoadSpec>,
    pub serialization_mode: StructureSerializationMode,
    pub voxels: Vec<Option<String>>,
    pub custom_components: BTreeMap<String, Value>,
    pub other_fields: Map<String, Value>,
}

impl StaticStructureAsset {
    pub fn default_new(name: String, size: [u32; 3]) -> Self {
        let clamped = [
            size[0].clamp(1, MAX_STRUCTURE_EXTENT_XZ),
            size[1].clamp(1, MAX_STRUCTURE_EXTENT_Y),
            size[2].clamp(1, MAX_STRUCTURE_EXTENT_XZ),
        ];
        let total = (clamped[0] as usize) * (clamped[1] as usize) * (clamped[2] as usize);
        Self {
            name,
            handler: None,
            size: clamped,
            anchor_offset: [-(clamped[0] as i32 / 2), 0, -(clamped[2] as i32 / 2)],
            random_yaw: true,
            events: Vec::new(),
            tick_interval_ms: 0,
            carve_air: false,
            weathering: false,
            terrain_fit: None,
            roads: None,
            serialization_mode: StructureSerializationMode::LayersY,
            voxels: vec![None; total],
            custom_components: BTreeMap::new(),
            other_fields: Map::new(),
        }
    }

    pub fn linear_index(&self, x: u32, y: u32, z: u32) -> Option<usize> {
        if x < self.size[0] && y < self.size[1] && z < self.size[2] {
            Some(
                ((y as usize) * (self.size[2] as usize) + (z as usize)) * (self.size[0] as usize)
                    + (x as usize),
            )
        } else {
            None
        }
    }

    pub fn get(&self, x: i32, y: i32, z: i32) -> Option<&str> {
        if x < 0 || y < 0 || z < 0 {
            return None;
        }
        let index = self.linear_index(x as u32, y as u32, z as u32)?;
        self.voxels.get(index).and_then(|v| v.as_deref())
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, block: Option<String>) -> bool {
        if x < 0 || y < 0 || z < 0 {
            return false;
        }
        let Some(index) = self.linear_index(x as u32, y as u32, z as u32) else {
            return false;
        };
        if self.voxels[index] == block {
            return false;
        }
        self.voxels[index] = block;
        true
    }

    pub fn resize_preserving_voxels(&mut self, new_size: [u32; 3]) {
        let clamped = [
            new_size[0].clamp(1, MAX_STRUCTURE_EXTENT_XZ),
            new_size[1].clamp(1, MAX_STRUCTURE_EXTENT_Y),
            new_size[2].clamp(1, MAX_STRUCTURE_EXTENT_XZ),
        ];
        if clamped == self.size {
            return;
        }
        let total = (clamped[0] as usize) * (clamped[1] as usize) * (clamped[2] as usize);
        let mut next = vec![None; total];
        let copy_x = self.size[0].min(clamped[0]);
        let copy_y = self.size[1].min(clamped[1]);
        let copy_z = self.size[2].min(clamped[2]);
        for y in 0..copy_y {
            for z in 0..copy_z {
                for x in 0..copy_x {
                    if let Some(old_idx) = self.linear_index(x, y, z) {
                        let new_idx = ((y as usize) * (clamped[2] as usize) + (z as usize))
                            * (clamped[0] as usize)
                            + (x as usize);
                        next[new_idx] = self.voxels[old_idx].clone();
                    }
                }
            }
        }
        self.size = clamped;
        self.voxels = next;
    }

    pub fn to_json_value(&self) -> Value {
        let mut obj = self.other_fields.clone();
        obj.insert("name".to_string(), json!(self.name));
        obj.insert("kind".to_string(), json!("static"));
        if let Some(handler) = self
            .handler
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            obj.insert("handler".to_string(), json!(handler));
        }
        obj.insert("random_yaw".to_string(), json!(self.random_yaw));
        obj.insert("size".to_string(), json!(self.size));
        obj.insert("anchor_offset".to_string(), json!(self.anchor_offset));
        if !self.events.is_empty() {
            obj.insert("events".to_string(), json!(self.events));
        }
        if self.tick_interval_ms > 0 {
            obj.insert("tick_interval_ms".to_string(), json!(self.tick_interval_ms));
        }
        if self.carve_air {
            obj.insert("carve_air".to_string(), json!(true));
        }
        if self.weathering {
            obj.insert("weathering".to_string(), json!(true));
        }
        if let Some(ref terrain_fit) = self.terrain_fit
            && let Ok(val) = serde_json::to_value(terrain_fit)
        {
            obj.insert("terrain_fit".to_string(), val);
        }
        if let Some(ref roads) = self.roads
            && let Ok(val) = serde_json::to_value(roads)
        {
            obj.insert("roads".to_string(), val);
        }
        if !self.custom_components.is_empty() {
            let mut comps_map = Map::new();
            for (k, v) in &self.custom_components {
                comps_map.insert(k.clone(), v.clone());
            }
            obj.insert("components".to_string(), Value::Object(comps_map));
        }

        let mut unique_blocks = BTreeSet::new();
        for block_name in self.voxels.iter().flatten() {
            unique_blocks.insert(block_name.clone());
        }

        let use_layers = self.serialization_mode == StructureSerializationMode::LayersY
            && unique_blocks.len() <= 52;
        if use_layers {
            const SYMBOLS: &[u8] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
            let mut palette = Map::new();
            palette.insert(".".to_string(), json!("core:air"));
            let mut block_to_symbol: BTreeMap<String, char> = BTreeMap::new();
            for (idx, block_name) in unique_blocks.iter().enumerate() {
                let symbol = SYMBOLS[idx % SYMBOLS.len()] as char;
                palette.insert(symbol.to_string(), json!(block_name));
                block_to_symbol.insert(block_name.clone(), symbol);
            }
            obj.insert("palette".to_string(), Value::Object(palette));

            let mut layers_y = Vec::with_capacity(self.size[1] as usize);
            for y in 0..self.size[1] {
                let mut rows_z = Vec::with_capacity(self.size[2] as usize);
                for z in 0..self.size[2] {
                    let mut row = String::with_capacity(self.size[0] as usize);
                    for x in 0..self.size[0] {
                        let sym = self
                            .get(x as i32, y as i32, z as i32)
                            .and_then(|b| block_to_symbol.get(b).copied())
                            .unwrap_or('.');
                        row.push(sym);
                    }
                    rows_z.push(Value::String(row));
                }
                layers_y.push(Value::Array(rows_z));
            }
            obj.insert("layers_y".to_string(), Value::Array(layers_y));
        } else {
            let mut voxel_entries = Vec::new();
            for y in 0..self.size[1] {
                for z in 0..self.size[2] {
                    for x in 0..self.size[0] {
                        if let Some(block_name) = self.get(x as i32, y as i32, z as i32) {
                            voxel_entries.push(json!({
                                "pos": [x, y, z],
                                "block": block_name,
                            }));
                        }
                    }
                }
            }
            obj.insert("voxels".to_string(), Value::Array(voxel_entries));
        }

        Value::Object(obj)
    }

    pub fn from_json_value(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "estrutura JSON deve ser objeto".to_string())?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "estrutura sem 'name'".to_string())?
            .to_string();
        let handler = obj
            .get("handler")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let size = parse_uvec3(obj.get("size"))
            .ok_or_else(|| "estrutura static sem 'size' valido".to_string())?;
        let anchor_offset = parse_ivec3(obj.get("anchor_offset")).unwrap_or([0, 0, 0]);
        let random_yaw = obj
            .get("random_yaw")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let events = obj
            .get("events")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let tick_interval_ms = obj
            .get("tick_interval_ms")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let carve_air = obj
            .get("carve_air")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let weathering = obj
            .get("weathering")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let terrain_fit: Option<TerrainFitSpec> = obj
            .get("terrain_fit")
            .and_then(|val| serde_json::from_value(val.clone()).ok());
        let roads: Option<StructureRoadSpec> = obj
            .get("roads")
            .and_then(|val| serde_json::from_value(val.clone()).ok());

        let mut palette: BTreeMap<String, String> = BTreeMap::new();
        if let Some(pal_obj) = obj.get("palette").and_then(Value::as_object) {
            for (key, val) in pal_obj {
                if let Some(block) = val.as_str() {
                    palette.insert(key.clone(), block.to_string());
                }
            }
        }

        let mut asset = Self::default_new(name, size);
        asset.other_fields = unknown_fields(obj, &STATIC_STRUCTURE_FIELDS);
        asset.custom_components = obj
            .get("components")
            .and_then(Value::as_object)
            .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        asset.handler = handler;
        asset.anchor_offset = anchor_offset;
        asset.random_yaw = random_yaw;
        asset.events = events;
        asset.tick_interval_ms = tick_interval_ms;
        asset.carve_air = carve_air;
        asset.weathering = weathering;
        asset.terrain_fit = terrain_fit;
        asset.roads = roads;

        if let Some(layers) = obj.get("layers_y").and_then(Value::as_array) {
            asset.serialization_mode = StructureSerializationMode::LayersY;
            for (y, layer_val) in layers.iter().enumerate() {
                if let Some(rows) = layer_val.as_array() {
                    for (z, row_val) in rows.iter().enumerate() {
                        if let Some(row_str) = row_val.as_str() {
                            for (x, ch) in row_str.chars().enumerate() {
                                if ch == '.' || ch == ' ' {
                                    continue;
                                }
                                let sym = ch.to_string();
                                let resolved = palette.get(&sym).cloned().unwrap_or(sym);
                                if !is_air_name(&resolved) {
                                    asset.set(x as i32, y as i32, z as i32, Some(resolved));
                                }
                            }
                        } else if let Some(cells) = row_val.as_array() {
                            for (x, cell) in cells.iter().enumerate() {
                                if let Some(tok) = cell.as_str() {
                                    let resolved = palette
                                        .get(tok)
                                        .cloned()
                                        .unwrap_or_else(|| tok.to_string());
                                    if !is_air_name(&resolved) {
                                        asset.set(x as i32, y as i32, z as i32, Some(resolved));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } else if let Some(voxels) = obj.get("voxels").and_then(Value::as_array) {
            asset.serialization_mode = StructureSerializationMode::Voxels;
            for entry in voxels {
                if let Some(e) = entry.as_object() {
                    let pos = if let Some(p) = parse_ivec3(e.get("pos")) {
                        p
                    } else {
                        [
                            e.get("x").and_then(Value::as_i64).unwrap_or(0) as i32,
                            e.get("y").and_then(Value::as_i64).unwrap_or(0) as i32,
                            e.get("z").and_then(Value::as_i64).unwrap_or(0) as i32,
                        ]
                    };
                    if let Some(tok) = e.get("block").and_then(Value::as_str) {
                        let resolved = palette.get(tok).cloned().unwrap_or_else(|| tok.to_string());
                        if !is_air_name(&resolved) {
                            asset.set(pos[0], pos[1], pos[2], Some(resolved));
                        }
                    }
                }
            }
        }

        Ok(asset)
    }
}

#[derive(Clone, Debug)]
pub struct TextureAsset {
    pub logical_name: String,
    pub png_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub rgba_pixels: Vec<u8>,
    pub average_rgba: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct MeshAsset {
    pub logical_path: String,
    pub raw_bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct RawJsonFile {
    pub relative_path: String,
    pub content: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationSeverity {
    Error,
    Warning,
}

#[derive(Clone, Debug)]
pub struct ValidationIssue {
    pub severity: ValidationSeverity,
    pub scope: String,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptLanguage {
    Rust,
    C,
}

impl ScriptLanguage {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Rust => "rs",
            Self::C => "c",
        }
    }

    pub fn tree_sitter_name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::C => "c",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Rust => "RS",
            Self::C => "C",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptAsset {
    pub name: String,
    pub language: ScriptLanguage,
    pub source: String,
    pub wasm_bytes: Option<Vec<u8>>,
    pub last_compile_log: String,
    pub last_compile_ok: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProceduralStructureAsset {
    pub name: String,
    pub handler: String,
    pub random_yaw: bool,
    pub events: Vec<String>,
    pub tick_interval_ms: u32,
    pub carve_air: bool,
    pub weathering: bool,
    pub terrain_fit: Option<TerrainFitSpec>,
    pub roads: Option<StructureRoadSpec>,
    pub max_extents: [u32; 3],
    pub anchor_offset: [i32; 3],
    pub palette: BTreeMap<String, String>,
    pub params: BTreeMap<String, f32>,
    pub custom_components: BTreeMap<String, Value>,
    pub other_fields: Map<String, Value>,
}

impl ProceduralStructureAsset {
    pub fn default_for_script(name: String, handler: String, default_block: String) -> Self {
        let mut palette = BTreeMap::new();
        palette.insert("main".to_string(), default_block);
        let mut params = BTreeMap::new();
        params.insert("height".to_string(), 6.0);
        Self {
            name,
            handler,
            random_yaw: true,
            events: Vec::new(),
            tick_interval_ms: 0,
            carve_air: false,
            weathering: false,
            terrain_fit: None,
            roads: None,
            max_extents: [16, 32, 16],
            anchor_offset: [0, 0, 0],
            palette,
            params,
            custom_components: BTreeMap::new(),
            other_fields: Map::new(),
        }
    }

    pub fn to_json_value(&self) -> Value {
        let mut obj = self.other_fields.clone();
        obj.insert("name".to_string(), json!(self.name));
        obj.insert("kind".to_string(), json!("procedural"));
        obj.insert("handler".to_string(), json!(self.handler));
        obj.insert("random_yaw".to_string(), json!(self.random_yaw));
        obj.insert("events".to_string(), json!(self.events));
        if self.tick_interval_ms > 0 {
            obj.insert("tick_interval_ms".to_string(), json!(self.tick_interval_ms));
        }
        if self.carve_air {
            obj.insert("carve_air".to_string(), json!(true));
        }
        if self.weathering {
            obj.insert("weathering".to_string(), json!(true));
        }
        if let Some(ref terrain_fit) = self.terrain_fit
            && let Ok(val) = serde_json::to_value(terrain_fit)
        {
            obj.insert("terrain_fit".to_string(), val);
        }
        if let Some(ref roads) = self.roads
            && let Ok(val) = serde_json::to_value(roads)
        {
            obj.insert("roads".to_string(), val);
        }
        if !self.custom_components.is_empty() {
            let mut comps_map = Map::new();
            for (k, v) in &self.custom_components {
                comps_map.insert(k.clone(), v.clone());
            }
            obj.insert("components".to_string(), Value::Object(comps_map));
        }
        obj.insert("max_extents".to_string(), json!(self.max_extents));
        obj.insert("anchor_offset".to_string(), json!(self.anchor_offset));
        let mut palette_map = Map::new();
        for (key, value) in &self.palette {
            palette_map.insert(key.clone(), json!(value));
        }
        obj.insert("palette".to_string(), Value::Object(palette_map));
        let mut params_map = Map::new();
        for (key, value) in &self.params {
            params_map.insert(key.clone(), json!(value));
        }
        obj.insert("params".to_string(), Value::Object(params_map));
        if !self.custom_components.is_empty() {
            let mut comps_map = Map::new();
            for (k, v) in &self.custom_components {
                comps_map.insert(k.clone(), v.clone());
            }
            obj.insert("components".to_string(), Value::Object(comps_map));
        }
        Value::Object(obj)
    }

    pub fn from_json_value(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "estrutura procedural JSON deve ser objeto".to_string())?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "estrutura procedural sem 'name'".to_string())?
            .to_string();
        let handler = obj
            .get("handler")
            .and_then(Value::as_str)
            .ok_or_else(|| "estrutura procedural sem 'handler'".to_string())?
            .to_string();
        let max_extents = parse_uvec3(obj.get("max_extents")).unwrap_or([16, 32, 16]);
        let anchor_offset = parse_ivec3(obj.get("anchor_offset")).unwrap_or([0, 0, 0]);
        let random_yaw = obj
            .get("random_yaw")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let events = obj
            .get("events")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let tick_interval_ms = obj
            .get("tick_interval_ms")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let carve_air = obj
            .get("carve_air")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let weathering = obj
            .get("weathering")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let terrain_fit: Option<TerrainFitSpec> = obj
            .get("terrain_fit")
            .and_then(|val| serde_json::from_value(val.clone()).ok());
        let roads: Option<StructureRoadSpec> = obj
            .get("roads")
            .and_then(|val| serde_json::from_value(val.clone()).ok());
        let mut palette = BTreeMap::new();
        if let Some(pal_obj) = obj.get("palette").and_then(Value::as_object) {
            for (key, val) in pal_obj {
                if let Some(block) = val.as_str() {
                    palette.insert(key.clone(), block.to_string());
                }
            }
        }
        let mut params = BTreeMap::new();
        if let Some(params_obj) = obj.get("params").and_then(Value::as_object) {
            for (key, val) in params_obj {
                if let Some(number) = val.as_f64() {
                    params.insert(key.clone(), number as f32);
                }
            }
        }
        let custom_components = obj
            .get("components")
            .and_then(Value::as_object)
            .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        Ok(Self {
            name,
            handler,
            random_yaw,
            events,
            tick_interval_ms,
            carve_air,
            weathering,
            terrain_fit,
            roads,
            max_extents,
            anchor_offset,
            palette,
            params,
            custom_components,
            other_fields: unknown_fields(obj, &PROCEDURAL_STRUCTURE_FIELDS),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldgenScriptAsset {
    pub name: String,
    pub source: String,
    pub last_validate_log: String,
    pub last_validate_ok: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldgenGraphAsset {
    pub name: String,
    pub document: NoiseGraphDocument,
    pub dirty: bool,
}

#[derive(Clone, Debug)]
pub struct PassthroughFile {
    pub kind: VmodEntryKind,
    pub relative_path: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct DependencyAssets {
    pub available: BTreeSet<String>,
    pub textures: BTreeMap<String, TextureAsset>,
    pub vmeshes: BTreeMap<String, MeshAsset>,
    pub json_meshes: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub struct ModProject {
    pub manifest: ModManifest,
    pub blocks: Vec<BlockAsset>,
    pub biomes: Vec<BiomeAsset>,
    pub static_structures: Vec<StaticStructureAsset>,
    pub procedural_structures: Vec<ProceduralStructureAsset>,
    pub wfc_structures: Vec<WfcStructureAsset>,
    pub scripts: Vec<ScriptAsset>,
    pub ecs_scripts: Vec<ScriptAsset>,
    pub ecs_components: Vec<ComponentSchemaAsset>,
    pub ecs_systems: Vec<SystemSchemaAsset>,
    pub dependency_ecs_components: Vec<ComponentSchemaAsset>,
    pub worldgen_scripts: Vec<WorldgenScriptAsset>,
    pub worldgen_graphs: Vec<WorldgenGraphAsset>,
    pub mob_definitions: BTreeMap<String, String>,
    pub mob_rigs: BTreeMap<String, String>,
    pub blockbench_models: BTreeMap<String, String>,
    pub(crate) folders: ProjectFolders,
    pub raw_other_structures: Vec<RawJsonFile>,
    pub raw_overrides: Vec<RawJsonFile>,
    pub raw_emitters: Vec<RawJsonFile>,
    pub raw_particles: Vec<RawJsonFile>,
    pub raw_fluids: Vec<RawJsonFile>,
    pub(crate) vegetation: Vec<VegetationAsset>,
    pub(crate) ores: Vec<OreAsset>,
    pub(crate) sounds: Vec<AudioAsset>,
    pub(crate) sound_samples: Vec<SoundSampleAsset>,
    pub raw_json_meshes: Vec<RawJsonFile>,
    pub passthrough_files: Vec<PassthroughFile>,
    pub dependency_assets: DependencyAssets,
    pub(crate) disk_index: DiskIndex,
    pub textures: BTreeMap<String, TextureAsset>,
    pub vmeshes: BTreeMap<String, MeshAsset>,
    pub dirty: bool,
    pub source_path: Option<PathBuf>,
}

impl ModProject {
    pub fn all_component_catalog(&self) -> Vec<ComponentSchemaAsset> {
        let mut catalog = Vec::new();
        let mut seen = BTreeSet::new();
        for comp in &self.ecs_components {
            if seen.insert(comp.id.clone()) {
                catalog.push(comp.clone());
            }
        }
        for comp in &self.dependency_ecs_components {
            if seen.insert(comp.id.clone()) {
                catalog.push(comp.clone());
            }
        }
        for comp in native_component_catalog() {
            if seen.insert(comp.id.clone()) {
                catalog.push(comp);
            }
        }
        catalog
    }

    pub fn all_system_catalog(&self) -> Vec<SystemSchemaAsset> {
        let mut catalog = Vec::new();
        let mut seen = BTreeSet::new();
        for sys in &self.ecs_systems {
            if seen.insert(sys.id.clone()) {
                let mut item = sys.clone();
                item.origin = ComponentOrigin::Local;
                catalog.push(item);
            }
        }
        for sys in native_system_catalog() {
            if seen.insert(sys.id.clone()) {
                catalog.push(sys);
            }
        }
        catalog
    }

    pub fn find_component_schema(&self, component_id: &str) -> Option<ComponentSchemaAsset> {
        self.all_component_catalog()
            .into_iter()
            .find(|comp| comp.id == component_id)
    }

    pub fn component_usages(&self, component_id: &str) -> Vec<String> {
        let mut usages = Vec::new();
        for block in &self.blocks {
            if block.custom_components.contains_key(component_id) {
                usages.push(format!("bloco:{}", block.name));
            }
        }
        for structure in &self.static_structures {
            if structure.custom_components.contains_key(component_id) {
                usages.push(format!("estrutura:{}", structure.name));
            }
        }
        for structure in &self.procedural_structures {
            if structure.custom_components.contains_key(component_id) {
                usages.push(format!("estrutura:{}", structure.name));
            }
        }
        for (mob_name, raw_json) in &self.mob_definitions {
            if parse_mob_custom_components(raw_json).contains_key(component_id) {
                usages.push(format!("mob:{mob_name}"));
            }
        }
        for system in &self.ecs_systems {
            if system
                .query
                .iter()
                .any(|col| col.component == component_id)
            {
                usages.push(format!("sistema:{}", system.id));
            }
        }
        usages
    }

    pub fn is_dense_terrain_block(&self, block_name: &str) -> bool {
        let short = strip_mod_prefix(block_name, &self.manifest.id);
        for biome in &self.biomes {
            if strip_mod_prefix(&biome.surface_block, &self.manifest.id) == short
                || strip_mod_prefix(&biome.subsurface_block, &self.manifest.id) == short
                || strip_mod_prefix(&biome.deep_block, &self.manifest.id) == short
            {
                return true;
            }
        }
        false
    }

    pub fn new_starter() -> Self {
        let mut textures = BTreeMap::new();
        textures.insert(
            "pedra".to_string(),
            create_solid_texture("pedra", [140, 145, 152, 255]),
        );
        textures.insert(
            "grama".to_string(),
            create_solid_texture("grama", [92, 168, 76, 255]),
        );
        textures.insert(
            "terra".to_string(),
            create_solid_texture("terra", [136, 98, 66, 255]),
        );

        let blocks = vec![
            BlockAsset::default_new("grama".to_string(), "grama".to_string()),
            BlockAsset::default_new("terra".to_string(), "terra".to_string()),
            BlockAsset::default_new("pedra".to_string(), "pedra".to_string()),
        ];
        let mut manifest = ModManifest::default();
        manifest.block_order = blocks.iter().map(|b| b.name.clone()).collect();

        let mut structure = StaticStructureAsset::default_new("pilar_pedra".to_string(), [3, 4, 3]);
        for y in 0..4 {
            structure.set(1, y, 1, Some("pedra".to_string()));
        }

        let mut biome = BiomeAsset::default_new("planicies".to_string(), "grama".to_string());
        biome.subsurface_block = "terra".to_string();
        biome.deep_block = "pedra".to_string();
        biome.structures.push(BiomeStructureSpawn {
            structure: "pilar_pedra".to_string(),
            chance_per_mille: 20,
            min_terrain_y: 20,
            max_terrain_y: 64,
        });

        Self {
            manifest,
            blocks,
            biomes: vec![biome],
            static_structures: vec![structure],
            procedural_structures: Vec::new(),
            wfc_structures: Vec::new(),
            scripts: Vec::new(),
            ecs_scripts: Vec::new(),
            ecs_components: Vec::new(),
            ecs_systems: Vec::new(),
            dependency_ecs_components: Vec::new(),
            worldgen_scripts: Vec::new(),
            worldgen_graphs: Vec::new(),
            mob_definitions: BTreeMap::new(),
            mob_rigs: BTreeMap::new(),
            blockbench_models: BTreeMap::new(),
            folders: ProjectFolders::default(),
            raw_other_structures: Vec::new(),
            raw_overrides: Vec::new(),
            raw_emitters: Vec::new(),
            raw_particles: Vec::new(),
            raw_fluids: Vec::new(),
            vegetation: Vec::new(),
            ores: Vec::new(),
            sounds: Vec::new(),
            sound_samples: Vec::new(),
            raw_json_meshes: Vec::new(),
            passthrough_files: Vec::new(),
            dependency_assets: DependencyAssets::default(),
            disk_index: DiskIndex::default(),
            textures,
            vmeshes: BTreeMap::new(),
            dirty: false,
            source_path: None,
        }
    }

    pub fn sync_block_order(&mut self) {
        let current_names: BTreeSet<String> = self.blocks.iter().map(|b| b.name.clone()).collect();
        self.manifest
            .block_order
            .retain(|name| current_names.contains(name));
        for block in &self.blocks {
            if !self.manifest.block_order.contains(&block.name) {
                self.manifest.block_order.push(block.name.clone());
            }
        }
    }

    pub fn detected_biome_generators(&self) -> Vec<String> {
        let mut found = BTreeSet::new();
        for script in &self.worldgen_scripts {
            let (generators, _) = extract_slang_implementations(&script.source);
            for struct_name in generators {
                found.insert(format!("{}:{}", self.manifest.id, struct_name));
            }
        }
        found.into_iter().collect()
    }

    pub fn all_structure_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .static_structures
            .iter()
            .map(|s| s.name.clone())
            .collect();
        for procedural in &self.procedural_structures {
            names.push(procedural.name.clone());
        }
        names.extend(self.wfc_structures.iter().map(|area| area.name.clone()));
        for raw in &self.raw_other_structures {
            if let Ok(val) = serde_json::from_str::<Value>(&raw.content)
                && let Some(name) = val.get("name").and_then(Value::as_str)
            {
                names.push(name.to_string());
            }
        }
        names
    }

    pub fn find_block(&self, block_name: &str) -> Option<&BlockAsset> {
        let stripped = strip_mod_prefix(block_name, &self.manifest.id);
        self.blocks.iter().find(|b| b.name == stripped)
    }

    pub fn find_texture(&self, reference: &str) -> Option<&TextureAsset> {
        match reference.split_once(':') {
            Some((namespace, name)) if namespace != self.manifest.id => {
                let short = name
                    .trim_start_matches("textures/")
                    .trim_end_matches(".png");
                self.dependency_assets
                    .textures
                    .get(&format!("{namespace}:{short}"))
            }
            qualified => {
                let name = qualified.map_or(reference, |(_, name)| name);
                self.textures.get(name).or_else(|| {
                    self.textures.get(
                        name.trim_start_matches("textures/")
                            .trim_end_matches(".png"),
                    )
                })
            }
        }
    }

    pub fn find_mesh(&self, reference: &str) -> Option<&MeshAsset> {
        let (namespace, name) = match reference.split_once(':') {
            Some((namespace, name)) => (Some(namespace), name),
            None => (None, reference),
        };
        let path = if name.ends_with(".vmesh") {
            name.to_string()
        } else {
            format!("meshes/{name}.vmesh")
        };
        match namespace {
            Some(namespace) if namespace != self.manifest.id => self
                .dependency_assets
                .vmeshes
                .get(&format!("{namespace}:{path}")),
            _ => self.vmeshes.get(&path),
        }
    }

    pub(crate) fn has_mesh(&self, reference: &str) -> bool {
        if !reference.ends_with(".json") {
            return self.find_mesh(reference).is_some();
        }
        match reference.split_once(':') {
            Some((namespace, _)) if namespace != self.manifest.id => {
                self.dependency_assets.json_meshes.contains(reference)
            }
            Some((_, path)) => self.has_own_json_mesh(path),
            None => self.has_own_json_mesh(reference),
        }
    }

    fn has_own_json_mesh(&self, path: &str) -> bool {
        self.raw_json_meshes
            .iter()
            .any(|mesh| mesh.relative_path == path)
    }

    fn is_unverifiable_reference(&self, reference: &str) -> bool {
        reference.split_once(':').is_some_and(|(namespace, _)| {
            self.manifest
                .dependencies
                .iter()
                .any(|dependency| dependency == namespace)
                && !self.dependency_assets.available.contains(namespace)
        })
    }

    pub fn block_preview_color(&self, block_name: &str) -> [f32; 4] {
        if let Some(block) = self.find_block(block_name)
            && let Some(tex) = self.find_texture(&block.texture.primary().name)
        {
            return tex.average_rgba;
        }
        let hash = vox_vpack::fnv1a_64(block_name.as_bytes());
        let r = 0.35 + ((hash & 0xFF) as f32 / 255.0) * 0.55;
        let g = 0.35 + (((hash >> 8) & 0xFF) as f32 / 255.0) * 0.55;
        let b = 0.35 + (((hash >> 16) & 0xFF) as f32 / 255.0) * 0.55;
        [r, g, b, 1.0]
    }
}

pub fn validate_project(project: &ModProject) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    if !is_valid_mod_id(&project.manifest.id) {
        issues.push(ValidationIssue {
            severity: ValidationSeverity::Error,
            scope: "manifest".to_string(),
            message: format!(
                "mod.id '{}' invalido (use [a-z0-9_], 1..64 chars, diferente de 'builtin')",
                project.manifest.id
            ),
        });
    }
    if project.manifest.version.trim().is_empty() {
        issues.push(ValidationIssue {
            severity: ValidationSeverity::Error,
            scope: "manifest".to_string(),
            message: "manifest.version obrigatorio".to_string(),
        });
    }

    let sheet_names: BTreeSet<&str> = project
        .blocks
        .iter()
        .flat_map(|block| block.texture.faces())
        .filter(|face| face.animation.is_some())
        .filter_map(|face| project.find_texture(&face.name))
        .map(|sheet| sheet.logical_name.as_str())
        .collect();
    let mut expected_tex_dims: Option<(u32, u32)> = None;
    for (name, tex) in &project.textures {
        if tex.width == 0
            || tex.height == 0
            || tex.width > MAX_ASSET_TEXTURE_DIM
            || tex.height > MAX_ASSET_TEXTURE_DIM
        {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("texture:{name}"),
                message: format!(
                    "dimensoes {}x{} fora do limite 1..={}",
                    tex.width, tex.height, MAX_ASSET_TEXTURE_DIM
                ),
            });
        }
        if sheet_names.contains(tex.logical_name.as_str()) {
            continue;
        }
        if let Some((w, h)) = expected_tex_dims {
            if w != tex.width || h != tex.height {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Warning,
                    scope: format!("texture:{name}"),
                    message: format!(
                        "dimensoes {}x{} diferem das demais texturas ({}x{})",
                        tex.width, tex.height, w, h
                    ),
                });
            }
        } else {
            expected_tex_dims = Some((tex.width, tex.height));
        }
    }

    let mut block_names = BTreeSet::new();
    for block in &project.blocks {
        if block.name.trim().is_empty() || block.name.contains(':') {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("block:{}", block.name),
                message: "nome de bloco vazio ou contendo ':'".to_string(),
            });
        } else if !block_names.insert(block.name.clone()) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("block:{}", block.name),
                message: format!("bloco '{}' duplicado", block.name),
            });
        }
        if let BlockMeshSpec::Vmesh(path) = &block.mesh
            && !project.has_mesh(path)
        {
            issues.push(missing_resource_issue(project, block, "malha", path));
        }
        let mut checked_sheets = BTreeSet::new();
        for face in block.texture.faces() {
            if face.name.is_empty() {
                continue;
            }
            match (project.find_texture(&face.name), &face.animation) {
                (None, _) => {
                    issues.push(missing_resource_issue(project, block, "textura", &face.name));
                }
                (Some(sheet), Some(animation)) if checked_sheets.insert(face) => {
                    if let Err(error) = animation.layout(sheet.width, sheet.height) {
                        issues.push(ValidationIssue {
                            severity: ValidationSeverity::Error,
                            scope: format!("block:{}", block.name),
                            message: format!("textura animada '{}': {error}", face.name),
                        });
                    }
                }
                _ => {}
            }
        }
    }

    let all_structures: BTreeSet<String> = project.all_structure_names().into_iter().collect();
    let mut biome_names = BTreeSet::new();
    for biome in &project.biomes {
        if biome.name.trim().is_empty() || !biome_names.insert(biome.name.clone()) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("biome:{}", biome.name),
                message: "nome de bioma vazio ou duplicado".to_string(),
            });
        }
        if !(-1.0..=1.0).contains(&biome.temperature) || !(-1.0..=1.0).contains(&biome.humidity) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("biome:{}", biome.name),
                message: "temperatura e umidade devem estar em [-1, 1]".to_string(),
            });
        }
        for (layer_idx, layer) in biome.layers.iter().enumerate() {
            if !(1..=8).contains(&layer.octaves) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("biome:{}", biome.name),
                    message: format!(
                        "layer[{}].octaves={} fora de 1..=8",
                        layer_idx, layer.octaves
                    ),
                });
            }
        }
        for spawn in &biome.structures {
            if spawn.chance_per_mille > 1000 {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("biome:{}", biome.name),
                    message: format!("chance_per_mille {} > 1000", spawn.chance_per_mille),
                });
            }
            if spawn.min_terrain_y > spawn.max_terrain_y {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("biome:{}", biome.name),
                    message: "min_terrain_y > max_terrain_y".to_string(),
                });
            }
            let stripped = strip_mod_prefix(&spawn.structure, &project.manifest.id);
            if !all_structures.contains(stripped) && !spawn.structure.contains(':') {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("biome:{}", biome.name),
                    message: format!("estrutura '{}' nao encontrada no mod", spawn.structure),
                });
            }
        }
    }

    for structure in &project.static_structures {
        if structure.name.trim().is_empty() || structure.name.contains(':') {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("structure:{}", structure.name),
                message: "nome de estrutura invalido".to_string(),
            });
        }
        if structure.size[0] == 0
            || structure.size[1] == 0
            || structure.size[2] == 0
            || structure.size[0] > MAX_STRUCTURE_EXTENT_XZ
            || structure.size[1] > MAX_STRUCTURE_EXTENT_Y
            || structure.size[2] > MAX_STRUCTURE_EXTENT_XZ
        {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("structure:{}", structure.name),
                message: format!("size {:?} fora dos limites", structure.size),
            });
        }
        if structure.events.iter().any(|e| e == "on_tick") && structure.tick_interval_ms == 0 {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("structure:{}", structure.name),
                message: "evento 'on_tick' exige tick_interval_ms > 0".to_string(),
            });
        }
    }

    let mut seen_scripts = BTreeSet::new();
    for script in &project.scripts {
        if !is_valid_mod_id(&script.name) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("script:{}", script.name),
                message: "nome de script invalido (use [a-z0-9_])".to_string(),
            });
        }
        if !seen_scripts.insert(script.name.clone()) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("script:{}", script.name),
                message: "script duplicado".to_string(),
            });
        }
        match &script.wasm_bytes {
            Some(bytes) => {
                if !has_wasm_magic(bytes) {
                    issues.push(ValidationIssue {
                        severity: ValidationSeverity::Error,
                        scope: format!("script:{}", script.name),
                        message: "binario .wasm invalido (magic \\0asm ausente)".to_string(),
                    });
                }
            }
            None => {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Warning,
                    scope: format!("script:{}", script.name),
                    message: "script ainda nao foi compilado para .wasm".to_string(),
                });
            }
        }
    }

    for procedural in &project.procedural_structures {
        if procedural.max_extents[0] == 0
            || procedural.max_extents[1] == 0
            || procedural.max_extents[2] == 0
            || procedural.max_extents[0] > MAX_STRUCTURE_EXTENT_XZ
            || procedural.max_extents[2] > MAX_STRUCTURE_EXTENT_XZ
            || procedural.max_extents[1] > MAX_STRUCTURE_EXTENT_Y
        {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("structure:{}", procedural.name),
                message: "max_extents fora dos limites permitidos".to_string(),
            });
        }
        if procedural.handler.trim().is_empty() {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("structure:{}", procedural.name),
                message: "handler obrigatorio em estrutura procedural".to_string(),
            });
        }
    }

    issues.extend(validate_wfc_structures(project));

    let mut seen_wg_scripts = BTreeSet::new();
    for wg_script in &project.worldgen_scripts {
        let valid_name = !wg_script.name.is_empty()
            && wg_script
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !valid_name {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("worldgen:{}", wg_script.name),
                message: "nome de script worldgen invalido (use [a-zA-Z0-9_])".to_string(),
            });
        } else if !seen_wg_scripts.insert(wg_script.name.clone()) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("worldgen:{}", wg_script.name),
                message: format!("script worldgen '{}' duplicado", wg_script.name),
            });
        }
    }

    let detected_gens = project.detected_biome_generators();
    let mod_prefix = format!("{}:", project.manifest.id);
    for biome in &project.biomes {
        if let Some(gen_name) = biome.generator.as_deref() {
            let is_local = gen_name.starts_with(&mod_prefix) || !gen_name.contains(':');
            if is_local && !project.worldgen_scripts.is_empty() {
                let canonical = if gen_name.contains(':') {
                    gen_name.to_string()
                } else {
                    format!("{}:{}", project.manifest.id, gen_name)
                };
                if !detected_gens.contains(&canonical) {
                    issues.push(ValidationIssue {
                        severity: ValidationSeverity::Warning,
                        scope: format!("biome:{}", biome.name),
                        message: format!(
                            "gerador Slang '{}' nao encontrado em worldgen/*.slang",
                            gen_name
                        ),
                    });
                }
            }
        }
    }

    if !project.worldgen_graphs.is_empty() {
        let mut seen_graphs = BTreeSet::new();
        for graph in &project.worldgen_graphs {
            let valid_name = !graph.name.is_empty()
                && graph
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_');
            if !valid_name {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("worldgen_graph:{}", graph.name),
                    message: "nome de grafo worldgen invalido (use [a-zA-Z0-9_])".to_string(),
                });
            } else if !seen_graphs.insert(graph.name.clone()) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("worldgen_graph:{}", graph.name),
                    message: format!("grafo worldgen '{}' duplicado", graph.name),
                });
            }
        }
        let documents: Vec<NoiseGraphDocument> = project
            .worldgen_graphs
            .iter()
            .map(|graph| graph.document.clone())
            .collect();
        if let Err(err) = compile_noise_graphs(&documents) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: "worldgen_graphs".to_string(),
                message: err.to_string(),
            });
        }
    }

    for (rig_name, json) in &project.mob_rigs {
        match vox_vpack::bbmodel::parse_rig_json(json) {
            Ok(doc) => {
                for clip in &doc.animations {
                    if !clip.duration.is_finite() || clip.duration < 0.0 {
                        issues.push(ValidationIssue {
                            severity: ValidationSeverity::Error,
                            scope: format!("mob_rig:{rig_name}"),
                            message: format!(
                                "animação '{}' possui duração inválida ({})",
                                clip.name, clip.duration
                            ),
                        });
                    }
                }
            }
            Err(err) => {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("mob_rig:{rig_name}"),
                    message: format!("rig inválido: {err}"),
                });
            }
        }
    }
    for (model_name, json) in &project.blockbench_models {
        match vox_vpack::bbmodel::parse_bbmodel_json(json) {
            Ok(doc) => {
                for tex in &doc.textures {
                    if tex.width > MAX_ASSET_TEXTURE_DIM || tex.height > MAX_ASSET_TEXTURE_DIM {
                        issues.push(ValidationIssue {
                            severity: ValidationSeverity::Error,
                            scope: format!("bbmodel:{model_name}"),
                            message: format!(
                                "textura embutida '{}' excede {}x{} ({}x{})",
                                tex.name,
                                MAX_ASSET_TEXTURE_DIM,
                                MAX_ASSET_TEXTURE_DIM,
                                tex.width,
                                tex.height
                            ),
                        });
                    }
                }
            }
            Err(err) => {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("bbmodel:{model_name}"),
                    message: format!("modelo Blockbench inválido: {err}"),
                });
            }
        }
    }
    for (mob_name, json) in &project.mob_definitions {
        match serde_json::from_str::<Value>(json) {
            Ok(value) => {
                if let Some(rig) = value.get("rig").and_then(Value::as_str)
                    && !rig.is_empty()
                    && !rig.contains(':')
                    && !project.mob_rigs.contains_key(rig)
                    && !project.blockbench_models.contains_key(rig)
                {
                    issues.push(ValidationIssue {
                        severity: ValidationSeverity::Warning,
                        scope: format!("mob:{mob_name}"),
                        message: format!("rig/modelo '{rig}' não encontrado no mod"),
                    });
                }
                issues.extend(spawn_problems(project, mob_name, json).into_iter().map(
                    |message| ValidationIssue {
                        severity: ValidationSeverity::Error,
                        scope: format!("mob:{mob_name}"),
                        message,
                    },
                ));
            }
            Err(err) => {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("mob:{mob_name}"),
                    message: format!("JSON de mob inválido: {err}"),
                });
            }
        }
    }

    let catalog_ids: BTreeSet<String> = project
        .all_component_catalog()
        .into_iter()
        .map(|comp| comp.id)
        .collect();
    for comp in &project.ecs_components {
        if comp.id.trim().is_empty() {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: "ecs:component".to_string(),
                message: "componente ECS sem ID".to_string(),
            });
        }
        if comp.struct_name.trim().is_empty()
            || !comp
                .struct_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("ecs:{}", comp.id),
                message: format!("nome de struct inválido: '{}'", comp.struct_name),
            });
        }
        let (_, total_size, _, _) = comp.sorted_fields_and_layout();
        if total_size > MAX_ECS_COMPONENT_SIZE_BYTES {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: format!("ecs:{}", comp.id),
                message: format!(
                    "tamanho {} B excede limite de {} B",
                    total_size, MAX_ECS_COMPONENT_SIZE_BYTES
                ),
            });
        }
        let mut seen_fields = BTreeSet::new();
        for field in &comp.fields {
            if field.name.trim().is_empty() || !seen_fields.insert(field.name.clone()) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("ecs:{}", comp.id),
                    message: format!("campo inválido ou duplicado: '{}'", field.name),
                });
            }
            if field.kind == ComponentFieldKind::Enum && field.enum_variants.is_empty() {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: format!("ecs:{}", comp.id),
                    message: format!(
                        "campo enum '{}' precisa ter ao menos 1 variante",
                        field.name
                    ),
                });
            }
        }
    }
    for block in &project.blocks {
        if !block.custom_components.is_empty() && project.is_dense_terrain_block(&block.name) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Warning,
                scope: format!("bloco:{}", block.name),
                message:
                    "bloco com componentes ECS é usado em terreno denso de bioma (impacto de performance)"
                        .to_string(),
            });
        }
        for comp_id in block.custom_components.keys() {
            if !catalog_ids.contains(comp_id) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Warning,
                    scope: format!("bloco:{}", block.name),
                    message: format!("componente '{comp_id}' não encontrado no catálogo"),
                });
            }
        }
    }

    issues.extend(validate_vegetation(project));
    issues.extend(validate_ores(project));
    issues.extend(validate_sounds(project));
    if let Some(worldgen) = &project.manifest.worldgen {
        if let Some(caves) = &worldgen.caves {
            let empty_graphs = vox_vpack::CompiledNoiseGraphs::default();
            if let Err(error) = CompiledCaveConfig::compile(caves, &empty_graphs)
                && !matches!(error, vox_vpack::caves::CaveConfigError::UnknownGraph(_))
            {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: "worldgen.caves".to_string(),
                    message: format!("Erro: {error}"),
                });
            }
        }
        if let Some(underground) = &worldgen.underground_biomes {
            let climate = &underground.climate;
            if climate.temperature_frequency <= 0.0
                || climate.humidity_frequency <= 0.0
                || climate.weirdness_frequency <= 0.0
                || climate.vertical_scale <= 0.0
            {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: "worldgen.underground_biomes".to_string(),
                    message: "Erro: frequências e escala vertical do clima devem ser > 0"
                        .to_string(),
                });
            }
            if !(1..=4).contains(&climate.octaves) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: "worldgen.underground_biomes".to_string(),
                    message: "Erro: oitavas do clima subterrâneo deve ficar entre 1 e 4"
                        .to_string(),
                });
            }
        }
    }
    issues
}

pub fn extract_slang_implementations(source: &str) -> (Vec<String>, Vec<String>) {
    let mut generators = Vec::new();
    let mut pipelines = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim();
        let Some(after_struct) = trimmed
            .strip_prefix("public struct ")
            .or_else(|| trimmed.strip_prefix("export struct "))
            .or_else(|| trimmed.strip_prefix("struct "))
        else {
            continue;
        };
        let Some((name_part, rest)) = after_struct.split_once(':') else {
            continue;
        };
        let struct_name = name_part.trim();
        if struct_name.is_empty()
            || !struct_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            continue;
        }
        let bases = rest.split('{').next().unwrap_or("");
        for base in bases.split(',') {
            let iface = base.trim();
            if iface == "IBiomeGenerator" && !generators.iter().any(|g| g == struct_name) {
                generators.push(struct_name.to_string());
            } else if iface == "IWorldPipeline" && !pipelines.iter().any(|p| p == struct_name) {
                pipelines.push(struct_name.to_string());
            }
        }
    }
    (generators, pipelines)
}

pub fn compute_average_rgba(rgba_pixels: &[u8]) -> [f32; 4] {
    if rgba_pixels.len() < 4 {
        return [0.7, 0.7, 0.7, 1.0];
    }
    let mut sum = [0.0f64; 4];
    let mut count = 0u64;
    for chunk in rgba_pixels.as_chunks::<4>().0 {
        if chunk[3] > 0 {
            sum[0] += chunk[0] as f64;
            sum[1] += chunk[1] as f64;
            sum[2] += chunk[2] as f64;
            sum[3] += chunk[3] as f64;
            count += 1;
        }
    }
    if count == 0 {
        return [0.7, 0.7, 0.7, 1.0];
    }
    let scale = 1.0 / (count as f64 * 255.0);
    [
        (sum[0] * scale) as f32,
        (sum[1] * scale) as f32,
        (sum[2] * scale) as f32,
        (sum[3] * scale) as f32,
    ]
}

fn default_sea_level() -> f32 {
    28.0
}

fn default_lapse_rate() -> f32 {
    0.45
}

fn default_height_scale() -> f32 {
    48.0
}

fn default_cliff_slope_threshold() -> f32 {
    1.5
}

fn read_texture_reference(field: &str, value: &Value) -> Result<TextureReference, String> {
    TextureReference::from_json(value).map_err(|error| format!("'{field}': {error}"))
}

fn create_solid_texture(name: &str, rgba: [u8; 4]) -> TextureAsset {
    let width = 16u32;
    let height = 16u32;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        pixels.extend_from_slice(&rgba);
    }
    let mut png_bytes = Vec::new();
    if let Some(buffer) =
        image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, pixels.clone())
    {
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        let _ = buffer.write_to(&mut cursor, image::ImageFormat::Png);
    }
    TextureAsset {
        logical_name: name.to_string(),
        png_bytes,
        width,
        height,
        rgba_pixels: pixels,
        average_rgba: [
            rgba[0] as f32 / 255.0,
            rgba[1] as f32 / 255.0,
            rgba[2] as f32 / 255.0,
            rgba[3] as f32 / 255.0,
        ],
    }
}

pub(crate) fn strip_mod_prefix<'a>(name: &'a str, mod_id: &str) -> &'a str {
    if let Some((prefix, rest)) = name.split_once(':')
        && prefix == mod_id
    {
        return rest;
    }
    name
}

fn is_air_name(name: &str) -> bool {
    matches!(name, "" | "." | "air" | "core:air")
}

fn parse_vec3_opt(value: Option<&Value>) -> Option<[f32; 3]> {
    let arr = value?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    Some([
        arr[0].as_f64()? as f32,
        arr[1].as_f64()? as f32,
        arr[2].as_f64()? as f32,
    ])
}

fn missing_resource_issue(
    project: &ModProject,
    block: &BlockAsset,
    resource: &str,
    reference: &str,
) -> ValidationIssue {
    let (severity, message) = if project.is_unverifiable_reference(reference) {
        (
            ValidationSeverity::Warning,
            format!(
                "{resource} '{reference}' nao conferida: a dependencia nao esta ao lado do mod"
            ),
        )
    } else {
        (
            ValidationSeverity::Error,
            format!("{resource} '{reference}' nao encontrada no mod nem nas dependencias"),
        )
    };
    ValidationIssue {
        severity,
        scope: format!("block:{}", block.name),
        message,
    }
}

fn unknown_fields(object: &Map<String, Value>, known_fields: &[&str]) -> Map<String, Value> {
    object
        .iter()
        .filter(|(key, _)| !known_fields.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn parse_uvec3(value: Option<&Value>) -> Option<[u32; 3]> {
    let arr = value?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    Some([
        arr[0].as_u64()? as u32,
        arr[1].as_u64()? as u32,
        arr[2].as_u64()? as u32,
    ])
}

fn parse_ivec3(value: Option<&Value>) -> Option<[i32; 3]> {
    let arr = value?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    Some([
        arr[0].as_i64()? as i32,
        arr[1].as_i64()? as i32,
        arr[2].as_i64()? as i32,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_project_validates_with_zero_errors() {
        let project = ModProject::new_starter();
        let issues = validate_project(&project);
        let errors: Vec<_> = issues
            .iter()
            .filter(|i| i.severity == ValidationSeverity::Error)
            .collect();
        assert!(errors.is_empty(), "erros inesperados: {:?}", errors);
    }

    #[test]
    fn animated_block_textures_survive_the_round_trip() {
        let sheet = json!({ "sheet": "fogo", "columns": 2, "rows": 1, "frame_ms": 80, "blend": true });
        for texture in [
            json!("pedra"),
            sheet.clone(),
            json!({ "top": sheet.clone(), "sides": "pedra", "bottom": "pedra" }),
            json!({
                "top": "pedra", "bottom": "pedra", "front": sheet, "back": "pedra",
                "left": "pedra", "right": "pedra"
            }),
        ] {
            let value = json!({ "name": "forno", "mesh": "builtin:cube", "texture": texture });
            let block = BlockAsset::from_json_value(&value).expect("ler bloco");
            assert_eq!(block.to_json_value()["texture"], texture);
            assert_eq!(block.texture.is_animated(), texture.to_string().contains("sheet"));
        }
        let broken = json!({ "name": "forno", "texture": { "sheet": "fogo", "mode": "x" } });
        assert!(BlockAsset::from_json_value(&broken).is_err());
    }

    #[test]
    fn sheets_that_do_not_fit_the_grid_are_reported() {
        let mut project = ModProject::new_starter();
        project.blocks[0].texture.slot_mut(0).animation =
            Some(vox_vpack::texture_animation::TextureAnimation {
                columns: Some(255),
                ..Default::default()
            });
        assert!(
            validate_project(&project)
                .iter()
                .any(|issue| issue.message.contains("textura animada"))
        );
    }

    #[test]
    fn static_structure_resize_and_json_roundtrip() {
        let mut structure = StaticStructureAsset::default_new("torre".to_string(), [3, 4, 3]);
        structure.set(1, 0, 1, Some("pedra".to_string()));
        structure.set(1, 3, 1, Some("cristal".to_string()));
        structure.resize_preserving_voxels([5, 6, 5]);
        assert_eq!(structure.get(1, 0, 1), Some("pedra"));
        assert_eq!(structure.get(1, 3, 1), Some("cristal"));

        let json_val = structure.to_json_value();
        let parsed = StaticStructureAsset::from_json_value(&json_val).expect("roundtrip JSON");
        assert_eq!(parsed.size, [5, 6, 5]);
        assert_eq!(parsed.get(1, 0, 1), Some("pedra"));
        assert_eq!(parsed.get(1, 3, 1), Some("cristal"));
    }

    #[test]
    fn block_stateless_rules_and_tickers_json_roundtrip() {
        let mut block = BlockAsset::default_new("tnt_teste".to_string(), "tnt_side".to_string());
        block.blast_resistance = Some(0.5);
        block.placement_rules = Some(json!({ "block_at_offset": [0, -1, 0], "tag": "soil" }));
        block.support_rules = Some(json!({
            "condition": { "block_at_offset": [0, -1, 0], "tag": "soil" },
            "on_lost": "break"
        }));
        block.explosive = Some(BlockExplosiveSpec {
            power: 5.0,
            radius: 4.5,
            fuse_ticks: 40,
            chain_delay_ticks: 10,
            knockback_impulse: 14.0,
            entity_damage: 25.0,
            fire_chance: 0.1,
            trigger_on_broken: true,
        });
        let mut extra = Map::new();
        extra.insert("next_block".to_string(), json!("core:exposed_copper"));
        block.random_tickers.push(BlockRandomTickerSpec {
            ticker: "vox:stage_transform".to_string(),
            mean_interval_seconds: 300.0,
            extra,
        });

        let json_val = block.to_json_value();
        let parsed = BlockAsset::from_json_value(&json_val).expect("roundtrip block rules");
        assert_eq!(parsed.blast_resistance, Some(0.5));
        assert_eq!(parsed.placement_rules, block.placement_rules);
        assert_eq!(parsed.support_rules, block.support_rules);
        assert_eq!(parsed.explosive, block.explosive);
        assert_eq!(parsed.random_tickers, block.random_tickers);
        assert!(format_mtth_preview(300.0).contains("5.0 min"));
        assert!(format_mtth_preview(30.0).contains("30 s"));
    }

    #[test]
    fn static_and_procedural_terrain_fit_json_round_trip() {
        use vox_vpack::terrain_fit::{RoadExitDirection, TerrainFitMode};

        let mut static_asset = StaticStructureAsset::default_new("cabin".to_string(), [4, 4, 4]);
        static_asset.carve_air = true;
        static_asset.weathering = true;
        static_asset.terrain_fit = Some(TerrainFitSpec {
            mode: TerrainFitMode::Foundation,
            max_fill: 8,
            max_cut: 3,
            margin: 2,
            foundation_block: Some("core:cobble".to_string()),
        });
        static_asset.roads = Some(StructureRoadSpec {
            enabled: true,
            width: 3,
            max_slope: 2,
            exits: vec![RoadExitDirection::North, RoadExitDirection::East],
            block: Some("core:gravel".to_string()),
            bridge_block: Some("core:planks".to_string()),
            biome_blocks: BTreeMap::new(),
        });

        let static_json = static_asset.to_json_value();
        let parsed_static =
            StaticStructureAsset::from_json_value(&static_json).expect("static roundtrip");
        assert!(parsed_static.carve_air);
        assert!(parsed_static.weathering);
        assert_eq!(parsed_static.terrain_fit, static_asset.terrain_fit);
        assert_eq!(parsed_static.roads, static_asset.roads);

        let mut proc_asset = ProceduralStructureAsset::default_for_script(
            "tower".to_string(),
            "tower_gen".to_string(),
            "core:stone".to_string(),
        );
        proc_asset.carve_air = true;
        proc_asset.weathering = true;
        proc_asset.terrain_fit = static_asset.terrain_fit.clone();
        proc_asset.roads = static_asset.roads.clone();

        let proc_json = proc_asset.to_json_value();
        let parsed_proc =
            ProceduralStructureAsset::from_json_value(&proc_json).expect("procedural roundtrip");
        assert!(parsed_proc.carve_air);
        assert!(parsed_proc.weathering);
        assert_eq!(parsed_proc.terrain_fit, proc_asset.terrain_fit);
        assert_eq!(parsed_proc.roads, proc_asset.roads);
    }
}
