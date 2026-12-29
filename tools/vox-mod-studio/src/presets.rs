use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use vox_vpack::{DEFAULT_WFC_ATTEMPTS, WfcFaces, WfcPiece, WfcRules, WfcTerrain};

use crate::model::{
    BlockAsset, BlockExplosiveSpec, BlockFuelSpec, BlockLightSpec, BlockMeshSpec,
    BlockRandomTickerSpec, LightKind, ModProject, ProceduralStructureAsset, StaticStructureAsset,
};
use crate::ore_model::OreAsset;
use crate::vegetation_model::VegetationAsset;
use crate::wfc_structure::WfcStructureAsset;

pub(crate) const MOB_PRESETS: &[PresetDescriptor<MobPresetKind>] = &[
    PresetDescriptor {
        kind: MobPresetKind::Herbivore,
        title: "Mob herbívoro",
        description: "Percepção, dieta em blocos comestíveis, fuga de perigo e locomoção terrestre.",
    },
    PresetDescriptor {
        kind: MobPresetKind::Ground,
        title: "Mob terrestre",
        description: "Percepção e locomoção terrestre com degrau e queda segura.",
    },
    PresetDescriptor {
        kind: MobPresetKind::Aerial,
        title: "Mob voador",
        description: "Voo livre com altitude AGL, desvio de obstáculos e pouso opcional.",
    },
    PresetDescriptor {
        kind: MobPresetKind::Blank,
        title: "Mob em branco",
        description: "Definição mínima apenas com movimento básico.",
    },
];

pub(crate) const BLOCK_PRESETS: &[PresetDescriptor<BlockPresetKind>] = &[
    PresetDescriptor {
        kind: BlockPresetKind::Plant,
        title: "Vegetal / Planta",
        description: "Malha em cruz, requer solo, colapsa sem suporte e espalha por tick aleatório.",
    },
    PresetDescriptor {
        kind: BlockPresetKind::ColumnPlant,
        title: "Vegetal colunar",
        description: "Tipo cacto com crescimento vertical até altura máxima.",
    },
    PresetDescriptor {
        kind: BlockPresetKind::TreeSapling,
        title: "Muda de árvore",
        description: "Planta que cresce em uma estrutura de árvore via tick aleatório.",
    },
    PresetDescriptor {
        kind: BlockPresetKind::AgingBlock,
        title: "Bloco com estágios",
        description: "Transforma-se em outro bloco ao longo do tempo (oxidação/maturação).",
    },
    PresetDescriptor {
        kind: BlockPresetKind::Explosive,
        title: "Bloco explosivo",
        description: "Detona ao quebrar ou em reação em cadeia com raio e potência configuráveis.",
    },
    PresetDescriptor {
        kind: BlockPresetKind::FuelLight,
        title: "Bloco luminoso (combustível)",
        description: "Luz pontual dinâmica com queima de combustível e cintilação.",
    },
    PresetDescriptor {
        kind: BlockPresetKind::Blank,
        title: "Bloco sólido em branco",
        description: "Cubo padrão sem comportamentos adicionais.",
    },
];

const WFC_AREA_PIECE_SIZE: [u32; 3] = [8, 5, 8];
const WFC_AREA_PASSAGE: &str = "passagem";
const WFC_AREA_WALL: &str = "parede";
const WFC_AREA_OPEN_SKY: &str = "livre";
const WFC_AREA_PIECES: &[WfcAreaPiece] = &[
    WfcAreaPiece {
        suffix: "sala",
        openings: [true, false, false, false],
        weight: 6,
        minimum_count: 4,
    },
    WfcAreaPiece {
        suffix: "corredor",
        openings: [true, true, false, false],
        weight: 12,
        minimum_count: 0,
    },
    WfcAreaPiece {
        suffix: "curva",
        openings: [true, false, true, false],
        weight: 10,
        minimum_count: 0,
    },
    WfcAreaPiece {
        suffix: "bifurcacao",
        openings: [true, true, true, false],
        weight: 8,
        minimum_count: 4,
    },
    WfcAreaPiece {
        suffix: "cruzamento",
        openings: [true, true, true, true],
        weight: 4,
        minimum_count: 2,
    },
];

pub(crate) const STRUCTURE_PRESETS: &[PresetDescriptor<StructurePresetKind>] = &[
    PresetDescriptor {
        kind: StructurePresetKind::StaticTree,
        title: "Árvore estática",
        description: "Tronco e copa pré-montados em grade 5×7×5 prontos para editar.",
    },
    PresetDescriptor {
        kind: StructurePresetKind::ProceduralTree,
        title: "Árvore procedural",
        description: "Gerador procedural_tree parametrizado (altura, galhos e copa).",
    },
    PresetDescriptor {
        kind: StructurePresetKind::TreeWithSaplingKit,
        title: "Árvore + Muda (kit completo)",
        description: "Cria uma árvore estática e já vincula um bloco de muda correspondente.",
    },
    PresetDescriptor {
        kind: StructurePresetKind::StaticEmpty,
        title: "Estrutura estática vazia",
        description: "Grade 8×8×8 vazia para construção manual.",
    },
    PresetDescriptor {
        kind: StructurePresetKind::ProceduralEmpty,
        title: "Estrutura dinâmica vazia",
        description: "Estrutura procedural vazia para associar a um script.",
    },
    PresetDescriptor {
        kind: StructurePresetKind::WfcArea,
        title: "Área modular (WFC)",
        description: "Masmorra, cidade ou cenário montado com peças que se encaixam.",
    },
];

