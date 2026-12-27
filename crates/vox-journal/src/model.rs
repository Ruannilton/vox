use std::borrow::Cow;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SubjectKind {
    Session,
    Game,
    Player,
    Mob,
    Entity,
    Structure,
    Chunk,
    Vram,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubjectId {
    pub kind: SubjectKind,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JournalSource {
    Main,
    VoxelWorker,
    FluidWorker,
    Gpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ElementKind {
    U8,
    U16,
    U32,
    U64,
    I8,
    I32,
    F32,
    BlockId,
    Hex32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArrayLayout {
    Linear,
    ChunkVoxels,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalArray {
    pub element: ElementKind,
    pub components: u8,
    pub layout: ArrayLayout,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrayWindow {
    pub element: ElementKind,
    pub total_bytes: u64,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum JournalValue {
    Bool(bool),
    Unsigned(u64),
    Signed(i64),
    Float(f32),
    Double(f64),
    Text(String),
    IntegerVector([i32; 3]),
    FloatVector([f32; 3]),
    Array(JournalArray),
    Window(ArrayWindow),
}

pub type JournalFields = Vec<(Cow<'static, str>, JournalValue)>;

#[derive(Clone, Debug, PartialEq)]
pub enum JournalChange {
    Update(JournalFields),
    Event {
        name: Cow<'static, str>,
        fields: JournalFields,
    },
    ClearFields {
        prefix: Cow<'static, str>,
    },
    Removed,
}

impl SubjectKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Game => "game",
            Self::Player => "player",
            Self::Mob => "mob",
            Self::Entity => "entity",
            Self::Structure => "structure",
            Self::Chunk => "chunk",
            Self::Vram => "vram",
        }
    }

    pub(crate) fn group(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Game => "game",
            Self::Player => "player",
            Self::Mob => "mobs",
            Self::Entity => "entities",
            Self::Structure => "structures",
            Self::Chunk => "chunks",
            Self::Vram => "vram",
        }
    }
}

impl SubjectId {
    pub fn new(kind: SubjectKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
        }
    }
}

impl fmt::Display for SubjectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.kind.label(), self.name)
    }
}

impl JournalSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::VoxelWorker => "voxel_worker",
            Self::FluidWorker => "fluid_worker",
            Self::Gpu => "gpu",
        }
    }
}

impl ElementKind {
    pub fn size(self) -> usize {
        match self {
            Self::U8 | Self::I8 => 1,
            Self::U16 | Self::BlockId => 2,
            Self::U32 | Self::I32 | Self::F32 | Self::Hex32 => 4,
            Self::U64 => 8,
        }
    }
}

macro_rules! value_from {
    ($($source:ty => $variant:ident as $target:ty),* $(,)?) => {
        $(
            impl From<$source> for JournalValue {
                fn from(value: $source) -> Self {
                    Self::$variant(value as $target)
                }
            }
        )*
    };
}

value_from!(
    u8 => Unsigned as u64,
    u16 => Unsigned as u64,
    u32 => Unsigned as u64,
    u64 => Unsigned as u64,
    usize => Unsigned as u64,
    i8 => Signed as i64,
    i16 => Signed as i64,
    i32 => Signed as i64,
    i64 => Signed as i64,
);

impl From<bool> for JournalValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<f32> for JournalValue {
    fn from(value: f32) -> Self {
        Self::Float(value)
    }
}

impl From<f64> for JournalValue {
    fn from(value: f64) -> Self {
        Self::Double(value)
    }
}

impl From<String> for JournalValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for JournalValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<[i32; 3]> for JournalValue {
    fn from(value: [i32; 3]) -> Self {
        Self::IntegerVector(value)
    }
}

impl From<[f32; 3]> for JournalValue {
    fn from(value: [f32; 3]) -> Self {
        Self::FloatVector(value)
    }
}

impl From<JournalArray> for JournalValue {
    fn from(value: JournalArray) -> Self {
        Self::Array(value)
    }
}

impl From<ArrayWindow> for JournalValue {
    fn from(value: ArrayWindow) -> Self {
        Self::Window(value)
    }
}
