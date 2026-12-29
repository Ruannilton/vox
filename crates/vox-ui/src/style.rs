use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct UiStyleSheetDef {
    #[serde(default)]
    pub tokens: HashMap<String, serde_json::Value>,
    #[serde(default)]
    pub classes: HashMap<String, UiStyleDef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UiLength {
    Px(f32),
    Text(UiLengthText),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiLengthText {
    Auto,
    PercentTenths(i32),
    PxTenths(i32),
}

impl Serialize for UiLengthText {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Auto => serializer.serialize_str("auto"),
            Self::PercentTenths(value) => {
                serializer.serialize_str(&format!("{}%", (*value as f32) / 10.0))
            }
            Self::PxTenths(value) => {
                serializer.serialize_str(&format!("{}px", (*value as f32) / 10.0))
            }
        }
    }
}

impl<'de> Deserialize<'de> for UiLengthText {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let trimmed = text.trim();
        if trimmed.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        if let Some(percent) = trimmed.strip_suffix('%') {
            let value = percent
                .trim()
                .parse::<f32>()
                .map_err(serde::de::Error::custom)?;
            return Ok(Self::PercentTenths((value * 10.0).round() as i32));
        }
        if let Some(px) = trimmed.strip_suffix("px") {
            let value = px.trim().parse::<f32>().map_err(serde::de::Error::custom)?;
            return Ok(Self::PxTenths((value * 10.0).round() as i32));
        }
        let value = trimmed.parse::<f32>().map_err(serde::de::Error::custom)?;
        Ok(Self::PxTenths((value * 10.0).round() as i32))
    }
}

impl UiLength {
    pub fn to_taffy_dimension(self) -> taffy::Dimension {
        match self {
            Self::Px(value) => taffy::Dimension::length(value),
            Self::Text(UiLengthText::Auto) => taffy::Dimension::auto(),
            Self::Text(UiLengthText::PercentTenths(value)) => {
                taffy::Dimension::percent((value as f32) / 1000.0)
            }
            Self::Text(UiLengthText::PxTenths(value)) => {
                taffy::Dimension::length((value as f32) / 10.0)
            }
        }
    }

    pub fn to_taffy_length_percentage(self) -> taffy::LengthPercentage {
        match self {
            Self::Px(value) => taffy::LengthPercentage::length(value),
            Self::Text(UiLengthText::Auto) => taffy::LengthPercentage::length(0.0),
            Self::Text(UiLengthText::PercentTenths(value)) => {
                taffy::LengthPercentage::percent((value as f32) / 1000.0)
            }
            Self::Text(UiLengthText::PxTenths(value)) => {
                taffy::LengthPercentage::length((value as f32) / 10.0)
            }
        }
    }

