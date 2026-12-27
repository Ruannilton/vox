use serde_json::{Map, Value, json};
use vox_vpack::atmosphere::{
    BiomeWind, DEFAULT_FOG_COLOR, DEFAULT_FOG_HEIGHT, FOG_ALTITUDE_LIMIT, FOG_DENSITY_LIMIT,
    FOG_HEIGHT_LIMIT, TINT_MULTIPLIER_LIMIT, WIND_STRENGTH_LIMIT,
};

pub const ATMOSPHERE_COLOR_FIELDS: [AtmosphereColorField; 5] = [
    AtmosphereColorField::Grass,
    AtmosphereColorField::Foliage,
    AtmosphereColorField::Water,
    AtmosphereColorField::Sky,
    AtmosphereColorField::Fog,
];
pub const ATMOSPHERE_NUMBER_FIELDS: [AtmosphereNumberField; 5] = [
    AtmosphereNumberField::FogDensity,
    AtmosphereNumberField::FogBase,
    AtmosphereNumberField::FogHeight,
    AtmosphereNumberField::WindStrength,
    AtmosphereNumberField::WindGustiness,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtmosphereColorField {
    Grass,
    Foliage,
    Water,
    Sky,
    Fog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtmosphereNumberField {
    FogDensity,
    FogBase,
    FogHeight,
    WindStrength,
    WindGustiness,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BiomeFogSpec {
    pub color: [f32; 3],
    pub density: f32,
    pub base: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BiomeAtmosphereSpec {
    pub grass: [f32; 3],
    pub foliage: [f32; 3],
    pub water: [f32; 3],
    pub sky: [f32; 3],
    pub fog: BiomeFogSpec,
    pub wind: BiomeWind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiomeTintKind {
    Grass,
    Foliage,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockBiomeTintSpec {
    pub kind: BiomeTintKind,
    pub faces: Vec<String>,
    pub mask: Option<String>,
}

impl AtmosphereColorField {
    pub fn label(self) -> &'static str {
        match self {
            Self::Grass => "Grama (0 a 2)",
            Self::Foliage => "Folhagem (0 a 2)",
            Self::Water => "Água (0 a 2)",
            Self::Sky => "Céu (0 a 2)",
            Self::Fog => "Neblina (0 a 1)",
        }
    }

    pub fn limit(self) -> f32 {
        match self {
            Self::Fog => 1.0,
            _ => TINT_MULTIPLIER_LIMIT,
        }
    }
}

impl AtmosphereNumberField {
    pub fn label(self) -> &'static str {
        match self {
            Self::FogDensity => "Densidade",
            Self::FogBase => "Altitude base",
            Self::FogHeight => "Altura",
            Self::WindStrength => "Força do vento",
            Self::WindGustiness => "Rajadas do vento",
        }
    }

    fn range(self) -> (f32, f32) {
        match self {
            Self::FogDensity => (0.0, FOG_DENSITY_LIMIT),
            Self::FogBase => (-FOG_ALTITUDE_LIMIT, FOG_ALTITUDE_LIMIT),
            Self::FogHeight => (1.0, FOG_HEIGHT_LIMIT),
            Self::WindStrength => (0.0, WIND_STRENGTH_LIMIT),
            Self::WindGustiness => (0.0, 1.0),
        }
    }
}

impl BiomeAtmosphereSpec {
    pub fn neutral(base_height: f32) -> Self {
        Self {
            grass: [1.0; 3],
            foliage: [1.0; 3],
            water: [1.0; 3],
            sky: [1.0; 3],
            fog: BiomeFogSpec {
                color: DEFAULT_FOG_COLOR,
                density: 0.0,
                base: base_height,
                height: DEFAULT_FOG_HEIGHT,
            },
            wind: BiomeWind::default(),
        }
    }

    pub fn color(&self, field: AtmosphereColorField) -> [f32; 3] {
        match field {
            AtmosphereColorField::Grass => self.grass,
            AtmosphereColorField::Foliage => self.foliage,
            AtmosphereColorField::Water => self.water,
            AtmosphereColorField::Sky => self.sky,
            AtmosphereColorField::Fog => self.fog.color,
        }
    }

    pub fn set_color(&mut self, field: AtmosphereColorField, color: [f32; 3]) {
        let limited = color.map(|channel| channel.clamp(0.0, field.limit()));
        match field {
            AtmosphereColorField::Grass => self.grass = limited,
            AtmosphereColorField::Foliage => self.foliage = limited,
            AtmosphereColorField::Water => self.water = limited,
            AtmosphereColorField::Sky => self.sky = limited,
            AtmosphereColorField::Fog => self.fog.color = limited,
        }
    }

    pub fn number(&self, field: AtmosphereNumberField) -> f32 {
        match field {
            AtmosphereNumberField::FogDensity => self.fog.density,
            AtmosphereNumberField::FogBase => self.fog.base,
            AtmosphereNumberField::FogHeight => self.fog.height,
            AtmosphereNumberField::WindStrength => self.wind.strength,
            AtmosphereNumberField::WindGustiness => self.wind.gustiness,
        }
    }

    pub fn set_number(&mut self, field: AtmosphereNumberField, value: f32) {
        let (minimum, maximum) = field.range();
        let limited = value.clamp(minimum, maximum);
        match field {
            AtmosphereNumberField::FogDensity => self.fog.density = limited,
            AtmosphereNumberField::FogBase => self.fog.base = limited,
            AtmosphereNumberField::FogHeight => self.fog.height = limited,
            AtmosphereNumberField::WindStrength => self.wind.strength = limited,
            AtmosphereNumberField::WindGustiness => self.wind.gustiness = limited,
        }
    }

    pub fn to_json_value(&self) -> Value {
        let mut object = Map::new();
        for (key, color) in [
            ("grass", self.grass),
            ("foliage", self.foliage),
            ("water", self.water),
            ("sky", self.sky),
        ] {
            object.insert(key.to_string(), color_json(color));
        }
        object.insert(
            "fog".to_string(),
            json!({
                "color": color_json(self.fog.color),
                "density": decimal(self.fog.density),
                "base": decimal(self.fog.base),
                "height": decimal(self.fog.height),
            }),
        );
        if self.wind != BiomeWind::default() {
            object.insert(
                "wind".to_string(),
                json!({
                    "strength": decimal(self.wind.strength),
                    "gustiness": decimal(self.wind.gustiness),
                }),
            );
        }
        Value::Object(object)
    }

    pub fn from_json_value(value: &Value, base_height: f32) -> Self {
        let mut atmosphere = Self::neutral(base_height);
        let fog = value.get("fog");
        for (field, source) in [
            (AtmosphereColorField::Grass, value.get("grass")),
            (AtmosphereColorField::Foliage, value.get("foliage")),
            (AtmosphereColorField::Water, value.get("water")),
            (AtmosphereColorField::Sky, value.get("sky")),
            (
                AtmosphereColorField::Fog,
                fog.and_then(|entry| entry.get("color")),
            ),
        ] {
            if let Some(color) = source.and_then(color_from_json) {
                atmosphere.set_color(field, color);
            }
        }
        let wind = value.get("wind");
        for (field, section, key) in [
            (AtmosphereNumberField::FogDensity, fog, "density"),
            (AtmosphereNumberField::FogBase, fog, "base"),
            (AtmosphereNumberField::FogHeight, fog, "height"),
            (AtmosphereNumberField::WindStrength, wind, "strength"),
            (AtmosphereNumberField::WindGustiness, wind, "gustiness"),
        ] {
            if let Some(number) = section
                .and_then(|entry| entry.get(key))
                .and_then(Value::as_f64)
            {
                atmosphere.set_number(field, number as f32);
            }
        }
        atmosphere
    }
}

impl BlockBiomeTintSpec {
    pub fn new(kind: BiomeTintKind) -> Self {
        Self {
            kind,
            faces: Vec::new(),
            mask: None,
        }
    }

    pub fn has_face(&self, face: &str) -> bool {
        self.faces.is_empty() || self.faces.iter().any(|entry| entry == face || entry == "all")
    }

    pub fn set_face(&mut self, face: &str, enabled: bool) {
        let mut faces: Vec<String> = ["top", "sides", "bottom"]
            .into_iter()
            .filter(|entry| {
                if *entry == face {
                    enabled
                } else {
                    self.has_face(entry)
                }
            })
            .map(str::to_string)
            .collect();
        if face != "sides" && !faces.iter().any(|entry| entry == "sides") {
            faces.extend(
                self.faces
                    .iter()
                    .filter(|entry| ["front", "back", "left", "right"].contains(&entry.as_str()))
                    .cloned(),
            );
        }
        if !faces.is_empty() {
            self.faces = faces;
        }
    }

    pub fn to_json_value(&self) -> Value {
        let mut object = Map::new();
        let kind = match self.kind {
            BiomeTintKind::Grass => "grass",
            BiomeTintKind::Foliage => "foliage",
        };
        object.insert("kind".to_string(), json!(kind));
        if !self.faces.is_empty() {
            object.insert("faces".to_string(), json!(self.faces));
        }
        if let Some(mask) = &self.mask {
            object.insert("mask".to_string(), json!(mask));
        }
        Value::Object(object)
    }

    pub fn from_json_value(value: &Value) -> Option<Self> {
        let kind = match value.get("kind").and_then(Value::as_str)? {
            "grass" => BiomeTintKind::Grass,
            "foliage" => BiomeTintKind::Foliage,
            _ => return None,
        };
        let faces = value
            .get("faces")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let mask = value
            .get("mask")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map(str::to_string);
        Some(Self { kind, faces, mask })
    }
}

pub fn format_color(color: [f32; 3]) -> String {
    format!("{}, {}, {}", color[0], color[1], color[2])
}

pub fn parse_color(text: &str) -> Option<[f32; 3]> {
    let channels: Vec<f32> = text
        .split(',')
        .map(|channel| channel.trim().parse::<f32>().ok().filter(|value| value.is_finite()))
        .collect::<Option<_>>()?;
    channels.try_into().ok()
}

fn color_from_json(value: &Value) -> Option<[f32; 3]> {
    let channels: Vec<f32> = value
        .as_array()?
        .iter()
        .map(|channel| channel.as_f64().map(|number| number as f32))
        .collect::<Option<_>>()?;
    channels.try_into().ok()
}

fn color_json(color: [f32; 3]) -> Value {
    Value::Array(color.into_iter().map(decimal).collect())
}

fn decimal(value: f32) -> Value {
    value
        .to_string()
        .parse::<f64>()
        .map_or_else(|_| json!(value), |number| json!(number))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atmosphere_json_roundtrip_keeps_short_decimals() {
        let source = json!({
            "grass": [0.75, 0.95, 1.15],
            "foliage": [0.75, 0.95, 1.1],
            "water": [0.85, 1.05, 1.12],
            "sky": [1.1, 1.04, 1.0],
            "fog": { "color": [0.82, 0.89, 0.97], "density": 0.006, "base": 238.0, "height": 22.0 },
            "wind": { "strength": 1.4, "gustiness": 0.5 }
        });
        let atmosphere = BiomeAtmosphereSpec::from_json_value(&source, 64.0);
        assert_eq!(atmosphere.to_json_value(), source);
    }

    #[test]
    fn atmosphere_limits_values_accepted_by_the_packer() {
        let mut atmosphere = BiomeAtmosphereSpec::neutral(64.0);
        atmosphere.set_color(AtmosphereColorField::Grass, [5.0, -1.0, 1.5]);
        atmosphere.set_color(AtmosphereColorField::Fog, [5.0, 0.5, 0.5]);
        atmosphere.set_number(AtmosphereNumberField::FogDensity, 3.0);
        atmosphere.set_number(AtmosphereNumberField::FogHeight, 0.0);
        assert_eq!(atmosphere.grass, [2.0, 0.0, 1.5]);
        assert_eq!(atmosphere.fog.color, [1.0, 0.5, 0.5]);
        assert_eq!(atmosphere.fog.density, FOG_DENSITY_LIMIT);
        assert_eq!(atmosphere.fog.height, 1.0);
        assert_eq!(parse_color("1, 0.5,2"), Some([1.0, 0.5, 2.0]));
        assert_eq!(parse_color("1, 0.5"), None);
    }

    #[test]
    fn block_tint_faces_start_full_and_never_become_empty() {
        let mut tint = BlockBiomeTintSpec::new(BiomeTintKind::Grass);
        assert!(tint.has_face("top") && tint.has_face("bottom"));
        tint.set_face("bottom", false);
        assert_eq!(tint.faces, ["top", "sides"]);
        tint.set_face("top", false);
        tint.set_face("sides", false);
        assert_eq!(tint.faces, ["sides"]);
        let restored = BlockBiomeTintSpec::from_json_value(&tint.to_json_value());
        assert_eq!(restored, Some(tint));
    }
}