pub(crate) const VEGETATION_PRESETS: &[PresetDescriptor<VegetationPresetKind>] = &[
    PresetDescriptor {
        kind: VegetationPresetKind::FlowerPatch,
        title: "Flor em manchas",
        description: "Muitas flores juntas em alguns pontos e quase nenhuma fora deles.",
    },
    PresetDescriptor {
        kind: VegetationPresetKind::Tree,
        title: "Árvore",
        description: "Estrutura espaçada, longe de outras árvores e fora de encostas.",
    },
    PresetDescriptor {
        kind: VegetationPresetKind::Shore,
        title: "Planta de beira d'água",
        description: "Pilha de blocos, como junco ou cana, a até 3 blocos da água.",
    },
    PresetDescriptor {
        kind: VegetationPresetKind::Underwater,
        title: "Planta submersa",
        description: "Alga que cresce do fundo e para na superfície da água.",
    },
    PresetDescriptor {
        kind: VegetationPresetKind::NearTrees,
        title: "Planta perto de árvores",
        description: "Cogumelo ou samambaia que só nasce perto de espécies com a tag 'arvore'.",
    },
    PresetDescriptor {
        kind: VegetationPresetKind::Blank,
        title: "Espécie em branco",
        description: "Só o bloco e a densidade; nasce em qualquer lugar seco.",
    },
];