    pub fn to_taffy_lpa(self) -> taffy::LengthPercentageAuto {
        match self {
            Self::Px(value) => taffy::LengthPercentageAuto::length(value),
            Self::Text(UiLengthText::Auto) => taffy::LengthPercentageAuto::auto(),
            Self::Text(UiLengthText::PercentTenths(value)) => {
                taffy::LengthPercentageAuto::percent((value as f32) / 1000.0)
            }
            Self::Text(UiLengthText::PxTenths(value)) => {
                taffy::LengthPercentageAuto::length((value as f32) / 10.0)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UiEdges {
    Uniform(f32),
    Pair([f32; 2]),
    Quad([f32; 4]),
}

impl UiEdges {
    pub fn as_trbl(self) -> [f32; 4] {
        match self {
            Self::Uniform(value) => [value, value, value, value],
            Self::Pair([vertical, horizontal]) => [vertical, horizontal, vertical, horizontal],
            Self::Quad(values) => values,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientDirection {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiGradientDef {
    #[serde(default)]
    pub direction: GradientDirection,
    pub start: String,
    pub end: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionMode {
    Relative,
    Absolute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlexAlign {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlexJustify {
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverflowMode {
    Visible,
    Clip,
    Scroll,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct UiStyleDef {
    #[serde(default)]
    pub position: Option<PositionMode>,
    #[serde(default)]
    pub left: Option<UiLength>,
    #[serde(default)]
    pub right: Option<UiLength>,
    #[serde(default)]
    pub top: Option<UiLength>,
    #[serde(default)]
    pub bottom: Option<UiLength>,
    #[serde(default)]
    pub width: Option<UiLength>,
    #[serde(default)]
    pub height: Option<UiLength>,
    #[serde(default)]
    pub min_width: Option<UiLength>,
    #[serde(default)]
    pub min_height: Option<UiLength>,
    #[serde(default)]
    pub max_width: Option<UiLength>,
    #[serde(default)]
    pub max_height: Option<UiLength>,
    #[serde(default)]
    pub padding: Option<UiEdges>,
    #[serde(default)]
    pub margin: Option<UiEdges>,
    #[serde(default)]
    pub gap: Option<f32>,
    #[serde(default)]
    pub flex_grow: Option<f32>,
    #[serde(default)]
    pub flex_shrink: Option<f32>,
    #[serde(default)]
    pub align_items: Option<FlexAlign>,
    #[serde(default)]
    pub justify_content: Option<FlexJustify>,
    #[serde(default)]
    pub overflow: Option<OverflowMode>,
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub gradient: Option<UiGradientDef>,
    #[serde(default)]
    pub border_color: Option<String>,
    #[serde(default)]
    pub border_width: Option<f32>,
    #[serde(default)]
    pub corner_radius: Option<f32>,
    #[serde(default)]
    pub shadow_color: Option<String>,
    #[serde(default)]
    pub shadow_blur: Option<f32>,
    #[serde(default)]
    pub shadow_offset: Option<[f32; 2]>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub font_size: Option<f32>,
    #[serde(default)]
    pub opacity: Option<f32>,
}

impl UiStyleDef {
    pub fn merge_from(&mut self, other: &Self) {
        macro_rules! merge_field {
            ($field:ident) => {
                if other.$field.is_some() {
                    self.$field = other.$field.clone();
                }
            };
        }
        merge_field!(position);
        merge_field!(left);
        merge_field!(right);
        merge_field!(top);
        merge_field!(bottom);
        merge_field!(width);
        merge_field!(height);
        merge_field!(min_width);
        merge_field!(min_height);
        merge_field!(max_width);
        merge_field!(max_height);
        merge_field!(padding);
        merge_field!(margin);
        merge_field!(gap);
        merge_field!(flex_grow);
        merge_field!(flex_shrink);
        merge_field!(align_items);
        merge_field!(justify_content);
        merge_field!(overflow);
        merge_field!(background);
        merge_field!(gradient);
        merge_field!(border_color);
        merge_field!(border_width);
        merge_field!(corner_radius);
        merge_field!(shadow_color);
        merge_field!(shadow_blur);
        merge_field!(shadow_offset);
        merge_field!(color);
        merge_field!(font_size);
        merge_field!(opacity);
    }
}

#[derive(Clone, Debug, Default)]
pub struct ThemeRegistry {
    tokens: HashMap<String, serde_json::Value>,
    classes: HashMap<String, UiStyleDef>,
}

impl ThemeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn merge_stylesheet(&mut self, sheet: UiStyleSheetDef) {
        for (key, value) in sheet.tokens {
            self.tokens.insert(key, value);
        }
        for (key, style) in sheet.classes {
            self.classes.insert(key, style);
        }
    }

    pub fn resolve_style(&self, classes: &[String], inline: &UiStyleDef, extra: Option<&UiStyleDef>) -> UiStyleDef {
        let mut merged = UiStyleDef::default();
        for class_name in classes {
            if let Some(class_style) = self.classes.get(class_name) {
                merged.merge_from(class_style);
            }
        }
        merged.merge_from(inline);
        if let Some(override_style) = extra {
            merged.merge_from(override_style);
        }
        merged
    }

    pub fn resolve_color(&self, raw: &str) -> Option<u32> {
        self.resolve_color_depth(raw, 0)
    }

    pub fn resolve_float(&self, raw: &str) -> Option<f32> {
        let token_name = raw.strip_prefix('$')?;
        self.tokens
            .get(token_name)
            .and_then(|value| value.as_f64())
            .map(|value| value as f32)
    }

    fn resolve_color_depth(&self, raw: &str, depth: u32) -> Option<u32> {
        if depth > 8 {
            return None;
        }
        let trimmed = raw.trim();
        if let Some(token_name) = trimmed.strip_prefix('$') {
            let token_value = self.tokens.get(token_name)?.as_str()?;
            return self.resolve_color_depth(token_value, depth + 1);
        }
        parse_hex_color_rgba8(trimmed)
    }
}

pub fn parse_hex_color_rgba8(raw: &str) -> Option<u32> {
    let hex = raw.strip_prefix('#')?;
    let (r, g, b, a) = match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            (r, g, b, 255)
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            (r, g, b, 255)
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            (r, g, b, a)
        }
        _ => return None,
    };
    Some((r as u32) | ((g as u32) << 8) | ((b as u32) << 16) | ((a as u32) << 24))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_registry_resolves_tokens_and_hex_colors() {
        let mut theme = ThemeRegistry::new();
        let sheet: UiStyleSheetDef = serde_json::from_str(
            r##"{
                "tokens": { "bg": "#1e241ecc", "accent": "$bg" },
                "classes": { "card": { "background": "$accent", "corner_radius": 6.0 } }
            }"##,
        )
        .unwrap();
        theme.merge_stylesheet(sheet);
        let style = theme.resolve_style(&["card".to_owned()], &UiStyleDef::default(), None);
        assert_eq!(style.corner_radius, Some(6.0));
        let expected = (0x1eu32) | (0x24u32 << 8) | (0x1eu32 << 16) | (0xccu32 << 24);
        assert_eq!(theme.resolve_color(style.background.as_deref().unwrap()), Some(expected));
    }
}
