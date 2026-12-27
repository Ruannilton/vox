use std::collections::HashMap;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub const MANIFEST_FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedMod {
    pub id: String,
    pub version: String,
    pub payload_crc32: u32,
}

#[derive(Clone, Debug, Default)]
pub struct NamePalette {
    names: Vec<String>,
    indices: HashMap<String, u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamePalettes {
    pub blocks: NamePalette,
    pub mobs: NamePalette,
    pub structures: NamePalette,
    pub fluids: NamePalette,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SimulationState {
    pub tick: u64,
    pub elapsed_seconds: f64,
    pub mobs_seeded: bool,
    pub next_mob_phase: u16,
    #[serde(default)]
    pub world_time_ticks: Option<u64>,
    #[serde(default)]
    pub world_day_length_ticks: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerState {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub selected_block: Option<String>,
    pub selected_mob: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionReference {
    pub coordinate: [i32; 3],
    pub file: String,
    pub crc32: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldManifest {
    pub format_version: u32,
    pub name: String,
    pub seed: u32,
    pub created_at: u64,
    pub last_saved_at: Option<u64>,
    pub played_seconds: u64,
    pub mods: Vec<SavedMod>,
    pub palettes: NamePalettes,
    pub simulation: Option<SimulationState>,
    pub player: Option<PlayerState>,
    pub regions: Vec<RegionReference>,
}

impl NamePalette {
    pub fn index_of_or_insert(&mut self, name: &str) -> u32 {
        if let Some(index) = self.indices.get(name) {
            return *index;
        }
        let index = self.names.len() as u32;
        self.names.push(name.to_string());
        self.indices.insert(name.to_string(), index);
        index
    }

    pub fn name(&self, index: u32) -> Option<&str> {
        self.names.get(index as usize).map(String::as_str)
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }
}

impl PartialEq for NamePalette {
    fn eq(&self, other: &Self) -> bool {
        self.names == other.names
    }
}

impl Eq for NamePalette {}

impl Serialize for NamePalette {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.names.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for NamePalette {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let names = Vec::<String>::deserialize(deserializer)?;
        let mut palette = Self::default();
        for (position, name) in names.iter().enumerate() {
            if palette.index_of_or_insert(name) as usize != position {
                return Err(D::Error::custom(format!(
                    "nome repetido na paleta: '{name}'"
                )));
            }
        }
        Ok(palette)
    }
}

impl WorldManifest {
    pub fn new(name: impl Into<String>, seed: u32, created_at: u64) -> Self {
        Self {
            format_version: MANIFEST_FORMAT_VERSION,
            name: name.into(),
            seed,
            created_at,
            last_saved_at: None,
            played_seconds: 0,
            mods: Vec::new(),
            palettes: NamePalettes::default(),
            simulation: None,
            player: None,
            regions: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_format_palette_only_grows_and_keeps_indices() {
        let mut palette = NamePalette::default();
        assert_eq!(palette.index_of_or_insert("core:stone"), 0);
        assert_eq!(palette.index_of_or_insert("core:dirt"), 1);
        assert_eq!(palette.index_of_or_insert("core:stone"), 0);
        assert_eq!(palette.name(1), Some("core:dirt"));
        assert_eq!(palette.name(2), None);
        let text = serde_json::to_string(&palette).unwrap();
        assert_eq!(text, r#"["core:stone","core:dirt"]"#);
        let mut restored: NamePalette = serde_json::from_str(&text).unwrap();
        assert_eq!(restored, palette);
        assert_eq!(restored.index_of_or_insert("core:dirt"), 1);
        assert_eq!(restored.names(), palette.names());
    }

    #[test]
    fn save_format_palette_rejects_repeated_name() {
        assert!(serde_json::from_str::<NamePalette>(r#"["a","b","a"]"#).is_err());
    }

    #[test]
    fn save_format_manifest_round_trip() {
        let mut manifest = WorldManifest::new("Minha ilha", 48213, 1_000);
        manifest.last_saved_at = Some(2_000);
        manifest.played_seconds = 4200;
        manifest.mods.push(SavedMod {
            id: "core".to_string(),
            version: "1.0.0".to_string(),
            payload_crc32: 123,
        });
        manifest.palettes.blocks.index_of_or_insert("core:stone");
        manifest.palettes.fluids.index_of_or_insert("core:water");
        manifest.simulation = Some(SimulationState {
            tick: 7,
            elapsed_seconds: 1.5,
            mobs_seeded: true,
            next_mob_phase: 3,
            world_time_ticks: Some(66_000),
            world_day_length_ticks: Some(72_000),
        });
        manifest.player = Some(PlayerState {
            position: [1.0, 2.0, 3.0],
            rotation: [0.1, 0.2, 0.3],
            selected_block: Some("core:stone".to_string()),
            selected_mob: None,
        });
        manifest.regions.push(RegionReference {
            coordinate: [-1, 0, 2],
            file: "-1.0.2.1.vxr".to_string(),
            crc32: 9,
        });
        let text = serde_json::to_string(&manifest).unwrap();
        assert_eq!(
            serde_json::from_str::<WorldManifest>(&text).unwrap(),
            manifest
        );
    }

    #[test]
    fn save_format_legacy_simulation_state_without_world_time() {
        let legacy = r#"{"tick":12,"elapsed_seconds":0.2,"mobs_seeded":false,"next_mob_phase":0}"#;
        let parsed: SimulationState = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.tick, 12);
        assert_eq!(parsed.world_time_ticks, None);
        assert_eq!(parsed.world_day_length_ticks, None);
    }
}
