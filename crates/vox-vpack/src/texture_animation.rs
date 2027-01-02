use serde_json::{Map, Value, json};
use thiserror::Error;

// bits 0..11 de albedo_faces = camada base
pub const TEXTURE_FACE_LAYER_MASK: u32 = 0xFFF;
// bits 12..17 = quantidade de quadros - 1
pub const TEXTURE_FACE_FRAME_COUNT_SHIFT: u32 = 12;
pub const TEXTURE_FACE_FRAME_COUNT_MASK: u32 = 0x3F;
// bits 18..28 = duracao do quadro em unidades de 10 ms
pub const TEXTURE_FACE_DURATION_SHIFT: u32 = 18;
pub const TEXTURE_FACE_DURATION_MASK: u32 = 0x7FF;
// bit 29 = vai e volta | bit 30 = mistura entre quadros
pub const TEXTURE_FACE_PING_PONG_BIT: u32 = 1 << 29;
pub const TEXTURE_FACE_BLEND_BIT: u32 = 1 << 30;

pub const TEXTURE_ANIMATION_TIME_UNIT_MS: u32 = 10;
pub const TEXTURE_ANIMATION_FRAME_LIMIT: u32 = TEXTURE_FACE_FRAME_COUNT_MASK + 1;
pub const TEXTURE_ANIMATION_DEFAULT_FRAME_MS: u32 = 100;
pub const TEXTURE_ANIMATION_MAX_FRAME_MS: u32 =
    TEXTURE_FACE_DURATION_MASK * TEXTURE_ANIMATION_TIME_UNIT_MS;