pub(crate) const ORE_PRESETS: &[PresetDescriptor<OrePresetKind>] = &[
    PresetDescriptor {
        kind: OrePresetKind::CommonVein,
        title: "Veio comum",
        description: "Minério frequente em pedra natural, ideal para ferro ou carvão.",
    },
    PresetDescriptor {
        kind: OrePresetKind::DeepRare,
        title: "Raro profundo",
        description: "Distribuição triangular em baixas altitudes, evitando ar e água.",
    },
    PresetDescriptor {
        kind: OrePresetKind::BiomeSpecific,
        title: "Específico de bioma",
        description: "Veio raro restrito a um bioma ou conjunto de biomas.",
    },
    PresetDescriptor {
        kind: OrePresetKind::CaveWall,
        title: "Parede de caverna",
        description: "Exige exposição ao ar para aflorar nas paredes das cavernas.",
    },
    PresetDescriptor {
        kind: OrePresetKind::Blank,
        title: "Minério em branco",
        description: "Regra mínima com bloco e parâmetros padrão.",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OrePresetKind {
    CommonVein,
    DeepRare,
    BiomeSpecific,
    CaveWall,
    Blank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PresetDescriptor<K> {
    pub(crate) kind: K,
    pub(crate) title: &'static str,
    pub(crate) description: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MobPresetKind {
    Herbivore,
    Ground,
    Aerial,
    Blank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlockPresetKind {
    Plant,
    ColumnPlant,
    TreeSapling,
    AgingBlock,
    Explosive,
    FuelLight,
    Blank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StructurePresetKind {
    StaticTree,
    ProceduralTree,
    TreeWithSaplingKit,
    StaticEmpty,
    ProceduralEmpty,
    WfcArea,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VegetationPresetKind {
    FlowerPatch,
    Tree,
    Shore,
    Underwater,
    NearTrees,
    Blank,
}

struct WfcAreaPiece {
    suffix: &'static str,
    openings: [bool; 4],
    weight: u32,
    minimum_count: u32,
}

pub(crate) fn build_mob_preset(project: &ModProject, kind: MobPresetKind) -> (String, String) {
    let prefix = match kind {
        MobPresetKind::Herbivore => "herbivoro",
        MobPresetKind::Ground => "mob_terrestre",
        MobPresetKind::Aerial => "mob_voador",
        MobPresetKind::Blank => "mob",
    };
    let name = next_unique_name(prefix, |candidate| {
        project.mob_definitions.contains_key(candidate)
    });
    let default_rig = project
        .blockbench_models
        .keys()
        .next()
        .or_else(|| project.mob_rigs.keys().next())
        .cloned()
        .unwrap_or_default();
    let grazed_replacement = pick_project_block_ref(
        project,
        &["terra", "dirt", "soil", "grama", "grass"],
        "core:terra",
    );

    let definition = match kind {
        MobPresetKind::Herbivore => json!({
            "name": name,
            "rig": default_rig,
            "tags": ["herbivore", "prey"],
            "animation_map": {
                "idle": "idle",
                "wander": "walk",
                "graze": "graze",
                "flee": "flee"
            },
            "components": {
                "vox:mob_perception": {
                    "vision_radius": 12.0,
                    "hearing_radius": 6.0,
                    "block_scan_radius": 6,
                    "fov_cos": -1.0,
                    "require_los": 0
                },
                "vox:mob_diet": {
                    "edible_block_tag_hashes": "edible_grass",
                    "edible_block_tag_count": 1,
                    "search_radius": 12,
                    "hunger_decay_per_second": 0.03,
                    "graze_duration_seconds": 2.0,
                    "satiety_gain": 0.55,
                    "grazed_replacement_block_id": grazed_replacement,
                    "hysteresis_bonus": 0.28
                },
                "vox:mob_fear": {
                    "fear_mob_tag_hashes": "predator",
                    "fear_block_tag_hashes": "hazard",
                    "fear_mob_tag_count": 1,
                    "fear_block_tag_count": 1,
                    "trigger_distance": 6.5,
                    "safe_distance": 11.0,
                    "fear_flags": 7
                },
                "vox:mob_ground_locomotion": {
                    "walk_speed": 2.8,
                    "flee_speed": 5.2,
                    "half_extents": [0.45, 0.55, 0.45],
                    "max_step_up": 1,
                    "max_safe_drop": 3
                },
                "vox:mob_movement_config": {
                    "walk_speed": 2.8,
                    "flee_speed": 5.2,
                    "half_extents": [0.45, 0.55, 0.45],
                    "max_step_up": 1,
                    "max_safe_drop": 3
                }
            }
        }),
        MobPresetKind::Ground => json!({
            "name": name,
            "rig": default_rig,
            "tags": ["ground"],
            "animation_map": {
                "idle": "idle",
                "wander": "walk",
                "flee": "flee"
            },
            "components": {
                "vox:mob_perception": {
                    "vision_radius": 10.0,
                    "hearing_radius": 5.0,
                    "block_scan_radius": 4,
                    "fov_cos": -1.0,
                    "require_los": 0
                },
                "vox:mob_ground_locomotion": {
                    "walk_speed": 3.0,
                    "flee_speed": 5.5,
                    "half_extents": [0.45, 0.55, 0.45],
                    "max_step_up": 1,
                    "max_safe_drop": 3
                },
                "vox:mob_movement_config": {
                    "walk_speed": 3.0,
                    "flee_speed": 5.5,
                    "half_extents": [0.45, 0.55, 0.45],
                    "max_step_up": 1,
                    "max_safe_drop": 3
                }
            }
        }),
        MobPresetKind::Aerial => json!({
            "name": name,
            "rig": default_rig,
            "tags": ["aerial", "ambient"],
            "animation_map": {
                "idle": "idle",
                "wander": "fly",
                "flee": "fly_fast"
            },
            "components": {
                "vox:mob_perception": {
                    "vision_radius": 14.0,
                    "hearing_radius": 6.0,
                    "block_scan_radius": 6,
                    "fov_cos": -1.0,
                    "require_los": 0
                },
                "vox:mob_fear": {
                    "trigger_distance": 5.0,
                    "safe_distance": 10.0,
                    "fear_flags": 1
                },
                "vox:mob_aerial_locomotion": {
                    "cruise_speed": 3.6,
                    "flee_speed": 6.2,
                    "min_agl": 3.0,
                    "max_agl": 10.0,
                    "vertical_speed": 2.5,
                    "obstacle_avoid_radius": 2.5,
                    "perch_chance": 0.15,
                    "perch_timer": 0.0,
                    "aerial_flags": 6,
                    "target_altitude": 6.0
                },
                "vox:mob_movement_config": {
                    "walk_speed": 3.6,
                    "flee_speed": 6.2,
                    "half_extents": [0.3, 0.25, 0.3],
                    "max_step_up": 1,
                    "max_safe_drop": 10
                }
            }
        }),
        MobPresetKind::Blank => json!({
            "name": name,
            "rig": default_rig,
            "components": {
                "vox:mob_movement_config": {
                    "walk_speed": 2.8,
                    "flee_speed": 5.2,
                    "half_extents": [0.45, 0.55, 0.45],
                    "max_step_up": 1,
                    "max_safe_drop": 3
                }
            }
        }),
    };

    let serialized = serde_json::to_string_pretty(&definition).unwrap_or_default();
    (name, serialized)
}

pub(crate) fn build_block_preset(
    project: &ModProject,
    kind: BlockPresetKind,
    linked_structure: Option<&str>,
) -> BlockAsset {
    let prefix = match kind {
        BlockPresetKind::Plant => "vegetal",
        BlockPresetKind::ColumnPlant => "planta_colunar",
        BlockPresetKind::TreeSapling => "muda_arvore",
        BlockPresetKind::AgingBlock => "bloco_estagio",
        BlockPresetKind::Explosive => "bloco_explosivo",
        BlockPresetKind::FuelLight => "bloco_luminoso",
        BlockPresetKind::Blank => "bloco",
    };
    let name = next_unique_name(prefix, |candidate| {
        project.blocks.iter().any(|block| block.name == candidate)
    });

    let texture_keywords: &[&str] = match kind {
        BlockPresetKind::Plant => &["plant", "grass", "grama", "flower", "flor", "fern", "bush"],
        BlockPresetKind::ColumnPlant => &["cactus", "cacto", "green", "verde", "plant"],
        BlockPresetKind::TreeSapling => &["sapling", "muda", "leaves", "folha", "plant"],
        BlockPresetKind::AgingBlock => &["copper", "cobre", "moss", "stone", "pedra"],
        BlockPresetKind::Explosive => &["tnt", "explosive", "red", "vermelho"],
        BlockPresetKind::FuelLight => &["torch", "tocha", "lamp", "glow", "light", "lantern"],
        BlockPresetKind::Blank => &["stone", "pedra"],
    };
    let texture = pick_project_texture(project, texture_keywords);
    let mut block = BlockAsset::default_new(name, texture);

    match kind {
        BlockPresetKind::Plant => {
            block.mesh = BlockMeshSpec::BuiltinCross;
            block.solid = false;
            block.transparent = true;
            block.cull_neighbors = false;
            block.cast_shadows = false;
            block.physics.blocking = false;
            block.tags = vec![
                "plant".to_string(),
                "flora".to_string(),
                "edible_grass".to_string(),
            ];
            block.placement_rules = Some(soil_condition());
            block.support_rules = Some(soil_break_support_rule());
            let mut extra = Map::new();
            extra.insert("radius".to_string(), json!(2));
            extra.insert("max_neighbors_in_radius".to_string(), json!(4));
            block.random_tickers.push(BlockRandomTickerSpec {
                ticker: "vox:block_spread".to_string(),
                mean_interval_seconds: 180.0,
                extra,
            });
        }
        BlockPresetKind::ColumnPlant => {
            block.mesh = BlockMeshSpec::BuiltinInsetCube { inset: 0.0625 };
            block.solid = false;
            block.transparent = true;
            block.cull_neighbors = false;
            block.physics.blocking = true;
            block.tags = vec!["plant".to_string(), "cactus".to_string()];
            block.placement_rules = Some(soil_condition());
            block.support_rules = Some(soil_break_support_rule());
            let mut extra = Map::new();
            extra.insert("max_height".to_string(), json!(3));
            block.random_tickers.push(BlockRandomTickerSpec {
                ticker: "vox:column_growth".to_string(),
                mean_interval_seconds: 120.0,
                extra,
            });
        }
        BlockPresetKind::TreeSapling => {
            block.mesh = BlockMeshSpec::BuiltinCross;
            block.solid = false;
            block.transparent = true;
            block.cull_neighbors = false;
            block.cast_shadows = false;
            block.physics.blocking = false;
            block.tags = vec!["sapling".to_string(), "plant".to_string()];
            block.placement_rules = Some(soil_condition());
            block.support_rules = Some(soil_break_support_rule());
            let target_structure = linked_structure
                .map(ToString::to_string)
                .or_else(|| {
                    project
                        .all_structure_names()
                        .into_iter()
                        .next()
                        .map(|structure_name| {
                            format!("{}:{}", project.manifest.id, structure_name)
                        })
                })
                .unwrap_or_else(|| "core:bushy_oak".to_string());
            let mut extra = Map::new();
            extra.insert("structure".to_string(), json!(target_structure));
            extra.insert("replaceable_tag".to_string(), json!("leaves"));
            block.random_tickers.push(BlockRandomTickerSpec {
                ticker: "vox:sapling_growth".to_string(),
                mean_interval_seconds: 180.0,
                extra,
            });
        }
        BlockPresetKind::AgingBlock => {
            let next_block = project
                .blocks
                .first()
                .map(|candidate| format!("{}:{}", project.manifest.id, candidate.name))
                .unwrap_or_else(|| "core:air".to_string());
            let mut extra = Map::new();
            extra.insert("next_block".to_string(), json!(next_block));
            block.random_tickers.push(BlockRandomTickerSpec {
                ticker: "vox:stage_transform".to_string(),
                mean_interval_seconds: 300.0,
                extra,
            });
        }
        BlockPresetKind::Explosive => {
            block.blast_resistance = Some(0.5);
            block.explosive = Some(BlockExplosiveSpec::default());
        }
        BlockPresetKind::FuelLight => {
            let depleted_block = pick_project_block_ref(
                project,
                &["apagada", "ash", "cinza", "stone", "pedra"],
                "",
            );
            block.emission = [1.0, 0.72, 0.35];
            block.light = Some(BlockLightSpec {
                kind: LightKind::Point,
                color: [1.0, 0.82, 0.5],
                intensity: 3.5,
                range: 9.0,
                flicker: 0.15,
                flicker_hz: 6.0,
                dynamic: true,
                ..BlockLightSpec::default()
            });
            block.fuel = Some(BlockFuelSpec {
                depleted_block: depleted_block.clone(),
                ..BlockFuelSpec::default()
            });
            block.custom_components.insert(
                "vox:fuel_burner".to_string(),
                json!({
                    "remaining_seconds": 60.0,
                    "max_seconds": 60.0,
                    "low_fuel_threshold": 15.0,
                    "depleted_block_id": depleted_block,
                    "burn_rate": 1.0,
                    "flags": 7
                }),
            );
            block.custom_components.insert(
                "vox:light_animator".to_string(),
                json!({
                    "profile": 1,
                    "base_intensity": 1.0,
                    "base_range": 1.0,
                    "amplitude": 0.15,
                    "frequency_hz": 6.0,
                    "phase_offset": 0.0
                }),
            );
            block.custom_components.insert(
                "vox:dynamic_voxel_light".to_string(),
                json!({
                    "intensity_scale": 1.0,
                    "range_scale": 1.0,
                    "flicker_boost": 0.15,
                    "active": 1
                }),
            );
        }
        BlockPresetKind::Blank => {}
    }

    block
}

pub(crate) fn build_static_tree_preset(project: &ModProject) -> StaticStructureAsset {
    let name = next_unique_name("arvore", |candidate| {
        project
            .static_structures
            .iter()
            .any(|structure| structure.name == candidate)
    });
    let log_block = pick_project_block_ref(
        project,
        &["log", "tronco", "madeira", "wood"],
        "core:oak_log",
    );
    let leaves_block = pick_project_block_ref(
        project,
        &["leaves", "folha", "leaf"],
        "core:oak_leaves",
    );

    let mut tree = StaticStructureAsset::default_new(name, [5, 7, 5]);
    tree.anchor_offset = [-2, 0, -2];
    tree.random_yaw = true;

    for y in 0..4 {
        tree.set(2, y, 2, Some(log_block.clone()));
    }
    for y in 3..=4 {
        for z in 0..5 {
            for x in 0..5 {
                let is_corner = (x == 0 || x == 4) && (z == 0 || z == 4);
                let is_trunk = y == 3 && x == 2 && z == 2;
                if !is_corner && !is_trunk {
                    tree.set(x, y, z, Some(leaves_block.clone()));
                }
            }
        }
    }
    for z in 1..=3 {
        for x in 1..=3 {
            tree.set(x, 5, z, Some(leaves_block.clone()));
        }
    }
    for (x, z) in [(2, 2), (1, 2), (3, 2), (2, 1), (2, 3)] {
        tree.set(x, 6, z, Some(leaves_block.clone()));
    }

    tree
}

pub(crate) fn build_procedural_tree_preset(project: &ModProject) -> ProceduralStructureAsset {
    let name = next_unique_name("arvore_procedural", |candidate| {
        project
            .procedural_structures
            .iter()
            .any(|structure| structure.name == candidate)
    });
    let log_block = pick_project_block_ref(
        project,
        &["log", "tronco", "madeira", "wood"],
        "core:oak_log",
    );
    let leaves_block = pick_project_block_ref(
        project,
        &["leaves", "folha", "leaf"],
        "core:oak_leaves",
    );

    let mut palette = BTreeMap::new();
    palette.insert("log".to_string(), log_block);
    palette.insert("leaves".to_string(), leaves_block);

    let mut params = BTreeMap::new();
    params.insert("min_height".to_string(), 10.0);
    params.insert("max_height".to_string(), 20.0);
    params.insert("min_trunk_radius".to_string(), 1.0);
    params.insert("max_trunk_radius".to_string(), 2.0);
    params.insert("min_branches".to_string(), 2.0);
    params.insert("max_branches".to_string(), 5.0);
    params.insert("leaf_cluster_radius".to_string(), 3.0);
    params.insert("root_chance".to_string(), 0.5);

    ProceduralStructureAsset {
        name,
        handler: "procedural_tree".to_string(),
        random_yaw: true,
        events: Vec::new(),
        tick_interval_ms: 0,
        carve_air: false,
        weathering: false,
        terrain_fit: None,
        roads: None,
        max_extents: [29, 36, 29],
        anchor_offset: [0, 0, 0],
        palette,
        params,
        custom_components: BTreeMap::new(),
        other_fields: Default::default(),
    }
}

pub(crate) fn build_wfc_area_preset(
    project: &ModProject,
) -> (WfcStructureAsset, Vec<StaticStructureAsset>) {
    let existing_names = project.all_structure_names();
    let name = next_unique_name("area", |candidate| {
        existing_names
            .iter()
            .any(|existing| existing == candidate || existing.starts_with(&format!("{candidate}_")))
    });
    let block = pick_project_block_ref(project, &["stone_brick", "tijolo", "brick", "pedra", "stone"], "core:pedra");
    let mut structures = Vec::with_capacity(WFC_AREA_PIECES.len());
    let mut pieces = vec![WfcPiece {
        structure: None,
        weight: 2,
        allow_rotation: false,
        min_count: 0,
        max_count: None,
        layers: None,
        terrain: WfcTerrain::Free,
        faces: wfc_area_faces([false; 4]),
    }];
    for piece in WFC_AREA_PIECES {
        let structure = build_wfc_area_piece(format!("{name}_{}", piece.suffix), piece, &block);
        pieces.push(WfcPiece {
            structure: Some(structure.name.clone()),
            weight: piece.weight,
            allow_rotation: true,
            min_count: piece.minimum_count,
            max_count: None,
            layers: None,
            terrain: WfcTerrain::Free,
            faces: wfc_area_faces(piece.openings),
        });
        structures.push(structure);
    }
    let closed_side = || vec![WFC_AREA_WALL.to_string()];
    let mut area = WfcStructureAsset {
        name,
        random_yaw: true,
        anchor_offset: [0, 0, 0],
        weathering: false,
        terrain_fit: None,
        roads: None,
        rules: WfcRules {
            piece_size: WFC_AREA_PIECE_SIZE,
            grid: [6, 1, 6],
            pieces,
            border: WfcFaces {
                east: closed_side(),
                west: closed_side(),
                south: closed_side(),
                north: closed_side(),
                up: Vec::new(),
                down: Vec::new(),
            },
            oriented: Vec::new(),
            passages: vec![WFC_AREA_PASSAGE.to_string()],
            carve_air: true,
            max_attempts: DEFAULT_WFC_ATTEMPTS,
        },
        other_fields: Map::new(),
    };
    area.center_anchor();
    (area, structures)
}

pub(crate) fn build_vegetation_preset(
    project: &ModProject,
    kind: VegetationPresetKind,
    biome_index: usize,
) -> VegetationAsset {
    let biome = project.biomes.get(biome_index).or_else(|| project.biomes.first());
    let biomes: Vec<&str> = biome.iter().map(|biome| biome.name.as_str()).collect();
    let soil: Vec<&str> = biome.iter().map(|biome| biome.surface_block.as_str()).collect();
    let block = |keywords: &[&str]| {
        find_block_name(project, keywords)
            .or_else(|| project.blocks.first().map(|block| block.name.clone()))
            .unwrap_or_default()
    };
    let (prefix, fields) = match kind {
        VegetationPresetKind::FlowerPatch => (
            "flor",
            json!({
                "name": "", "block": block(&["flor", "flower", "poppy", "tulip", "daisy"]),
                "tags": ["flor"], "biomes": biomes, "soil": soil,
                "density": 0.22, "spacing": 2, "priority": 20,
                "group": {"radius": 10, "distance": 80, "outside": 0.0}
            }),
        ),
        VegetationPresetKind::Tree => (
            "arvore",
            json!({
                "name": "", "structure": tree_structure_name(project),
                "tags": ["arvore"], "biomes": biomes, "soil": soil,
                "density": 0.01, "spacing": 8, "slope": {"max": 1.5},
                "avoid": [{"tag": "arvore", "radius": 6}]
            }),
        ),
        VegetationPresetKind::Shore => (
            "junco",
            json!({
                "name": "", "block": block(&["junco", "cana", "reed", "sugar"]),
                "tags": ["junco"], "biomes": biomes, "height": {"min": 1, "max": 3},
                "density": 0.35, "water_distance": {"max": 3}, "slope": {"max": 1.0},
                "priority": 40
            }),
        ),
        VegetationPresetKind::Underwater => (
            "alga",
            json!({
                "name": "", "block": block(&["kelp", "alga", "seagrass", "coral"]),
                "tags": ["aquatica"], "height": {"min": 2, "max": 6},
                "density": 0.2, "water_depth": {"min": 3},
                "group": {"radius": 16, "distance": 48, "outside": 0.02}
            }),
        ),
        VegetationPresetKind::NearTrees => (
            "cogumelo",
            json!({
                "name": "", "block": block(&["cogumelo", "mushroom", "fern", "samambaia"]),
                "tags": ["cogumelo"], "biomes": biomes, "soil": soil,
                "density": 0.05, "spacing": 3, "priority": 15,
                "near": [{"tag": "arvore", "radius": 5}]
            }),
        ),
        VegetationPresetKind::Blank => (
            "especie",
            json!({
                "name": "", "block": block(&["grass", "planta", "flor"]), "biomes": biomes,
                "density": 0.1
            }),
        ),
    };
    let name = next_unique_name(prefix, |candidate| {
        project.vegetation.iter().any(|species| species.name() == candidate)
    });
    let fields = fields.as_object().cloned().unwrap_or_default();
    VegetationAsset::from_fields(&name, fields)
}

pub(crate) fn build_ore_preset(project: &ModProject, kind: OrePresetKind) -> OreAsset {
    let default_block = project
        .blocks
        .first()
        .map(|block| block.name.as_str())
        .unwrap_or("stone");
    let (base, fields) = match kind {
        OrePresetKind::CommonVein => (
            "minerio_comum",
            serde_json::json!({
                "block": default_block,
                "host_blocks": ["#natural_stone"],
                "altitude": { "min": 8, "max": 112 },
                "distribution": { "kind": "triangular", "peak": 48 },
                "veins_per_chunk": 12.0,
                "chance": 1.0,
                "vein_size": { "min": 4, "max": 10 },
                "vein_shape": "cluster",
                "priority": 10
            }),
        ),
        OrePresetKind::DeepRare => (
            "minerio_raro",
            serde_json::json!({
                "block": default_block,
                "host_blocks": ["#natural_stone"],
                "altitude": { "min": 4, "max": 32 },
                "distribution": { "kind": "triangular", "peak": 12 },
                "veins_per_chunk": 4.0,
                "chance": 0.85,
                "vein_size": { "min": 2, "max": 6 },
                "vein_shape": "cluster",
                "air_exposure": "avoid",
                "avoid_blocks": [{ "block": "water", "radius": 3 }],
                "priority": 40
            }),
        ),
        OrePresetKind::BiomeSpecific => (
            "minerio_bioma",
            serde_json::json!({
                "block": default_block,
                "host_blocks": ["#natural_stone"],
                "altitude": { "min": 16, "max": 120 },
                "distribution": { "kind": "uniform" },
                "veins_per_chunk": 6.0,
                "chance": 0.9,
                "vein_size": { "min": 3, "max": 7 },
                "vein_shape": "scattered",
                "priority": 35
            }),
        ),
        OrePresetKind::CaveWall => (
            "minerio_parede",
            serde_json::json!({
                "block": default_block,
                "host_blocks": ["#natural_stone"],
                "altitude": { "min": 8, "max": 140 },
                "distribution": { "kind": "uniform" },
                "veins_per_chunk": 8.0,
                "chance": 1.0,
                "vein_size": { "min": 4, "max": 9 },
                "vein_shape": "ellipsoid",
                "air_exposure": "require",
                "priority": 30
            }),
        ),
        OrePresetKind::Blank => (
            "novo_minerio",
            serde_json::json!({
                "block": default_block,
                "veins_per_chunk": 8.0,
                "vein_size": { "min": 4, "max": 8 }
            }),
        ),
    };
    let name = next_unique_name(base, |candidate| {
        project.ores.iter().any(|ore| ore.name() == candidate)
    });
    OreAsset::from_fields(
        &name,
        fields.as_object().cloned().unwrap_or_default(),
    )
}

pub(crate) fn next_unique_name(prefix: &str, exists: impl Fn(&str) -> bool) -> String {
    let mut index = 1usize;
    loop {
        let candidate = format!("{prefix}_{index}");
        if !exists(&candidate) {
            return candidate;
        }
        index += 1;
    }
}

fn wfc_area_faces(openings: [bool; 4]) -> WfcFaces<String> {
    let side = |is_open: bool| {
        if is_open {
            WFC_AREA_PASSAGE.to_string()
        } else {
            WFC_AREA_WALL.to_string()
        }
    };
    WfcFaces {
        east: side(openings[0]),
        west: side(openings[1]),
        south: side(openings[2]),
        north: side(openings[3]),
        up: WFC_AREA_OPEN_SKY.to_string(),
        down: WFC_AREA_OPEN_SKY.to_string(),
    }
}

fn build_wfc_area_piece(name: String, piece: &WfcAreaPiece, block: &str) -> StaticStructureAsset {
    let mut structure = StaticStructureAsset::default_new(name, WFC_AREA_PIECE_SIZE);
    let [width, height, depth] = WFC_AREA_PIECE_SIZE.map(|extent| extent as i32);
    for z in 0..depth {
        for x in 0..width {
            structure.set(x, 0, z, Some(block.to_string()));
            let is_door_x = (width / 2 - 1..=width / 2).contains(&x);
            let is_door_z = (depth / 2 - 1..=depth / 2).contains(&z);
            let is_wall = (x == width - 1 && !(piece.openings[0] && is_door_z))
                || (x == 0 && !(piece.openings[1] && is_door_z))
                || (z == depth - 1 && !(piece.openings[2] && is_door_x))
                || (z == 0 && !(piece.openings[3] && is_door_x));
            if is_wall {
                for y in 1..height {
                    structure.set(x, y, z, Some(block.to_string()));
                }
            }
        }
    }
    structure
}

fn soil_condition() -> Value {
    json!({
        "block_at_offset": [0, -1, 0],
        "tag": "soil"
    })
}

fn soil_break_support_rule() -> Value {
    json!({
        "condition": soil_condition(),
        "on_lost": "break"
    })
}

fn pick_project_texture(project: &ModProject, keywords: &[&str]) -> String {
    for keyword in keywords {
        if let Some(found) = project
            .textures
            .keys()
            .find(|texture_name| texture_name.to_lowercase().contains(keyword))
        {
            return found.clone();
        }
    }
    project.textures.keys().next().cloned().unwrap_or_default()
}

fn pick_project_block_ref(project: &ModProject, keywords: &[&str], fallback: &str) -> String {
    find_block_name(project, keywords).map_or_else(
        || fallback.to_string(),
        |name| format!("{}:{name}", project.manifest.id),
    )
}

fn find_block_name(project: &ModProject, keywords: &[&str]) -> Option<String> {
    keywords.iter().find_map(|keyword| {
        project
            .blocks
            .iter()
            .find(|block| block.name.to_lowercase().contains(keyword))
            .map(|block| block.name.clone())
    })
}

fn tree_structure_name(project: &ModProject) -> String {
    let names: Vec<&String> = project
        .static_structures
        .iter()
        .map(|structure| &structure.name)
        .chain(project.procedural_structures.iter().map(|structure| &structure.name))
        .collect();
    ["arvore", "tree", "oak", "pine"]
        .iter()
        .find_map(|keyword| names.iter().find(|name| name.to_lowercase().contains(keyword)))
        .or(names.first())
        .map(|name| name.to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wfc_structure::{WfcPreviewSource, connection_warnings};
    use crate::model::{ValidationSeverity, validate_project};

    #[test]
    fn vegetation_presets_build_valid_species() {
        let mut project = ModProject::new_starter();
        for preset in VEGETATION_PRESETS {
            let species = build_vegetation_preset(&project, preset.kind, 0);
            project.vegetation.push(species);
        }
        assert_no_validation_errors(&project);
        let names: Vec<_> = project.vegetation.iter().map(|species| species.name()).collect();
        assert_eq!(names, ["flor_1", "arvore_1", "junco_1", "alga_1", "cogumelo_1", "especie_1"]);
    }

    fn assert_no_validation_errors(project: &ModProject) {
        let errors: Vec<_> = validate_project(project)
            .into_iter()
            .filter(|issue| issue.severity == ValidationSeverity::Error)
            .collect();
        assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    }

    #[test]
    fn wfc_area_preset_is_valid_and_generates_without_editing() {
        let mut project = ModProject::new_starter();
        let (area, structures) = build_wfc_area_preset(&project);
        project.static_structures.extend(structures);
        project.wfc_structures.push(area.clone());
        assert_no_validation_errors(&project);
        assert!(connection_warnings(&area.rules).is_empty());
        let source = WfcPreviewSource::collect(&project, &area).unwrap();
        assert!(source.generate(1).unwrap().placed_pieces >= 12);
        assert!(source.test_seeds(1, 50).unwrap().failures.is_empty());
        assert_ne!(build_wfc_area_preset(&project).0.name, area.name);
    }

    #[test]
    fn mob_presets_produce_valid_json_with_expected_components_and_unique_names() {
        let mut project = ModProject::new_starter();

        let (herb_first, herb_first_json) = build_mob_preset(&project, MobPresetKind::Herbivore);
        let herb_value: Value = serde_json::from_str(&herb_first_json).unwrap();
        let herb_components = herb_value["components"].as_object().unwrap();
        assert!(herb_components.contains_key("vox:mob_perception"));
        assert!(herb_components.contains_key("vox:mob_diet"));
        assert!(herb_components.contains_key("vox:mob_fear"));
        assert!(herb_components.contains_key("vox:mob_ground_locomotion"));
        assert!(herb_components.contains_key("vox:mob_movement_config"));
        assert_eq!(
            herb_value["components"]["vox:mob_diet"]["edible_block_tag_hashes"],
            json!("edible_grass")
        );
        assert_eq!(
            herb_value["components"]["vox:mob_fear"]["fear_mob_tag_hashes"],
            json!("predator")
        );
        assert_eq!(
            herb_value["components"]["vox:mob_fear"]["fear_flags"],
            json!(7)
        );
        project.mob_definitions.insert(herb_first.clone(), herb_first_json);

        let (herb_second, _) = build_mob_preset(&project, MobPresetKind::Herbivore);
        assert_ne!(herb_first, herb_second);

        let (ground_name, ground_json) = build_mob_preset(&project, MobPresetKind::Ground);
        let ground_value: Value = serde_json::from_str(&ground_json).unwrap();
        let ground_components = ground_value["components"].as_object().unwrap();
        assert!(ground_components.contains_key("vox:mob_perception"));
        assert!(ground_components.contains_key("vox:mob_ground_locomotion"));
        assert!(ground_components.contains_key("vox:mob_movement_config"));
        assert!(ground_name.starts_with("mob_terrestre_"));

        let (aerial_name, aerial_json) = build_mob_preset(&project, MobPresetKind::Aerial);
        let aerial_value: Value = serde_json::from_str(&aerial_json).unwrap();
        let aerial_components = aerial_value["components"].as_object().unwrap();
        assert!(aerial_components.contains_key("vox:mob_perception"));
        assert!(aerial_components.contains_key("vox:mob_fear"));
        assert!(aerial_components.contains_key("vox:mob_aerial_locomotion"));
        assert!(aerial_components.contains_key("vox:mob_movement_config"));
        assert!(aerial_name.starts_with("mob_voador_"));

        let (blank_name, blank_json) = build_mob_preset(&project, MobPresetKind::Blank);
        let blank_value: Value = serde_json::from_str(&blank_json).unwrap();
        let blank_components = blank_value["components"].as_object().unwrap();
        assert_eq!(blank_components.len(), 1);
        assert!(blank_components.contains_key("vox:mob_movement_config"));
        assert!(blank_name.starts_with("mob_"));
    }

    #[test]
    fn block_presets_pass_validation_and_round_trip_json() {
        let mut project = ModProject::new_starter();
        let kinds = [
            BlockPresetKind::Plant,
            BlockPresetKind::ColumnPlant,
            BlockPresetKind::TreeSapling,
            BlockPresetKind::AgingBlock,
            BlockPresetKind::Explosive,
            BlockPresetKind::FuelLight,
            BlockPresetKind::Blank,
        ];

        for kind in kinds {
            let block = build_block_preset(&project, kind, None);
            let encoded = block.to_json_value();
            let decoded = BlockAsset::from_json_value(&encoded).unwrap();
            assert_eq!(decoded.name, block.name);
            assert_eq!(decoded.mesh, block.mesh);
            assert_eq!(decoded.random_tickers.len(), block.random_tickers.len());
            assert_eq!(decoded.explosive, block.explosive);
            assert_eq!(decoded.light.is_some(), block.light.is_some());
            project.blocks.push(block);
        }

        assert_no_validation_errors(&project);
    }

    #[test]
    fn tree_presets_pass_validation_and_populate_expected_data() {
        let mut project = ModProject::new_starter();

        let static_tree_first = build_static_tree_preset(&project);
        assert_eq!(static_tree_first.size, [5, 7, 5]);
        assert_eq!(static_tree_first.anchor_offset, [-2, 0, -2]);
        assert!(static_tree_first.random_yaw);
        assert!(
            static_tree_first
                .voxels
                .iter()
                .filter(|cell| cell.is_some())
                .count()
                > 30
        );
        let first_name = static_tree_first.name.clone();
        project.static_structures.push(static_tree_first);

        let static_tree_second = build_static_tree_preset(&project);
        assert_ne!(first_name, static_tree_second.name);
        project.static_structures.push(static_tree_second);

        let procedural_tree = build_procedural_tree_preset(&project);
        assert_eq!(procedural_tree.handler, "procedural_tree");
        assert!(procedural_tree.palette.contains_key("log"));
        assert!(procedural_tree.palette.contains_key("leaves"));
        assert!(procedural_tree.params.contains_key("min_height"));
        assert!(procedural_tree.params.contains_key("max_height"));
        project.procedural_structures.push(procedural_tree);

        assert_no_validation_errors(&project);
    }

    #[test]
    fn tree_with_sapling_kit_links_sapling_to_created_tree() {
        let mut project = ModProject::new_starter();
        let tree = build_static_tree_preset(&project);
        let qualified = format!("{}:{}", project.manifest.id, tree.name);
        project.static_structures.push(tree);

        let sapling = build_block_preset(&project, BlockPresetKind::TreeSapling, Some(&qualified));
        assert_eq!(sapling.random_tickers.len(), 1);
        assert_eq!(sapling.random_tickers[0].ticker, "vox:sapling_growth");
        assert_eq!(
            sapling.random_tickers[0].extra.get("structure"),
            Some(&json!(qualified))
        );
        project.blocks.push(sapling);

        assert_no_validation_errors(&project);
    }

    #[test]
    fn block_presets_work_with_empty_project() {
        let project = ModProject {
            blocks: Vec::new(),
            textures: BTreeMap::new(),
            static_structures: Vec::new(),
            procedural_structures: Vec::new(),
            wfc_structures: Vec::new(),
            ..ModProject::new_starter()
        };
        let block = build_block_preset(&project, BlockPresetKind::Plant, None);
        assert!(block.texture.primary_name().is_empty());
        assert_eq!(block.mesh, BlockMeshSpec::BuiltinCross);
    }
}
