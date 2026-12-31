use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const MAX_ECS_COMPONENT_SIZE_BYTES: usize = 4_096;
pub const MAX_ECS_QUERY_COLUMNS: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentFieldKind {
    #[default]
    F32,
    F64,
    I32,
    U32,
    I64,
    U64,
    I16,
    U16,
    I8,
    U8,
    Bool,
    Vec2F32,
    Vec3F32,
    Vec4F32,
    Vec3I32,
    BlockRef,
    StructureRef,
    MobSpeciesRef,
    BlockTagRef,
    MobTagRef,
    StructureTagRef,
    ColorRgb,
    Enum,
}

impl ComponentFieldKind {
    pub fn all() -> &'static [Self] {
        &[
            Self::F32,
            Self::F64,
            Self::I32,
            Self::U32,
            Self::I64,
            Self::U64,
            Self::I16,
            Self::U16,
            Self::I8,
            Self::U8,
            Self::Bool,
            Self::Vec2F32,
            Self::Vec3F32,
            Self::Vec4F32,
            Self::Vec3I32,
            Self::BlockRef,
            Self::StructureRef,
            Self::MobSpeciesRef,
            Self::BlockTagRef,
            Self::MobTagRef,
            Self::StructureTagRef,
            Self::ColorRgb,
            Self::Enum,
        ]
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F64 => "f64",
            Self::I32 => "i32",
            Self::U32 => "u32",
            Self::I64 => "i64",
            Self::U64 => "u64",
            Self::I16 => "i16",
            Self::U16 => "u16",
            Self::I8 => "i8",
            Self::U8 => "u8",
            Self::Bool => "bool",
            Self::Vec2F32 => "vec2",
            Self::Vec3F32 => "vec3",
            Self::Vec4F32 => "vec4",
            Self::Vec3I32 => "ivec3",
            Self::BlockRef => "Bloco",
            Self::StructureRef => "Estrutura",
            Self::MobSpeciesRef => "Mob",
            Self::BlockTagRef => "Tag de Bloco",
            Self::MobTagRef => "Tag de Mob",
            Self::StructureTagRef => "Tag de Estrutura",
            Self::ColorRgb => "Cor RGB",
            Self::Enum => "Enum",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F64 => "f64",
            Self::I32 => "i32",
            Self::U32 => "u32",
            Self::I64 => "i64",
            Self::U64 => "u64",
            Self::I16 => "i16",
            Self::U16 => "u16",
            Self::I8 => "i8",
            Self::U8 => "u8",
            Self::Bool => "bool",
            Self::Vec2F32 => "vec2_f32",
            Self::Vec3F32 => "vec3_f32",
            Self::Vec4F32 => "vec4_f32",
            Self::Vec3I32 => "vec3_i32",
            Self::BlockRef => "block_ref",
            Self::StructureRef => "structure_ref",
            Self::MobSpeciesRef => "mob_species_ref",
            Self::BlockTagRef => "block_tag_ref",
            Self::MobTagRef => "mob_tag_ref",
            Self::StructureTagRef => "structure_tag_ref",
            Self::ColorRgb => "color_rgb",
            Self::Enum => "enum",
        }
    }

    pub fn default_json_value(self) -> Value {
        match self {
            Self::F32 | Self::F64 => json!(0.0),
            Self::I32 | Self::U32 | Self::I64 | Self::U64 | Self::I16 | Self::U16 | Self::I8
            | Self::U8 | Self::Enum => json!(0),
            Self::Bool => json!(false),
            Self::Vec2F32 => json!([0.0, 0.0]),
            Self::Vec3F32 | Self::ColorRgb => json!([0.0, 0.0, 0.0]),
            Self::Vec4F32 => json!([0.0, 0.0, 0.0, 1.0]),
            Self::Vec3I32 => json!([0, 0, 0]),
            Self::BlockRef
            | Self::StructureRef
            | Self::MobSpeciesRef
            | Self::BlockTagRef
            | Self::MobTagRef
            | Self::StructureTagRef => {
                json!("")
            }
        }
    }

    pub fn rust_type(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F64 => "f64",
            Self::I32 => "i32",
            Self::U32 | Self::BlockRef | Self::StructureRef | Self::MobSpeciesRef | Self::Enum => {
                "u32"
            }
            Self::I64 => "i64",
            Self::U64 | Self::BlockTagRef | Self::MobTagRef | Self::StructureTagRef => "u64",
            Self::I16 => "i16",
            Self::U16 => "u16",
            Self::I8 => "i8",
            Self::U8 => "u8",
            Self::Bool => "VoxBool",
            Self::Vec2F32 => "[f32; 2]",
            Self::Vec3F32 | Self::ColorRgb => "[f32; 3]",
            Self::Vec4F32 => "[f32; 4]",
            Self::Vec3I32 => "[i32; 3]",
        }
    }

    pub fn pod_size_align(self) -> (usize, usize) {
        match self {
            Self::Bool | Self::I8 | Self::U8 => (1, 1),
            Self::I16 | Self::U16 => (2, 2),
            Self::F32
            | Self::I32
            | Self::U32
            | Self::BlockRef
            | Self::StructureRef
            | Self::MobSpeciesRef
            | Self::Enum => (4, 4),
            Self::F64
            | Self::I64
            | Self::U64
            | Self::BlockTagRef
            | Self::MobTagRef
            | Self::StructureTagRef => (8, 8),
            Self::Vec2F32 => (8, 4),
            Self::Vec3F32 | Self::ColorRgb | Self::Vec3I32 => (12, 4),
            Self::Vec4F32 => (16, 4),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComponentFieldSpec {
    pub name: String,
    pub kind: ComponentFieldKind,
    #[serde(default)]
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enum_variants: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
}

impl ComponentFieldSpec {
    pub fn default_new(name: String, kind: ComponentFieldKind) -> Self {
        Self {
            name,
            kind,
            default: kind.default_json_value(),
            min: None,
            max: None,
            step: None,
            enum_variants: Vec::new(),
            tooltip: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComponentOrigin {
    Native,
    Dependency,
    #[default]
    Local,
}

impl ComponentOrigin {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Native => "Nativo",
            Self::Dependency => "Dep",
            Self::Local => "Mod",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComponentSchemaAsset {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub struct_name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub is_tag: bool,
    #[serde(default = "default_allowed_targets")]
    pub allowed_targets: Vec<String>,
    #[serde(default)]
    pub fields: Vec<ComponentFieldSpec>,
    #[serde(skip)]
    pub origin: ComponentOrigin,
}

impl ComponentSchemaAsset {
    pub fn default_new(mod_id: &str, stem: &str) -> Self {
        let clean_stem = sanitize_component_stem(stem);
        Self {
            schema_version: 1,
            id: format!("{mod_id}:{clean_stem}"),
            struct_name: to_pascal_case(&clean_stem),
            display_name: clean_stem.replace('_', " "),
            category: "Geral".to_string(),
            is_tag: false,
            allowed_targets: default_allowed_targets(),
            fields: vec![ComponentFieldSpec::default_new(
                "value".to_string(),
                ComponentFieldKind::F32,
            )],
            origin: ComponentOrigin::Local,
        }
    }

    pub fn stem(&self) -> String {
        let raw = self.id.split(':').next_back().unwrap_or(&self.id);
        sanitize_component_stem(raw)
    }

    pub fn allows_target(&self, target: &str) -> bool {
        self.allowed_targets.is_empty() || self.allowed_targets.iter().any(|t| t == target)
    }

    pub fn default_object_value(&self) -> Value {
        let mut map = Map::new();
        if !self.is_tag {
            for field in &self.fields {
                map.insert(field.name.clone(), field.default.clone());
            }
        }
        Value::Object(map)
    }

    pub fn sorted_fields_and_layout(&self) -> (Vec<&ComponentFieldSpec>, usize, usize, usize) {
        if self.is_tag || self.fields.is_empty() {
            return (Vec::new(), 0, 1, 0);
        }
        let mut ordered: Vec<&ComponentFieldSpec> = self.fields.iter().collect();
        ordered.sort_by(|left, right| {
            let (_, la) = left.kind.pod_size_align();
            let (_, ra) = right.kind.pod_size_align();
            ra.cmp(&la)
        });
        let mut offset = 0usize;
        let mut max_align = 1usize;
        for field in &ordered {
            let (sz, al) = field.kind.pod_size_align();
            max_align = max_align.max(al);
            offset = align_up(offset, al);
            offset += sz;
        }
        let total = align_up(offset, max_align);
        let trailing_pad = total.saturating_sub(offset);
        (ordered, total, max_align, trailing_pad)
    }

    pub fn preview_rust_struct(&self) -> String {
        let struct_name = if self.struct_name.trim().is_empty() {
            "CustomComponent"
        } else {
            self.struct_name.trim()
        };
        if self.is_tag || self.fields.is_empty() {
            return format!(
                "#[repr(C)]\n#[derive(Clone, Copy, Default, Pod, Zeroable, Component)]\n#[component(name = \"{}\")]\npub struct {struct_name};\n",
                self.id
            );
        }
        let (ordered, _, _, trailing_pad) = self.sorted_fields_and_layout();
        let mut out = format!(
            "#[repr(C)]\n#[derive(Clone, Copy, Default, Pod, Zeroable, Component)]\n#[component(name = \"{}\")]\npub struct {struct_name} {{\n",
            self.id
        );
        for field in ordered {
            out.push_str(&format!(
                "    pub {}: {},\n",
                field.name,
                field.kind.rust_type()
            ));
        }
        if trailing_pad > 0 {
            out.push_str(&format!("    pub _pad: [u8; {trailing_pad}],\n"));
        }
        out.push_str("}\n");
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryAccessMode {
    #[default]
    Read,
    Write,
    With,
    Without,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryColumnSpec {
    pub component: String,
    #[serde(default)]
    pub access: QueryAccessMode,
    #[serde(default)]
    pub binding: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemStageSpec {
    FixedEveryTick,
    FixedFast,
    FixedMedium,
    #[default]
    FixedSlow,
    FixedVerySlow,
    FixedCustomInterval {
        period: u32,
        phase: u32,
    },
    PostFixed,
}

impl SystemStageSpec {
    pub fn display_label(self) -> &'static str {
        match self {
            Self::FixedEveryTick => "Todo tick (60 Hz)",
            Self::FixedFast => "Rápido (20 Hz)",
            Self::FixedMedium => "Médio (6 Hz)",
            Self::FixedSlow => "Lento (2 Hz)",
            Self::FixedVerySlow => "Muito lento (1 Hz)",
            Self::FixedCustomInterval { .. } => "Intervalo customizado",
            Self::PostFixed => "Pós-fixed",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventFilterKind {
    #[default]
    Block,
    BlockTag,
    Structure,
    StructureTag,
    MobSpecies,
    MobTag,
    EntityComponent,
}

impl EventFilterKind {
    pub fn display_label(self) -> &'static str {
        match self {
            Self::Block => "Bloco",
            Self::BlockTag => "Tag de Bloco",
            Self::Structure => "Estrutura",
            Self::StructureTag => "Tag de Estrutura",
            Self::MobSpecies => "Espécie de Mob",
            Self::MobTag => "Tag de Mob",
            Self::EntityComponent => "Componente",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Block => "Bloco",
            Self::BlockTag => "Tag",
            Self::Structure => "Estrutura",
            Self::StructureTag => "STag",
            Self::MobSpecies => "Mob",
            Self::MobTag => "MTag",
            Self::EntityComponent => "Comp",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventFilterSpec {
    pub kind: EventFilterKind,
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct EventSchemaAsset {
    pub id: &'static str,
    pub display_name: &'static str,
    pub supported_filters: &'static [EventFilterKind],
}

pub fn native_event_catalog() -> &'static [EventSchemaAsset] {
    &[
        EventSchemaAsset {
            id: "vox:block_broken",
            display_name: "Bloco quebrado",
            supported_filters: &[EventFilterKind::Block, EventFilterKind::BlockTag],
        },
        EventSchemaAsset {
            id: "vox:block_placed",
            display_name: "Bloco colocado",
            supported_filters: &[EventFilterKind::Block, EventFilterKind::BlockTag],
        },
        EventSchemaAsset {
            id: "vox:structure_spawned",
            display_name: "Estrutura gerada",
            supported_filters: &[EventFilterKind::Structure],
        },
        EventSchemaAsset {
            id: "vox:structure_unloaded",
            display_name: "Estrutura descarregada",
            supported_filters: &[EventFilterKind::Structure],
        },
        EventSchemaAsset {
            id: "vox:structure_voxel_broken",
            display_name: "Voxel de estrutura quebrado",
            supported_filters: &[
                EventFilterKind::Structure,
                EventFilterKind::Block,
                EventFilterKind::BlockTag,
            ],
        },
        EventSchemaAsset {
            id: "vox:structure_voxel_replaced",
            display_name: "Voxel de estrutura substituído",
            supported_filters: &[
                EventFilterKind::Structure,
                EventFilterKind::Block,
                EventFilterKind::BlockTag,
            ],
        },
        EventSchemaAsset {
            id: "vox:chunk_loaded",
            display_name: "Chunk carregado",
            supported_filters: &[],
        },
        EventSchemaAsset {
            id: "vox:chunk_unloaded",
            display_name: "Chunk descarregado",
            supported_filters: &[],
        },
        EventSchemaAsset {
            id: "vox:neighbor_changed",
            display_name: "Vizinho alterado",
            supported_filters: &[EventFilterKind::Block, EventFilterKind::BlockTag],
        },
        EventSchemaAsset {
            id: "vox:random_voxel_tick",
            display_name: "Tick aleatório de voxel",
            supported_filters: &[EventFilterKind::Block, EventFilterKind::BlockTag],
        },
        EventSchemaAsset {
            id: "vox:random_surface_tick",
            display_name: "Tick aleatório de superfície",
            supported_filters: &[EventFilterKind::Block, EventFilterKind::BlockTag],
        },
        EventSchemaAsset {
            id: "vox:random_mob_tick",
            display_name: "Tick aleatório de mob",
            supported_filters: &[EventFilterKind::MobTag],
        },
        EventSchemaAsset {
            id: "vox:random_structure_tick",
            display_name: "Tick aleatório de estrutura",
            supported_filters: &[EventFilterKind::Structure, EventFilterKind::StructureTag],
        },
        EventSchemaAsset {
            id: "vox:random_chunk_tick",
            display_name: "Tick aleatório de chunk",
            supported_filters: &[],
        },
    ]
}

pub fn find_native_event(event_id: &str) -> Option<&'static EventSchemaAsset> {
    native_event_catalog()
        .iter()
        .find(|entry| entry.id == event_id)
}

fn default_true() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SystemSchemaAsset {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub fn_name: String,
    #[serde(default)]
    pub stage: SystemStageSpec,
    #[serde(default)]
    pub include_entity_id: bool,
    #[serde(default)]
    pub query: Vec<QueryColumnSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_read: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_write: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub event_filters: Vec<EventFilterSpec>,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub reactive_only: bool,
    #[serde(default = "default_target_language")]
    pub target_language: String,
    #[serde(skip)]
    pub origin: ComponentOrigin,
}

impl SystemSchemaAsset {
    pub fn default_new(mod_id: &str, stem: &str) -> Self {
        let clean_stem = sanitize_component_stem(stem);
        Self {
            schema_version: 1,
            id: format!("{mod_id}:{clean_stem}"),
            fn_name: format!("{clean_stem}_system"),
            stage: SystemStageSpec::FixedSlow,
            include_entity_id: false,
            query: Vec::new(),
            message_read: None,
            message_write: None,
            event_filters: Vec::new(),
            reactive_only: true,
            target_language: default_target_language(),
            origin: ComponentOrigin::Local,
        }
    }

    pub fn stem(&self) -> String {
        let raw = self.id.split(':').next_back().unwrap_or(&self.id);
        sanitize_component_stem(raw)
    }
}

pub fn native_system_catalog() -> Vec<SystemSchemaAsset> {
    let col = |component: &str, access: QueryAccessMode, binding: &str| QueryColumnSpec {
        component: component.to_string(),
        access,
        binding: binding.to_string(),
    };
    vec![
        SystemSchemaAsset {
            schema_version: 1,
            id: "vox:mob_herbivore_ai".to_string(),
            fn_name: "mob_utility_ai_system".to_string(),
            stage: SystemStageSpec::FixedFast,
            include_entity_id: true,
            query: vec![
                col("vox:mob_species_id", QueryAccessMode::Read, "species"),
                col("vox:mob_herbivore_ai", QueryAccessMode::Read, "ai"),
                col("vox:mob_movement_config", QueryAccessMode::Read, "movement"),
                col("vox:transform", QueryAccessMode::Read, "transform"),
                col("vox:mob_locomotion", QueryAccessMode::Write, "locomotion"),
                col("vox:mob_vitals", QueryAccessMode::Write, "vitals"),
                col("vox:mob_brain_state", QueryAccessMode::Write, "brain"),
                col("vox:mob_animation_intent", QueryAccessMode::Write, "anim"),
            ],
            message_read: None,
            message_write: None,
            event_filters: Vec::new(),
            reactive_only: true,
            target_language: "rust".to_string(),
            origin: ComponentOrigin::Native,
        },
        SystemSchemaAsset {
            schema_version: 1,
            id: "vox:mob_steering".to_string(),
            fn_name: "mob_steering_system".to_string(),
            stage: SystemStageSpec::FixedEveryTick,
            include_entity_id: false,
            query: vec![
                col("vox:mob_species_id", QueryAccessMode::Read, "species"),
                col("vox:mob_movement_config", QueryAccessMode::Read, "movement"),
                col("vox:transform", QueryAccessMode::Read, "transform"),
                col("vox:mob_locomotion", QueryAccessMode::Write, "locomotion"),
            ],
            message_read: None,
            message_write: None,
            event_filters: Vec::new(),
            reactive_only: true,
            target_language: "rust".to_string(),
            origin: ComponentOrigin::Native,
        },
        SystemSchemaAsset {
            schema_version: 1,
            id: "vox:mob_locomotion".to_string(),
            fn_name: "mob_locomotion_system".to_string(),
            stage: SystemStageSpec::FixedEveryTick,
            include_entity_id: false,
            query: vec![
                col("vox:transform", QueryAccessMode::Write, "transform"),
                col("vox:velocity", QueryAccessMode::Write, "velocity"),
                col("vox:mob_locomotion", QueryAccessMode::Write, "locomotion"),
            ],
            message_read: None,
            message_write: None,
            event_filters: Vec::new(),
            reactive_only: true,
            target_language: "rust".to_string(),
            origin: ComponentOrigin::Native,
        },
    ]
}

pub fn native_component_catalog() -> Vec<ComponentSchemaAsset> {
    vec![
        native_schema(
            "vox:transform",
            "Transform",
            "Transformação",
            "Núcleo",
            &["mob"],
            vec![
                native_field("position", ComponentFieldKind::Vec3F32, json!([0.0, 0.0, 0.0])),
                native_field("rotation", ComponentFieldKind::Vec3F32, json!([0.0, 0.0, 0.0])),
            ],
        ),
        native_schema(
            "vox:velocity",
            "Velocity",
            "Velocidade",
            "Física",
            &["mob"],
            vec![native_field(
                "linear",
                ComponentFieldKind::Vec3F32,
                json!([0.0, 0.0, 0.0]),
            )],
        ),
        native_schema(
            "vox:voxel_position",
            "VoxelPosition",
            "Posição Voxel",
            "Núcleo",
            &["block"],
            vec![native_field(
                "coord",
                ComponentFieldKind::Vec3I32,
                json!([0, 0, 0]),
            )],
        ),
        native_schema(
            "vox:voxel_block_id",
            "VoxelBlockId",
            "ID do Bloco",
            "Núcleo",
            &["block"],
            vec![native_field("block_id", ComponentFieldKind::U32, json!(0))],
        ),
        native_schema(
            "vox:last_simulated_tick",
            "LastSimulatedTick",
            "Último Tick Simulado",
            "Núcleo",
            &["block", "structure"],
            vec![native_field("tick", ComponentFieldKind::U64, json!(0))],
        ),
        native_schema(
            "vox:dynamic_voxel_light",
            "DynamicVoxelLight",
            "Luz Voxel Dinâmica",
            "Iluminação",
            &["block"],
            vec![
                native_field("intensity_scale", ComponentFieldKind::F32, json!(1.0)),
                native_field("range_scale", ComponentFieldKind::F32, json!(1.0)),
                native_field("flicker_boost", ComponentFieldKind::F32, json!(0.0)),
                native_field("active", ComponentFieldKind::U32, json!(1)),
            ],
        ),
        ComponentSchemaAsset {
            schema_version: 1,
            id: "vox:player_tag".to_string(),
            struct_name: "PlayerTag".to_string(),
            display_name: "Tag Jogador".to_string(),
            category: "Núcleo".to_string(),
            is_tag: true,
            allowed_targets: Vec::new(),
            fields: Vec::new(),
            origin: ComponentOrigin::Native,
        },
        native_schema(
            "vox:mob_species_id",
            "MobSpeciesId",
            "Espécie do Mob",
            "Mobs",
            &["mob"],
            vec![native_field("species_id", ComponentFieldKind::U16, json!(0))],
        ),
        native_schema(
            "vox:mob_locomotion",
            "MobLocomotion",
            "Locomoção do Mob",
            "Mobs",
            &["mob"],
            vec![
                native_field("desired_velocity_xz", ComponentFieldKind::Vec2F32, json!([0.0, 0.0])),
                native_field("velocity", ComponentFieldKind::Vec3F32, json!([0.0, 0.0, 0.0])),
                native_field("yaw_radians", ComponentFieldKind::F32, json!(0.0)),
                native_field("max_step_up", ComponentFieldKind::F32, json!(1.05)),
                native_field("min_step_width", ComponentFieldKind::F32, json!(0.25)),
                native_field("snap_to_ground", ComponentFieldKind::F32, json!(0.5)),
                native_field("half_extents", ComponentFieldKind::Vec3F32, json!([0.45, 0.55, 0.45])),
                native_field("grounded", ComponentFieldKind::U8, json!(0)),
                native_field("frozen", ComponentFieldKind::U8, json!(0)),
                native_field("jump_requested", ComponentFieldKind::U8, json!(0)),
                native_field("locomotion_mode", ComponentFieldKind::U8, json!(0)),
            ],
        ),
        native_schema(
            "vox:mob_perception",
            "MobPerception",
            "Percepção do Mob",
            "Mobs",
            &["mob"],
            vec![
                native_field("vision_radius", ComponentFieldKind::F32, json!(12.0)),
                native_field("hearing_radius", ComponentFieldKind::F32, json!(6.0)),
                native_field("block_scan_radius", ComponentFieldKind::I32, json!(6)),
                native_field("fov_cos", ComponentFieldKind::F32, json!(-1.0)),
                native_field("require_los", ComponentFieldKind::U8, json!(0)),
                native_field("nearest_threat_pos", ComponentFieldKind::Vec3F32, json!([0.0, 0.0, 0.0])),
                native_field("nearest_threat_dist", ComponentFieldKind::F32, json!(0.0)),
                native_field("threat_kind", ComponentFieldKind::U8, json!(0)),
                native_field("nearest_threat_entity_bits", ComponentFieldKind::U64, json!(0)),
            ],
        ),
        native_schema(
            "vox:mob_diet",
            "MobDiet",
            "Dieta do Mob",
            "Mobs",
            &["mob"],
            vec![
                native_field("edible_block_tag_hashes", ComponentFieldKind::BlockTagRef, json!("edible_grass")),
                native_field("edible_block_tag_count", ComponentFieldKind::U32, json!(1)),
                native_field("search_radius", ComponentFieldKind::I32, json!(12)),
                native_field("hunger_decay_per_second", ComponentFieldKind::F32, json!(0.03)),
                native_field("graze_duration_seconds", ComponentFieldKind::F32, json!(2.0)),
                native_field("satiety_gain", ComponentFieldKind::F32, json!(0.55)),
                native_field("grazed_replacement_block_id", ComponentFieldKind::BlockRef, json!("core:terra")),
                native_field("hysteresis_bonus", ComponentFieldKind::F32, json!(0.28)),
            ],
        ),
        native_schema(
            "vox:mob_fear",
            "MobFear",
            "Medo do Mob",
            "Mobs",
            &["mob"],
            vec![
                native_field("fear_mob_tag_hashes", ComponentFieldKind::MobTagRef, json!("predator")),
                native_field("fear_block_tag_hashes", ComponentFieldKind::BlockTagRef, json!("hazard")),
                native_field("fear_mob_tag_count", ComponentFieldKind::U32, json!(0)),
                native_field("fear_block_tag_count", ComponentFieldKind::U32, json!(0)),
                native_field("trigger_distance", ComponentFieldKind::F32, json!(6.5)),
                native_field("safe_distance", ComponentFieldKind::F32, json!(11.0)),
                native_field("fear_flags", ComponentFieldKind::U32, json!(1)),
            ],
        ),
        native_schema(
            "vox:mob_ground_locomotion",
            "MobGroundLocomotion",
            "Locomoção Terrestre",
            "Mobs",
            &["mob"],
            vec![
                native_field("avoid_block_tag_hashes", ComponentFieldKind::BlockTagRef, json!("")),
                native_field("avoid_block_tag_count", ComponentFieldKind::U32, json!(0)),
                native_field("walk_speed", ComponentFieldKind::F32, json!(2.8)),
                native_field("flee_speed", ComponentFieldKind::F32, json!(5.2)),
                native_field("half_extents", ComponentFieldKind::Vec3F32, json!([0.45, 0.55, 0.45])),
                native_field("max_step_up", ComponentFieldKind::U8, json!(1)),
                native_field("max_safe_drop", ComponentFieldKind::U8, json!(3)),
            ],
        ),
        native_schema(
            "vox:mob_aerial_locomotion",
            "MobAerialLocomotion",
            "Locomoção Aérea",
            "Mobs",
            &["mob"],
            vec![
                native_field("perch_block_tag_hashes", ComponentFieldKind::BlockTagRef, json!("")),
                native_field("perch_block_tag_count", ComponentFieldKind::U32, json!(0)),
                native_field("cruise_speed", ComponentFieldKind::F32, json!(3.6)),
                native_field("flee_speed", ComponentFieldKind::F32, json!(6.2)),
                native_field("min_agl", ComponentFieldKind::F32, json!(3.0)),
                native_field("max_agl", ComponentFieldKind::F32, json!(10.0)),
                native_field("vertical_speed", ComponentFieldKind::F32, json!(2.5)),
                native_field("obstacle_avoid_radius", ComponentFieldKind::F32, json!(2.5)),
                native_field("perch_chance", ComponentFieldKind::F32, json!(0.15)),
                native_field("perch_timer", ComponentFieldKind::F32, json!(0.0)),
                native_field("aerial_flags", ComponentFieldKind::U32, json!(2)),
                native_field("target_altitude", ComponentFieldKind::F32, json!(5.0)),
            ],
        ),
        native_schema(
            "vox:mob_brain_override",
            "MobBrainOverride",
            "Override de IA",
            "Mobs",
            &["mob"],
            vec![
                native_field("override_action", ComponentFieldKind::U8, json!(0)),
                native_field("override_priority", ComponentFieldKind::U8, json!(0)),
                native_field("active", ComponentFieldKind::U8, json!(0)),
                native_field("ttl_ticks", ComponentFieldKind::U32, json!(0)),
                native_field("target_pos", ComponentFieldKind::Vec3F32, json!([0.0, 0.0, 0.0])),
                native_field("has_target_pos", ComponentFieldKind::U32, json!(0)),
                native_field("target_entity_bits", ComponentFieldKind::U64, json!(0)),
            ],
        ),
        native_schema(
            "vox:mob_lifecycle",
            "MobLifecycle",
            "Ciclo de Vida",
            "Mobs",
            &["mob"],
            vec![
                native_field("age_seconds", ComponentFieldKind::F32, json!(0.0)),
                native_field("adult_age_seconds", ComponentFieldKind::F32, json!(0.0)),
                native_field("max_age_seconds", ComponentFieldKind::F32, json!(0.0)),
                native_field("baby_scale", ComponentFieldKind::F32, json!(0.5)),
                native_field("scale", ComponentFieldKind::F32, json!(1.0)),
                native_field("litter_cooldown_seconds", ComponentFieldKind::F32, json!(0.0)),
                native_field("death_timer_seconds", ComponentFieldKind::F32, json!(0.0)),
                native_field("lifecycle_flags", ComponentFieldKind::U32, json!(1)),
                native_field("damage_cause", ComponentFieldKind::U32, json!(0)),
            ],
        ),
        native_schema(
            "vox:mob_predation",
            "MobPredation",
            "Caça",
            "Mobs",
            &["mob"],
            vec![
                native_field("prey_mob_tag_hashes", ComponentFieldKind::MobTagRef, json!("")),
                native_field("prey_mob_tag_count", ComponentFieldKind::U32, json!(0)),
                native_field("hunt_speed", ComponentFieldKind::F32, json!(4.6)),
                native_field("attack_reach", ComponentFieldKind::F32, json!(1.6)),
                native_field("attack_damage", ComponentFieldKind::F32, json!(0.35)),
                native_field("attack_interval_seconds", ComponentFieldKind::F32, json!(1.0)),
                native_field("satiety_gain", ComponentFieldKind::F32, json!(0.6)),
                native_field("give_up_seconds", ComponentFieldKind::F32, json!(3.0)),
                native_field("attack_cooldown_seconds", ComponentFieldKind::F32, json!(0.0)),
            ],
        ),
        native_schema(
            "vox:mob_herd",
            "MobHerd",
            "Rebanho",
            "Mobs",
            &["mob"],
            vec![
                native_field("companion_mob_tag_hash", ComponentFieldKind::MobTagRef, json!("")),
                native_field("herd_radius", ComponentFieldKind::F32, json!(14.0)),
                native_field("cohesion", ComponentFieldKind::F32, json!(0.6)),
                native_field("alert_radius", ComponentFieldKind::F32, json!(10.0)),
                native_field("alert_max_hops", ComponentFieldKind::U32, json!(2)),
                native_field("alert_timer_seconds", ComponentFieldKind::F32, json!(0.0)),
                native_field("alert_hops", ComponentFieldKind::U32, json!(0)),
                native_field("alert_position", ComponentFieldKind::Vec3F32, json!([0.0, 0.0, 0.0])),
            ],
        ),
        native_schema(
            "vox:mob_needs",
            "MobNeeds",
            "Necessidades",
            "Mobs",
            &["mob"],
            vec![
                native_field("thirst", ComponentFieldKind::F32, json!(0.0)),
                native_field("sleepiness", ComponentFieldKind::F32, json!(0.0)),
                native_field("loneliness", ComponentFieldKind::F32, json!(0.0)),
                native_field("thirst_per_second", ComponentFieldKind::F32, json!(0.004)),
                native_field("sleepiness_per_second", ComponentFieldKind::F32, json!(0.002)),
                native_field("loneliness_per_second", ComponentFieldKind::F32, json!(0.01)),
                native_field("drink_seconds", ComponentFieldKind::F32, json!(3.0)),
                native_field("water_search_radius", ComponentFieldKind::F32, json!(14.0)),
                native_field("sleep_start_day_fraction", ComponentFieldKind::F32, json!(0.8)),
                native_field("sleep_end_day_fraction", ComponentFieldKind::F32, json!(0.25)),
                native_field("needs_flags", ComponentFieldKind::U32, json!(3)),
            ],
        ),
        native_schema(
            "vox:mob_home",
            "MobHome",
            "Abrigo",
            "Mobs",
            &["mob"],
            vec![
                native_field("home_position", ComponentFieldKind::Vec3F32, json!([0.0, 0.0, 0.0])),
                native_field("home_radius", ComponentFieldKind::F32, json!(4.0)),
                native_field("home_flags", ComponentFieldKind::U32, json!(6)),
            ],
        ),
        native_schema(
            "vox:mob_aquatic_locomotion",
            "MobAquaticLocomotion",
            "Locomoção Aquática",
            "Mobs",
            &["mob"],
            vec![
                native_field("swim_speed", ComponentFieldKind::F32, json!(2.6)),
                native_field("flee_speed", ComponentFieldKind::F32, json!(5.0)),
                native_field("vertical_speed", ComponentFieldKind::F32, json!(1.8)),
                native_field("min_depth", ComponentFieldKind::F32, json!(0.5)),
                native_field("max_depth", ComponentFieldKind::F32, json!(12.0)),
                native_field("buoyancy", ComponentFieldKind::F32, json!(1.0)),
                native_field("obstacle_avoid_radius", ComponentFieldKind::F32, json!(1.6)),
                native_field("max_out_of_water_seconds", ComponentFieldKind::F32, json!(12.0)),
                native_field("out_of_water_seconds", ComponentFieldKind::F32, json!(0.0)),
                native_field("target_depth", ComponentFieldKind::F32, json!(0.0)),
                native_field("aquatic_flags", ComponentFieldKind::U32, json!(0)),
            ],
        ),
        native_schema(
            "vox:explosive_fuse",
            "ExplosiveFuse",
            "Pavio Explosivo",
            "Blocos",
            &["block"],
            vec![
                native_field("remaining_ticks", ComponentFieldKind::U32, json!(60)),
                native_field("power", ComponentFieldKind::F32, json!(4.0)),
                native_field("radius", ComponentFieldKind::F32, json!(4.0)),
                native_field("knockback_impulse", ComponentFieldKind::F32, json!(12.0)),
                native_field("entity_damage", ComponentFieldKind::F32, json!(20.0)),
                native_field("fire_chance", ComponentFieldKind::F32, json!(0.0)),
                native_field("chain_delay_ticks", ComponentFieldKind::U32, json!(15)),
                native_field("flags", ComponentFieldKind::U32, json!(3)),
            ],
        ),
        native_schema(
            "vox:fuel_burner",
            "FuelBurner",
            "Queimador de Combustível",
            "Iluminação",
            &["block"],
            vec![
                native_field("remaining_seconds", ComponentFieldKind::F32, json!(60.0)),
                native_field("max_seconds", ComponentFieldKind::F32, json!(60.0)),
                native_field("low_fuel_threshold", ComponentFieldKind::F32, json!(15.0)),
                native_field("depleted_block_id", ComponentFieldKind::BlockRef, json!("core:tocha_apagada")),
                native_field("burn_rate", ComponentFieldKind::F32, json!(1.0)),
                native_field("flags", ComponentFieldKind::U32, json!(7)),
            ],
        ),
        native_schema(
            "vox:light_animator",
            "LightAnimator",
            "Animador de Luz",
            "Iluminação",
            &["block"],
            vec![
                native_field("profile", ComponentFieldKind::U8, json!(1)),
                native_field("base_intensity", ComponentFieldKind::F32, json!(1.0)),
                native_field("base_range", ComponentFieldKind::F32, json!(1.0)),
                native_field("amplitude", ComponentFieldKind::F32, json!(0.15)),
                native_field("frequency_hz", ComponentFieldKind::F32, json!(3.0)),
                native_field("phase_offset", ComponentFieldKind::F32, json!(0.0)),
            ],
        ),
        native_schema(
            "vox:audio_trigger_box",
            "AudioTriggerBox",
            "Caixa de Som",
            "Áudio",
            &["block", "mob"],
            vec![
                native_field("minimum", ComponentFieldKind::Vec3F32, json!([-4.0, -4.0, -4.0])),
                native_field("maximum", ComponentFieldKind::Vec3F32, json!([4.0, 4.0, 4.0])),
                native_field("fade_blocks", ComponentFieldKind::F32, json!(1.0)),
                native_field("zone_id", ComponentFieldKind::U32, json!(0)),
                native_field("enter_sound_id", ComponentFieldKind::U32, json!(0)),
                native_field("exit_sound_id", ComponentFieldKind::U32, json!(0)),
                native_field("priority", ComponentFieldKind::I32, json!(0)),
            ],
        ),
        native_schema(
            "vox:wind_source",
            "WindSource",
            "Fonte de Vento",
            "Vento",
            &["block", "mob"],
            vec![
                native_field("direction", ComponentFieldKind::Vec3F32, json!([0.0, 0.0, 1.0])),
                native_field("range", ComponentFieldKind::F32, json!(8.0)),
                native_field("radius", ComponentFieldKind::F32, json!(1.5)),
                native_field("strength", ComponentFieldKind::F32, json!(18.0)),
                native_field("flags", ComponentFieldKind::U32, json!(0)),
            ],
        ),
        native_schema(
            "vox:wind_resistance",
            "WindResistance",
            "Resistência ao Vento",
            "Vento",
            &["mob"],
            vec![native_field("resistance", ComponentFieldKind::F32, json!(0.5))],
        ),
        native_schema(
            "vox:mob_movement_config",
            "MobMovementConfig",
            "Movimento do Mob",
            "Mobs",
            &["mob"],
            vec![
                native_field("walk_speed", ComponentFieldKind::F32, json!(2.8)),
                native_field("flee_speed", ComponentFieldKind::F32, json!(5.2)),
                native_field("half_extents", ComponentFieldKind::Vec3F32, json!([0.45, 0.55, 0.45])),
                native_field("max_step_up", ComponentFieldKind::U8, json!(1)),
                native_field("max_safe_drop", ComponentFieldKind::U8, json!(3)),
                native_field("reserved", ComponentFieldKind::U16, json!(0)),
            ],
        ),
        native_schema(
            "vox:mob_herbivore_ai",
            "MobHerbivoreAi",
            "IA Herbívora",
            "Mobs",
            &["mob"],
            vec![
                native_field("edible_tag_hash", ComponentFieldKind::BlockTagRef, json!("edible_grass")),
                native_field("perception_radius", ComponentFieldKind::I32, json!(12)),
                native_field("flee_trigger_distance", ComponentFieldKind::F32, json!(6.5)),
                native_field("flee_safe_distance", ComponentFieldKind::F32, json!(11.0)),
                native_field("hysteresis_bonus", ComponentFieldKind::F32, json!(0.28)),
                native_field("hunger_decay_per_second", ComponentFieldKind::F32, json!(0.03)),
                native_field("graze_duration_seconds", ComponentFieldKind::F32, json!(2.0)),
                native_field("graze_satiety_gain", ComponentFieldKind::F32, json!(0.55)),
                native_field("grazed_replacement_block_id", ComponentFieldKind::BlockRef, json!("core:terra")),
            ],
        ),
        native_schema(
            "vox:mob_vitals",
            "MobVitals",
            "Vitais do Mob",
            "Mobs",
            &["mob"],
            vec![
                native_field("health", ComponentFieldKind::F32, json!(1.0)),
                native_field("hunger", ComponentFieldKind::F32, json!(0.35)),
                native_field("fear", ComponentFieldKind::F32, json!(0.0)),
                native_field("energy", ComponentFieldKind::F32, json!(1.0)),
                native_field("ai_phase", ComponentFieldKind::U16, json!(0)),
                native_field("reserved", ComponentFieldKind::U16, json!(0)),
            ],
        ),
        native_schema(
            "vox:mob_brain_state",
            "MobBrainState",
            "Estado da IA",
            "Mobs",
            &["mob"],
            vec![
                native_field("active_action", ComponentFieldKind::U8, json!(0)),
                native_field("sub_stage", ComponentFieldKind::U8, json!(0)),
                native_field("reserved", ComponentFieldKind::U16, json!(0)),
                native_field("action_timer", ComponentFieldKind::F32, json!(0.0)),
                native_field("hysteresis_bonus", ComponentFieldKind::F32, json!(0.25)),
                native_field("target_voxel", ComponentFieldKind::Vec3I32, json!([0, 0, 0])),
                native_field("has_target_voxel", ComponentFieldKind::U32, json!(0)),
                native_field("target_entity_bits", ComponentFieldKind::U64, json!(0)),
            ],
        ),
        native_schema(
            "vox:mob_animation_intent",
            "MobAnimationIntent",
            "Intenção de Animação",
            "Mobs",
            &["mob"],
            vec![
                native_field("action_id", ComponentFieldKind::U8, json!(0)),
                native_field("sub_stage", ComponentFieldKind::U8, json!(0)),
                native_field("grounded", ComponentFieldKind::U8, json!(0)),
                native_field("frozen", ComponentFieldKind::U8, json!(0)),
                native_field("speed_ratio", ComponentFieldKind::F32, json!(0.0)),
                native_field("look_target", ComponentFieldKind::Vec3F32, json!([0.0, 0.0, 0.0])),
                native_field("has_look_target", ComponentFieldKind::U32, json!(0)),
            ],
        ),
        native_schema(
            "vox:structure_instance",
            "StructureInstance",
            "Instância de Estrutura",
            "Estruturas",
            &["structure"],
            vec![
                native_field("structure_id", ComponentFieldKind::U32, json!(0)),
                native_field("instance_index", ComponentFieldKind::U32, json!(0)),
                native_field("instance_generation", ComponentFieldKind::U32, json!(0)),
                native_field("rotation_yaw", ComponentFieldKind::U32, json!(0)),
                native_field("anchor", ComponentFieldKind::Vec3I32, json!([0, 0, 0])),
            ],
        ),
    ]
}

pub fn parse_mob_custom_components(raw_json: &str) -> BTreeMap<String, Value> {
    let Ok(value) = serde_json::from_str::<Value>(raw_json) else {
        return BTreeMap::new();
    };
    value
        .get("components")
        .and_then(Value::as_object)
        .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

pub fn write_mob_custom_components(raw_json: &str, components: &BTreeMap<String, Value>) -> String {
    let mut root = serde_json::from_str::<Value>(raw_json).unwrap_or_else(|_| json!({}));
    if let Some(obj) = root.as_object_mut() {
        if components.is_empty() {
            obj.remove("components");
        } else {
            let mut map = Map::new();
            for (key, value) in components {
                map.insert(key.clone(), value.clone());
            }
            obj.insert("components".to_string(), Value::Object(map));
        }
    }
    serde_json::to_string_pretty(&root).unwrap_or_else(|_| raw_json.to_string())
}

pub fn sanitize_component_stem(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == '_' || ch == '-' || ch == ' ') && !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "componente".to_string()
    } else {
        out
    }
}

pub fn to_pascal_case(raw: &str) -> String {
    let mut out = String::new();
    for part in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    if out.is_empty() {
        "CustomComponent".to_string()
    } else {
        out
    }
}

fn default_schema_version() -> u32 {
    1
}

fn default_allowed_targets() -> Vec<String> {
    vec![
        "block".to_string(),
        "mob".to_string(),
        "structure".to_string(),
    ]
}

fn default_target_language() -> String {
    "rust".to_string()
}

fn native_schema(
    id: &str,
    struct_name: &str,
    display_name: &str,
    category: &str,
    targets: &[&str],
    fields: Vec<ComponentFieldSpec>,
) -> ComponentSchemaAsset {
    ComponentSchemaAsset {
        schema_version: 1,
        id: id.to_string(),
        struct_name: struct_name.to_string(),
        display_name: display_name.to_string(),
        category: category.to_string(),
        is_tag: false,
        allowed_targets: targets.iter().map(|s| (*s).to_string()).collect(),
        fields,
        origin: ComponentOrigin::Native,
    }
}

fn native_field(name: &str, kind: ComponentFieldKind, default: Value) -> ComponentFieldSpec {
    ComponentFieldSpec {
        name: name.to_string(),
        kind,
        default,
        min: None,
        max: None,
        step: None,
        enum_variants: Vec::new(),
        tooltip: None,
    }
}

fn align_up(value: usize, align: usize) -> usize {
    let mask = align.saturating_sub(1);
    (value + mask) & !mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_catalog_and_pod_layout_sorting() {
        let catalog = native_component_catalog();
        assert!(catalog.iter().any(|c| c.id == "vox:dynamic_voxel_light"));
        assert!(catalog.iter().any(|c| c.id == "vox:structure_instance"));

        let schema = ComponentSchemaAsset {
            schema_version: 1,
            id: "test:mixed".to_string(),
            struct_name: "Mixed".to_string(),
            display_name: "Mixed".to_string(),
            category: "Teste".to_string(),
            is_tag: false,
            allowed_targets: default_allowed_targets(),
            fields: vec![
                ComponentFieldSpec::default_new("flag".to_string(), ComponentFieldKind::Bool),
                ComponentFieldSpec::default_new("power".to_string(), ComponentFieldKind::F32),
                ComponentFieldSpec::default_new("tag".to_string(), ComponentFieldKind::BlockTagRef),
            ],
            origin: ComponentOrigin::Local,
        };
        let (ordered, total_size, max_align, trailing_pad) = schema.sorted_fields_and_layout();
        assert_eq!(ordered[0].name, "tag");
        assert_eq!(ordered[1].name, "power");
        assert_eq!(ordered[2].name, "flag");
        assert_eq!(max_align, 8);
        assert_eq!(total_size, 16);
        assert_eq!(trailing_pad, 3);
        let preview = schema.preview_rust_struct();
        assert!(preview.contains("pub _pad: [u8; 3]"));
        assert!(preview.contains("pub flag: VoxBool"));
    }

    #[test]
    fn mob_custom_components_roundtrip() {
        let raw = r#"{"name":"herbivore_pilot","rig":"core:herbivore_pilot"}"#;
        let mut comps = BTreeMap::new();
        comps.insert("core:extra".to_string(), json!({ "level": 3 }));
        let updated = write_mob_custom_components(raw, &comps);
        let parsed = parse_mob_custom_components(&updated);
        assert_eq!(parsed.get("core:extra"), Some(&json!({ "level": 3 })));
        let cleared = write_mob_custom_components(&updated, &BTreeMap::new());
        assert!(parse_mob_custom_components(&cleared).is_empty());
    }
}