const SHEET_KEY: &str = "sheet";
const MODE_LOOP: &str = "loop";
const MODE_PING_PONG: &str = "ping_pong";

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum TextureAnimationError {
    #[error("textura deve ser o nome de um PNG ou um objeto com 'sheet'")]
    InvalidReference,
    #[error("campo 'sheet' deve ser o nome de um PNG")]
    InvalidSheet,
    #[error("campo de animação desconhecido '{0}'")]
    UnknownField(String),
    #[error("'{field}' deve ser um inteiro entre {minimum} e {maximum}")]
    OutOfRange {
        field: &'static str,
        minimum: u32,
        maximum: u32,
    },
    #[error("'mode' deve ser 'loop' ou 'ping_pong'")]
    InvalidMode,
    #[error("'blend' deve ser booleano")]
    InvalidBlend,
    #[error("a folha de {width}x{height} não se divide em {columns} colunas e {rows} linhas")]
    UnevenGrid {
        width: u32,
        height: u32,
        columns: u32,
        rows: u32,
    },
    #[error("a folha tem {available} quadros, mas a animação pede {requested}")]
    MissingFrames { available: u32, requested: u32 },
    #[error("a animação precisa de 2 a 64 quadros e tem {0}; declare 'columns', 'rows' ou 'frames'")]
    FrameCount(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextureAnimationMode {
    #[default]
    Loop,
    PingPong,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextureAnimation {
    pub columns: Option<u32>,
    pub rows: Option<u32>,
    pub frames: Option<u32>,
    pub frame_ms: u32,
    pub mode: TextureAnimationMode,
    pub blend: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextureReference {
    pub name: String,
    pub animation: Option<TextureAnimation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureSheetLayout {
    pub columns: u32,
    pub rows: u32,
    pub frames: u32,
    pub frame_width: u32,
    pub frame_height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureAnimationSample {
    pub frame: u32,
    pub next_frame: u32,
    pub blend: f32,
}

impl Default for TextureAnimation {
    fn default() -> Self {
        Self {
            columns: None,
            rows: None,
            frames: None,
            frame_ms: TEXTURE_ANIMATION_DEFAULT_FRAME_MS,
            mode: TextureAnimationMode::Loop,
            blend: false,
        }
    }
}

impl TextureReference {
    pub fn still(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            animation: None,
        }
    }

    pub fn from_json(value: &Value) -> Result<Self, TextureAnimationError> {
        match value {
            Value::String(name) => Ok(Self::still(name.as_str())),
            Value::Object(object) if is_texture_sheet(object) => Ok(Self {
                name: object
                    .get(SHEET_KEY)
                    .and_then(Value::as_str)
                    .filter(|name| !name.is_empty())
                    .ok_or(TextureAnimationError::InvalidSheet)?
                    .to_string(),
                animation: Some(TextureAnimation::from_object(object)?),
            }),
            _ => Err(TextureAnimationError::InvalidReference),
        }
    }

    pub fn to_json(&self) -> Value {
        let Some(animation) = &self.animation else {
            return json!(self.name);
        };
        let mut object = Map::new();
        object.insert(SHEET_KEY.to_string(), json!(self.name));
        for (key, value) in [
            ("columns", animation.columns),
            ("rows", animation.rows),
            ("frames", animation.frames),
        ] {
            if let Some(value) = value {
                object.insert(key.to_string(), json!(value));
            }
        }
        object.insert("frame_ms".to_string(), json!(animation.frame_ms));
        if animation.mode == TextureAnimationMode::PingPong {
            object.insert("mode".to_string(), json!(MODE_PING_PONG));
        }
        if animation.blend {
            object.insert("blend".to_string(), json!(true));
        }
        Value::Object(object)
    }
}

impl TextureAnimation {
    pub fn layout(
        &self,
        width: u32,
        height: u32,
    ) -> Result<TextureSheetLayout, TextureAnimationError> {
        let (columns, rows) = match (self.columns, self.rows) {
            (None, None) => {
                let side = width.min(height).max(1);
                (width.div_ceil(side), height.div_ceil(side))
            }
            (columns, rows) => (columns.unwrap_or(1), rows.unwrap_or(1)),
        };
        if columns == 0
            || rows == 0
            || width < columns
            || height < rows
            || !width.is_multiple_of(columns)
            || !height.is_multiple_of(rows)
        {
            return Err(TextureAnimationError::UnevenGrid {
                width,
                height,
                columns,
                rows,
            });
        }
        let available = columns * rows;
        let frames = self.frames.unwrap_or(available);
        if frames > available {
            return Err(TextureAnimationError::MissingFrames {
                available,
                requested: frames,
            });
        }
        if !(2..=TEXTURE_ANIMATION_FRAME_LIMIT).contains(&frames) {
            return Err(TextureAnimationError::FrameCount(frames));
        }
        Ok(TextureSheetLayout {
            columns,
            rows,
            frames,
            frame_width: width / columns,
            frame_height: height / rows,
        })
    }

    pub fn pack_face(&self, base_layer: u32, frames: u32) -> u32 {
        let mut packed = (base_layer & TEXTURE_FACE_LAYER_MASK)
            | (((frames - 1) & TEXTURE_FACE_FRAME_COUNT_MASK) << TEXTURE_FACE_FRAME_COUNT_SHIFT)
            | (self.duration_units() << TEXTURE_FACE_DURATION_SHIFT);
        if self.mode == TextureAnimationMode::PingPong {
            packed |= TEXTURE_FACE_PING_PONG_BIT;
        }
        if self.blend {
            packed |= TEXTURE_FACE_BLEND_BIT;
        }
        packed
    }

    pub fn sample(&self, frames: u32, time_seconds: f64) -> TextureAnimationSample {
        let cycle = match self.mode {
            TextureAnimationMode::Loop => frames,
            TextureAnimationMode::PingPong => (2 * frames).saturating_sub(2),
        }
        .max(1);
        let frame_seconds =
            f64::from(self.duration_units() * TEXTURE_ANIMATION_TIME_UNIT_MS) / 1000.0;
        let position = (time_seconds / frame_seconds).rem_euclid(f64::from(cycle));
        let step = (position as u32).min(cycle - 1);
        let fold = |step: u32| if step < frames { step } else { cycle - step };
        TextureAnimationSample {
            frame: fold(step),
            next_frame: fold((step + 1) % cycle),
            blend: if self.blend {
                (position - f64::from(step)) as f32
            } else {
                0.0
            },
        }
    }

    fn duration_units(&self) -> u32 {
        ((self.frame_ms + TEXTURE_ANIMATION_TIME_UNIT_MS / 2) / TEXTURE_ANIMATION_TIME_UNIT_MS)
            .clamp(1, TEXTURE_FACE_DURATION_MASK)
    }

    fn from_object(object: &Map<String, Value>) -> Result<Self, TextureAnimationError> {
        let mut animation = Self::default();
        for (key, value) in object {
            match key.as_str() {
                SHEET_KEY => {}
                "columns" => animation.columns = Some(read_integer(value, "columns", 1, 256)?),
                "rows" => animation.rows = Some(read_integer(value, "rows", 1, 256)?),
                "frames" => {
                    animation.frames = Some(read_integer(
                        value,
                        "frames",
                        2,
                        TEXTURE_ANIMATION_FRAME_LIMIT,
                    )?);
                }
                "frame_ms" => {
                    animation.frame_ms = read_integer(
                        value,
                        "frame_ms",
                        TEXTURE_ANIMATION_TIME_UNIT_MS,
                        TEXTURE_ANIMATION_MAX_FRAME_MS,
                    )?;
                }
                "mode" => {
                    animation.mode = match value.as_str() {
                        Some(MODE_LOOP) => TextureAnimationMode::Loop,
                        Some(MODE_PING_PONG) => TextureAnimationMode::PingPong,
                        _ => return Err(TextureAnimationError::InvalidMode),
                    };
                }
                "blend" => {
                    animation.blend = value.as_bool().ok_or(TextureAnimationError::InvalidBlend)?;
                }
                _ => return Err(TextureAnimationError::UnknownField(key.clone())),
            }
        }
        Ok(animation)
    }
}

impl TextureSheetLayout {
    pub fn frame_pixels(&self, sheet_pixels: &[u8], frame: u32) -> Vec<u8> {
        let row_bytes = self.frame_width as usize * 4;
        let sheet_row_bytes = row_bytes * self.columns as usize;
        let first_row = (frame / self.columns * self.frame_height) as usize;
        let first_byte = (frame % self.columns) as usize * row_bytes;
        let mut pixels = Vec::with_capacity(row_bytes * self.frame_height as usize);
        for row in first_row..first_row + self.frame_height as usize {
            let start = row * sheet_row_bytes + first_byte;
            pixels.extend_from_slice(&sheet_pixels[start..start + row_bytes]);
        }
        pixels
    }
}

pub fn is_texture_sheet(object: &Map<String, Value>) -> bool {
    object.contains_key(SHEET_KEY)
}

pub fn texture_face_layer(packed_face: u32) -> u32 {
    packed_face & TEXTURE_FACE_LAYER_MASK
}

fn read_integer(
    value: &Value,
    field: &'static str,
    minimum: u32,
    maximum: u32,
) -> Result<u32, TextureAnimationError> {
    value
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
        .filter(|number| (minimum..=maximum).contains(number))
        .ok_or(TextureAnimationError::OutOfRange {
            field,
            minimum,
            maximum,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(value: Value) -> Result<TextureReference, TextureAnimationError> {
        TextureReference::from_json(&value)
    }

    fn animation(value: Value) -> TextureAnimation {
        parse(value).unwrap().animation.unwrap()
    }

    #[test]
    fn references_survive_the_round_trip() {
        for value in [
            json!("pedra"),
            json!({ "sheet": "lava", "frame_ms": 100 }),
            json!({
                "sheet": "core:lava", "columns": 4, "rows": 2, "frames": 7,
                "frame_ms": 250, "mode": "ping_pong", "blend": true
            }),
        ] {
            assert_eq!(parse(value.clone()).unwrap().to_json(), value);
        }
    }

    #[test]
    fn invalid_fields_are_refused() {
        for value in [
            json!({ "sheet": "" }),
            json!({ "sheet": "lava", "frame_ms": 0 }),
            json!({ "sheet": "lava", "frames": 65 }),
            json!({ "sheet": "lava", "rows": 1.5 }),
            json!({ "sheet": "lava", "mode": "random" }),
            json!({ "sheet": "lava", "blend": 1 }),
            json!({ "sheet": "lava", "speed": 2 }),
            json!(3),
        ] {
            assert!(parse(value.clone()).is_err(), "{value}");
        }
    }

    #[test]
    fn strips_are_split_into_square_frames() {
        let strip = animation(json!({ "sheet": "lava" }));
        let vertical = strip.layout(16, 64).unwrap();
        assert_eq!((vertical.columns, vertical.rows, vertical.frames), (1, 4, 4));
        let horizontal = strip.layout(96, 16).unwrap();
        assert_eq!((horizontal.columns, horizontal.rows), (6, 1));
        assert_eq!(strip.layout(16, 16), Err(TextureAnimationError::FrameCount(1)));
        assert!(matches!(
            strip.layout(16, 40),
            Err(TextureAnimationError::UnevenGrid { .. })
        ));
        assert!(matches!(
            animation(json!({ "sheet": "lava", "rows": 2, "frames": 3 })).layout(16, 32),
            Err(TextureAnimationError::MissingFrames { .. })
        ));
    }

    #[test]
    fn frames_follow_reading_order() {
        let layout = animation(json!({ "sheet": "lava", "columns": 2, "rows": 2, "frames": 3 }))
            .layout(4, 2)
            .unwrap();
        let sheet: Vec<u8> = (0..8).flat_map(|pixel| [pixel; 4]).collect();
        let reds = |frame| -> Vec<u8> {
            layout.frame_pixels(&sheet, frame).iter().step_by(4).copied().collect()
        };
        assert_eq!(reds(0), [0, 1]);
        assert_eq!(reds(1), [2, 3]);
        assert_eq!(reds(2), [4, 5]);
    }

    #[test]
    fn packed_fields_do_not_overlap() {
        let widest = TextureAnimation {
            frame_ms: TEXTURE_ANIMATION_MAX_FRAME_MS,
            mode: TextureAnimationMode::PingPong,
            blend: true,
            ..TextureAnimation::default()
        };
        let packed = widest.pack_face(TEXTURE_FACE_LAYER_MASK, TEXTURE_ANIMATION_FRAME_LIMIT);
        assert_eq!(packed, u32::MAX >> 1);
        let simple = TextureAnimation::default().pack_face(37, 8);
        assert_eq!(texture_face_layer(simple), 37);
        assert_eq!(simple, 37 | (7 << 12) | (10 << 18));
    }

    #[test]
    fn loop_and_ping_pong_visit_the_expected_frames() {
        let visited = |mode| -> Vec<u32> {
            let animation = TextureAnimation {
                mode,
                ..TextureAnimation::default()
            };
            (0..8)
                .map(|step| animation.sample(4, f64::from(step) * 0.1 + 0.05).frame)
                .collect()
        };
        assert_eq!(visited(TextureAnimationMode::Loop), [0, 1, 2, 3, 0, 1, 2, 3]);
        assert_eq!(visited(TextureAnimationMode::PingPong), [0, 1, 2, 3, 2, 1, 0, 1]);
    }

    #[test]
    fn blending_moves_towards_the_next_frame() {
        let blended = TextureAnimation {
            blend: true,
            ..TextureAnimation::default()
        };
        let sample = blended.sample(4, 0.375);
        assert_eq!((sample.frame, sample.next_frame), (3, 0));
        assert!((sample.blend - 0.75).abs() < 1e-4);
        assert_eq!(TextureAnimation::default().sample(4, 0.375).blend, 0.0);
    }
}
