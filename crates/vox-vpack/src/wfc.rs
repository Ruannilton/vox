use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::worldgen::structure_rotate_local_coordinate;

pub const WFC_FACE_COUNT: usize = 6;
pub const WFC_FACE_NAMES: [&str; WFC_FACE_COUNT] = ["east", "west", "up", "down", "south", "north"];
pub const MAX_WFC_CELLS: usize = 4096;
pub const MAX_WFC_VARIANTS: usize = 256;
pub const MAX_WFC_PIECE_WEIGHT: u32 = 10_000;
pub const MAX_WFC_ATTEMPTS: u32 = 64;
pub const DEFAULT_WFC_ATTEMPTS: u32 = 16;

const FACE_EAST: usize = 0;
const FACE_WEST: usize = 1;
const FACE_UP: usize = 2;
const FACE_DOWN: usize = 3;
const FACE_SOUTH: usize = 4;
const FACE_NORTH: usize = 5;
const FACE_OFFSETS: [[i32; 3]; WFC_FACE_COUNT] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];
const ROTATION_COUNT: u32 = 4;
const DOMAIN_WORDS: usize = MAX_WFC_VARIANTS / 64;
const FIRST_ATTEMPT_BACKTRACKS: usize = 32;
const BACKTRACKS_BEFORE_JUMP: usize = 8;
const MAXIMUM_JUMP_SHIFT: usize = 6;
const REQUIRED_PIECE_ODDS: u64 = 3;
const LAST_ATTEMPT_BACKTRACKS: usize = 256;
const BURIED_PIECE_COVER: i32 = 1;
const SURFACE_PIECE_SLACK: i32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WfcFaces<Label: Default> {
    pub east: Label,
    pub west: Label,
    pub up: Label,
    pub down: Label,
    pub south: Label,
    pub north: Label,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WfcTerrain {
    #[default]
    Free,
    Buried,
    Surface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WfcGroundCell {
    pub lowest: i32,
    pub highest: i32,
    pub is_flooded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WfcPiece {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure: Option<String>,
    #[serde(default = "default_weight")]
    pub weight: u32,
    #[serde(default)]
    pub allow_rotation: bool,
    #[serde(default)]
    pub min_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layers: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "WfcTerrain::is_free")]
    pub terrain: WfcTerrain,
    pub faces: WfcFaces<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WfcRules {
    pub piece_size: [u32; 3],
    pub grid: [u32; 3],
    pub pieces: Vec<WfcPiece>,
    #[serde(default)]
    pub border: WfcFaces<Vec<String>>,
    #[serde(default)]
    pub oriented: Vec<String>,
    #[serde(default)]
    pub passages: Vec<String>,
    #[serde(default)]
    pub carve_air: bool,
    #[serde(default = "default_attempts")]
    pub max_attempts: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WfcPlacement {
    pub piece_index: usize,
    pub rotation_steps: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WfcSolution {
    pub grid: [u32; 3],
    pub cells: Vec<Option<WfcPlacement>>,
    pub attempts: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WfcUnmatchedFace {
    pub piece_index: usize,
    pub face_name: &'static str,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum WfcRulesError {
    #[error("adicione ao menos uma peça ao conjunto")]
    NoPieces,
    #[error("o tamanho da peça e a grade devem ser maiores que zero em todos os eixos")]
    EmptyDimensions,
    #[error("a grade tem {cells} posições; o máximo é {MAX_WFC_CELLS}")]
    TooManyCells { cells: u64 },
    #[error("as peças e suas rotações somam {variants} opções; o máximo é {MAX_WFC_VARIANTS}")]
    TooManyVariants { variants: usize },
    #[error("a peça '{structure}' deve ter peso entre 1 e {MAX_WFC_PIECE_WEIGHT}")]
    InvalidWeight { structure: String },
    #[error("a peça '{structure}' pede mínimo maior que o máximo")]
    MinimumAboveMaximum { structure: String },
    #[error("os mínimos das peças somam {minimum}; a grade tem {cells} posições")]
    MinimumAboveGrid { minimum: u64, cells: usize },
    #[error("a peça '{structure}' usa andares fora da grade")]
    InvalidLayers { structure: String },
    #[error("a peça '{structure}' tem um lado sem rótulo")]
    MissingFaceLabel { structure: String },
    #[error("a peça '{structure}' só pode girar com largura e profundidade iguais")]
    RotationNeedsSquarePiece { structure: String },
    #[error("o número de tentativas deve ficar entre 1 e {MAX_WFC_ATTEMPTS}")]
    InvalidAttempts,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum WfcSolveError {
    #[error("nenhuma peça cabe na posição {cell:?}: reveja a borda e os encaixes")]
    Impossible { cell: [u32; 3] },
    #[error("sem solução após {attempts} tentativas; o último impasse foi na posição {cell:?}")]
    AttemptsExhausted { attempts: u32, cell: [u32; 3] },
    #[error("as quantidades mínimas não couberam em uma área conectada após {attempts} tentativas")]
    MinimumNotConnected { attempts: u32 },
    #[error("não há espaço para as quantidades mínimas: reveja os mínimos, os andares e o terreno")]
    MinimumDoesNotFit,
}

#[derive(Clone, Debug)]
pub struct WfcSolver {
    grid: [u32; 3],
    variants: Vec<Variant>,
    piece_variants: Vec<Domain>,
    minimum_counts: Vec<u32>,
    maximum_counts: Vec<u32>,
    face_label_variants: Vec<[Domain; WFC_FACE_COUNT]>,
    border: [Option<Domain>; WFC_FACE_COUNT],
    passage_labels: Vec<bool>,
    passage_variants: Domain,
    piece_has_passage: Vec<bool>,
    piece_layers: Vec<Option<[u32; 2]>>,
    piece_terrains: Vec<WfcTerrain>,
    layer_height: i32,
    surface_slack_below: i32,
    surface_slack_above: i32,
    max_attempts: u32,
}

#[derive(Clone, Copy, Debug)]
struct Variant {
    placement: WfcPlacement,
    faces: [usize; WFC_FACE_COUNT],
    weight: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Domain([u64; DOMAIN_WORDS]);

struct Contradiction {
    cell: Option<usize>,
}

struct Decision {
    trail_length: usize,
    cell: usize,
    variant: usize,
}

struct SolveState<'a> {
    solver: &'a WfcSolver,
    domains: Vec<Domain>,
    tie_breakers: Vec<u32>,
    open_cells: BTreeSet<(u32, u32, usize)>,
    placed_counts: Vec<u32>,
    frontier: Frontier,
    trail: Vec<(usize, Domain)>,
    pending: Vec<usize>,
    is_pending: Vec<bool>,
}

struct Frontier {
    openings: Vec<(usize, usize)>,
    positions: Vec<usize>,
    settled_passages: usize,
}

struct SeededRandom(u64);

impl<Label: Default> WfcFaces<Label> {
    pub fn as_array(&self) -> [&Label; WFC_FACE_COUNT] {
        [
            &self.east,
            &self.west,
            &self.up,
            &self.down,
            &self.south,
            &self.north,
        ]
    }

    pub fn as_array_mut(&mut self) -> [&mut Label; WFC_FACE_COUNT] {
        [
            &mut self.east,
            &mut self.west,
            &mut self.up,
            &mut self.down,
            &mut self.south,
            &mut self.north,
        ]
    }
}

impl WfcTerrain {
    pub fn is_free(&self) -> bool {
        *self == Self::Free
    }

    fn accepts(
        self,
        ground: WfcGroundCell,
        floor: i32,
        layer_height: i32,
        slack_below: i32,
        slack_above: i32,
    ) -> bool {
        match self {
            Self::Free => true,
            Self::Buried => floor + layer_height - 1 + BURIED_PIECE_COVER <= ground.lowest,
            Self::Surface => {
                !ground.is_flooded
                    && ground.lowest >= floor - slack_below
                    && ground.highest <= floor + slack_above
            }
        }
    }
}

impl WfcPiece {
    pub fn display_name(&self) -> &str {
        self.structure.as_deref().unwrap_or("espaço livre")
    }
}

impl WfcRules {
    pub fn extents(&self) -> [u32; 3] {
        std::array::from_fn(|axis| self.piece_size[axis].saturating_mul(self.grid[axis]))
    }

    pub fn unmatched_faces(&self) -> Vec<WfcUnmatchedFace> {
        let mut unmatched = Vec::new();
        for (piece_index, piece) in self.pieces.iter().enumerate() {
            for (face, label) in piece.faces.as_array().into_iter().enumerate() {
                let has_match = self
                    .pieces
                    .iter()
                    .any(|other| piece_offers_label(other, opposite_face(face), label));
                let is_border = self.border.as_array().into_iter().enumerate().any(
                    |(border_face, border_label)| {
                        border_label.contains(label)
                            && (border_face == face
                                || (piece.allow_rotation
                                    && is_horizontal(face)
                                    && is_horizontal(border_face)))
                    },
                );
                if !has_match && !is_border {
                    unmatched.push(WfcUnmatchedFace {
                        piece_index,
                        face_name: WFC_FACE_NAMES[face],
                        label: label.clone(),
                    });
                }
            }
        }
        unmatched
    }

    pub fn validate(&self) -> Result<usize, WfcRulesError> {
        if self.pieces.is_empty() {
            return Err(WfcRulesError::NoPieces);
        }
        if self.piece_size.contains(&0) || self.grid.contains(&0) {
            return Err(WfcRulesError::EmptyDimensions);
        }
        let cells = self
            .grid
            .iter()
            .fold(1u64, |total, &side| total.saturating_mul(u64::from(side)));
        if cells > MAX_WFC_CELLS as u64 {
            return Err(WfcRulesError::TooManyCells { cells });
        }
        if self.max_attempts == 0 || self.max_attempts > MAX_WFC_ATTEMPTS {
            return Err(WfcRulesError::InvalidAttempts);
        }
        let cells = cells as usize;
        let mut variants = 0usize;
        let mut minimum = 0u64;
        for piece in &self.pieces {
            let structure = piece.display_name().to_owned();
            if piece.weight == 0 || piece.weight > MAX_WFC_PIECE_WEIGHT {
                return Err(WfcRulesError::InvalidWeight { structure });
            }
            if piece
                .max_count
                .is_some_and(|maximum| maximum < piece.min_count)
            {
                return Err(WfcRulesError::MinimumAboveMaximum { structure });
            }
            if piece
                .layers
                .is_some_and(|[first, last]| first > last || last >= self.grid[1])
            {
                return Err(WfcRulesError::InvalidLayers { structure });
            }
            if piece.faces.as_array().contains(&&String::new()) {
                return Err(WfcRulesError::MissingFaceLabel { structure });
            }
            if piece.allow_rotation && self.piece_size[0] != self.piece_size[2] {
                return Err(WfcRulesError::RotationNeedsSquarePiece { structure });
            }
            minimum += u64::from(piece.min_count);
            variants += rotation_count(piece) as usize;
        }
        if variants > MAX_WFC_VARIANTS {
            return Err(WfcRulesError::TooManyVariants { variants });
        }
        if minimum > cells as u64 {
            return Err(WfcRulesError::MinimumAboveGrid { minimum, cells });
        }
        Ok(cells)
    }
}

impl WfcSolution {
    pub fn placement(&self, cell: [u32; 3]) -> Option<WfcPlacement> {
        if (0..3).any(|axis| cell[axis] >= self.grid[axis]) {
            return None;
        }
        self.cells[cell_index(self.grid, cell)]
    }
}

impl WfcSolver {
    pub fn new(rules: &WfcRules) -> Result<Self, WfcRulesError> {
        rules.validate()?;
        let mut label_ids: BTreeMap<(&str, u32), usize> = BTreeMap::new();
        let mut variants = Vec::new();
        let mut piece_variants = Vec::with_capacity(rules.pieces.len());
        for (piece_index, piece) in rules.pieces.iter().enumerate() {
            let rotations = rotation_count(piece);
            let labels = piece.faces.as_array();
            let mut domain = Domain::default();
            for rotation_steps in 0..rotations {
                let mut faces = rotate_faces([0, 1, 2, 3, 4, 5], rotation_steps);
                for (face, label_id) in faces.iter_mut().enumerate() {
                    let label = labels[*label_id];
                    let orientation = if is_horizontal(face) || !rules.oriented.contains(label) {
                        0
                    } else {
                        rotation_steps
                    };
                    let next_id = label_ids.len();
                    *label_id = *label_ids
                        .entry((label.as_str(), orientation))
                        .or_insert(next_id);
                }
                domain.insert(variants.len());
                variants.push(Variant {
                    placement: WfcPlacement {
                        piece_index,
                        rotation_steps,
                    },
                    faces,
                    weight: u64::from(piece.weight) * u64::from(ROTATION_COUNT / rotations),
                });
            }
            piece_variants.push(domain);
        }

        let mut face_label_variants = vec![[Domain::default(); WFC_FACE_COUNT]; label_ids.len()];
        for (variant_index, variant) in variants.iter().enumerate() {
            for (face, &label) in variant.faces.iter().enumerate() {
                face_label_variants[label][face].insert(variant_index);
            }
        }

        let border_labels = rules.border.as_array();
        let border = std::array::from_fn(|face| {
            (!border_labels[face].is_empty()).then(|| {
                label_ids
                    .iter()
                    .filter(|((label, _), _)| border_labels[face].iter().any(|name| name == label))
                    .fold(Domain::default(), |allowed, (_, &label_id)| {
                        allowed.union(face_label_variants[label_id][face])
                    })
            })
        });
        let mut passage_labels = vec![false; label_ids.len()];
        for ((label, _), &label_id) in &label_ids {
            passage_labels[label_id] = rules.passages.iter().any(|name| name == label);
        }
        let mut passage_variants = Domain::default();
        for (variant_index, variant) in variants.iter().enumerate() {
            if variant.faces.iter().any(|&label| passage_labels[label]) {
                passage_variants.insert(variant_index);
            }
        }
        let piece_has_passage = rules
            .pieces
            .iter()
            .map(|piece| {
                piece
                    .faces
                    .as_array()
                    .into_iter()
                    .any(|label| rules.passages.contains(label))
            })
            .collect();

        Ok(Self {
            grid: rules.grid,
            piece_has_passage,
            piece_layers: rules.pieces.iter().map(|piece| piece.layers).collect(),
            piece_terrains: rules.pieces.iter().map(|piece| piece.terrain).collect(),
            layer_height: rules.piece_size[1] as i32,
            variants,
            piece_variants,
            minimum_counts: rules.pieces.iter().map(|piece| piece.min_count).collect(),
            maximum_counts: rules
                .pieces
                .iter()
                .map(|piece| piece.max_count.unwrap_or(u32::MAX))
                .collect(),
            face_label_variants,
            border,
            passage_labels,
            passage_variants,
            max_attempts: rules.max_attempts,
            surface_slack_below: SURFACE_PIECE_SLACK,
            surface_slack_above: SURFACE_PIECE_SLACK,
        })
    }

    pub fn with_surface_slack(mut self, below: i32, above: i32) -> Self {
        self.surface_slack_below = below.max(0);
        self.surface_slack_above = above.max(0);
        self
    }

    pub fn follows_terrain(&self) -> bool {
        self.piece_terrains.iter().any(|terrain| !terrain.is_free())
    }

    pub fn solve_on_flat_ground(
        &self,
        seed: u32,
        ground_level: i32,
    ) -> Result<WfcSolution, WfcSolveError> {
        let cell = WfcGroundCell {
            lowest: ground_level,
            highest: ground_level,
            is_flooded: false,
        };
        self.solve(seed, |_| cell)
    }

    pub fn solve(
        &self,
        seed: u32,
        ground: impl Fn([u32; 2]) -> WfcGroundCell,
    ) -> Result<WfcSolution, WfcSolveError> {
        let mut initial = SolveState::new(self);
        if let Err(contradiction) = initial.apply_initial_restrictions(&ground) {
            return Err(WfcSolveError::Impossible {
                cell: cell_coordinate(self.grid, contradiction.cell.unwrap_or(0)),
            });
        }
        if !initial.keep_viable_passages() {
            return Err(WfcSolveError::MinimumDoesNotFit);
        }
        let initial_domains = initial.domains;

        let mut last_contradiction = None;
        for attempt in 0..self.max_attempts {
            let mut random = SeededRandom::new(seed, attempt);
            let mut state = SolveState::with_domains(self, &initial_domains, &mut random);
            match state.run(&mut random, self.backtrack_budget(attempt)) {
                Ok(()) => {
                    if let Some(cells) = self.keep_connected_cells(&state.domains) {
                        return Ok(WfcSolution {
                            grid: self.grid,
                            cells,
                            attempts: attempt + 1,
                        });
                    }
                }
                Err(contradiction) => {
                    last_contradiction = contradiction.cell.or(last_contradiction)
                }
            }
        }
        Err(match last_contradiction {
            Some(cell) => WfcSolveError::AttemptsExhausted {
                attempts: self.max_attempts,
                cell: cell_coordinate(self.grid, cell),
            },
            None => WfcSolveError::MinimumNotConnected {
                attempts: self.max_attempts,
            },
        })
    }

    fn backtrack_budget(&self, attempt: u32) -> usize {
        let cell_count = self.grid.iter().product::<u32>() as usize;
        FIRST_ATTEMPT_BACKTRACKS
            .saturating_mul(attempt as usize + 1)
            .min(cell_count.max(LAST_ATTEMPT_BACKTRACKS))
    }

    fn keep_connected_cells(&self, domains: &[Domain]) -> Option<Vec<Option<WfcPlacement>>> {
        let chosen: Vec<&Variant> = domains
            .iter()
            .map(|domain| &self.variants[domain.first()])
            .collect();
        if !self.passage_labels.contains(&true) {
            return Some(
                chosen
                    .iter()
                    .map(|variant| Some(variant.placement))
                    .collect(),
            );
        }

        let mut component_of_cell = vec![None; chosen.len()];
        let mut components: Vec<Vec<usize>> = Vec::new();
        let mut walled_cells = Vec::new();
        for start in 0..chosen.len() {
            if component_of_cell[start].is_some() {
                continue;
            }
            if !chosen[start]
                .faces
                .iter()
                .any(|&label| self.passage_labels[label])
            {
                walled_cells.push(start);
                continue;
            }
            let component_index = components.len();
            component_of_cell[start] = Some(component_index);
            let mut members = vec![start];
            let mut cursor = 0;
            while cursor < members.len() {
                let cell = members[cursor];
                cursor += 1;
                for face in 0..WFC_FACE_COUNT {
                    if !self.passage_labels[chosen[cell].faces[face]] {
                        continue;
                    }
                    if let Some(neighbor) = neighbor_cell(self.grid, cell, face)
                        && component_of_cell[neighbor].is_none()
                    {
                        component_of_cell[neighbor] = Some(component_index);
                        members.push(neighbor);
                    }
                }
            }
            components.push(members);
        }

        let mut walled_counts = vec![0u32; self.minimum_counts.len()];
        for &cell in &walled_cells {
            walled_counts[chosen[cell].placement.piece_index] += 1;
        }
        let mut best_component: Option<&Vec<usize>> = None;
        for members in &components {
            let mut counts = walled_counts.clone();
            for &cell in members {
                counts[chosen[cell].placement.piece_index] += 1;
            }
            let meets_minimum = counts
                .iter()
                .zip(&self.minimum_counts)
                .all(|(count, minimum)| count >= minimum);
            if meets_minimum && best_component.is_none_or(|best| members.len() > best.len()) {
                best_component = Some(members);
            }
        }
        if best_component.is_none() && !components.is_empty() {
            return None;
        }

        let mut kept = vec![None; chosen.len()];
        for &cell in walled_cells
            .iter()
            .chain(best_component.into_iter().flatten())
        {
            kept[cell] = Some(chosen[cell].placement);
        }
        Some(kept)
    }
}

impl Domain {
    fn full(variant_count: usize) -> Self {
        let mut domain = Self::default();
        for variant in 0..variant_count {
            domain.insert(variant);
        }
        domain
    }

    fn single(variant: usize) -> Self {
        let mut domain = Self::default();
        domain.insert(variant);
        domain
    }

    fn insert(&mut self, variant: usize) {
        self.0[variant / 64] |= 1u64 << (variant % 64);
    }

    fn contains(self, variant: usize) -> bool {
        self.0[variant / 64] & (1u64 << (variant % 64)) != 0
    }

    fn intersection(self, other: Self) -> Self {
        Self(std::array::from_fn(|word| self.0[word] & other.0[word]))
    }

    fn union(self, other: Self) -> Self {
        Self(std::array::from_fn(|word| self.0[word] | other.0[word]))
    }

    fn without(self, other: Self) -> Self {
        Self(std::array::from_fn(|word| self.0[word] & !other.0[word]))
    }

    fn is_empty(self) -> bool {
        self.0 == [0; DOMAIN_WORDS]
    }

    fn count(self) -> u32 {
        self.0.iter().map(|word| word.count_ones()).sum()
    }

    fn first(self) -> usize {
        self.iter().next().unwrap_or(0)
    }

    fn iter(self) -> impl Iterator<Item = usize> {
        self.0.into_iter().enumerate().flat_map(|(word, bits)| {
            std::iter::successors((bits != 0).then_some(bits), |&remaining| {
                let next = remaining & (remaining - 1);
                (next != 0).then_some(next)
            })
            .map(move |remaining| word * 64 + remaining.trailing_zeros() as usize)
        })
    }
}

impl Frontier {
    const ABSENT: usize = usize::MAX;

    fn new(cell_count: usize) -> Self {
        Self {
            openings: Vec::new(),
            positions: vec![Self::ABSENT; cell_count * WFC_FACE_COUNT],
            settled_passages: 0,
        }
    }

    fn insert(&mut self, cell: usize, face: usize, neighbor: usize) {
        let key = cell * WFC_FACE_COUNT + face;
        if self.positions[key] == Self::ABSENT {
            self.positions[key] = self.openings.len();
            self.openings.push((key, neighbor));
        }
    }

    fn remove(&mut self, cell: usize, face: usize) {
        let key = cell * WFC_FACE_COUNT + face;
        let position = std::mem::replace(&mut self.positions[key], Self::ABSENT);
        if position == Self::ABSENT {
            return;
        }
        self.openings.swap_remove(position);
        if let Some(&(moved_key, _)) = self.openings.get(position) {
            self.positions[moved_key] = position;
        }
    }
}

impl SeededRandom {
    fn new(seed: u32, attempt: u32) -> Self {
        Self((u64::from(seed) << 32) | u64::from(attempt))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }
}

impl<'a> SolveState<'a> {
    fn new(solver: &'a WfcSolver) -> Self {
        let cell_count = solver.grid.iter().product::<u32>() as usize;
        let domains = vec![Domain::full(solver.variants.len()); cell_count];
        Self::from_parts(solver, &domains, vec![0; cell_count])
    }

    fn with_domains(solver: &'a WfcSolver, domains: &[Domain], random: &mut SeededRandom) -> Self {
        let tie_breakers = domains.iter().map(|_| random.next() as u32).collect();
        Self::from_parts(solver, domains, tie_breakers)
    }

    fn from_parts(solver: &'a WfcSolver, domains: &[Domain], tie_breakers: Vec<u32>) -> Self {
        let mut open_cells = BTreeSet::new();
        let mut placed_counts = vec![0; solver.piece_variants.len()];
        for (cell, domain) in domains.iter().enumerate() {
            let options = domain.count();
            if options == 1 {
                placed_counts[solver.variants[domain.first()].placement.piece_index] += 1;
            } else {
                open_cells.insert((options, tie_breakers[cell], cell));
            }
        }
        let mut state = Self {
            solver,
            domains: domains.to_vec(),
            tie_breakers,
            open_cells,
            placed_counts,
            frontier: Frontier::new(domains.len()),
            trail: Vec::new(),
            pending: Vec::new(),
            is_pending: vec![false; domains.len()],
        };
        for cell in 0..state.domains.len() {
            if state.is_settled_passage(cell) {
                state.open_frontier_from(cell);
            }
        }
        state
    }

    fn apply_initial_restrictions(
        &mut self,
        ground: &impl Fn([u32; 2]) -> WfcGroundCell,
    ) -> Result<(), Contradiction> {
        if self.solver.follows_terrain() {
            self.restrict_to_terrain(ground)?;
        }
        for cell in 0..self.domains.len() {
            for face in 0..WFC_FACE_COUNT {
                if let Some(allowed) = self.solver.border[face]
                    && neighbor_cell(self.solver.grid, cell, face).is_none()
                {
                    self.restrict(cell, allowed)?;
                }
            }
        }
        for piece_index in 0..self.solver.piece_variants.len() {
            if let Some([first_layer, last_layer]) = self.solver.piece_layers[piece_index] {
                let piece_domain = self.solver.piece_variants[piece_index];
                for cell in 0..self.domains.len() {
                    let layer = cell_coordinate(self.solver.grid, cell)[1];
                    if layer < first_layer || layer > last_layer {
                        let remaining = self.domains[cell].without(piece_domain);
                        self.restrict(cell, remaining)?;
                    }
                }
            }
            if self.solver.maximum_counts[piece_index] == 0 {
                self.forbid_piece_elsewhere(piece_index)?;
            }
        }
        for cell in 0..self.domains.len() {
            self.enqueue(cell);
        }
        self.propagate()
    }

    fn keep_viable_passages(&mut self) -> bool {
        loop {
            let components = self.possible_passage_components();
            let mut member_of_component = vec![false; self.domains.len()];
            for &cell in components.iter().flatten() {
                member_of_component[cell] = true;
            }
            let walled_cells: Vec<usize> = (0..self.domains.len())
                .filter(|&cell| !member_of_component[cell])
                .collect();
            let all_cells: Vec<usize> = (0..self.domains.len()).collect();
            if components.is_empty() {
                return self.can_hold_minimum(&all_cells, &[]);
            }
            let (viable, blocked): (Vec<_>, Vec<_>) = components
                .into_iter()
                .partition(|members| self.can_hold_minimum(members, &walled_cells));
            if viable.is_empty() {
                return false;
            }
            if blocked.is_empty() {
                return true;
            }
            for cell in blocked.into_iter().flatten() {
                let remaining = self.domains[cell].without(self.solver.passage_variants);
                if self.restrict(cell, remaining).is_err() {
                    return false;
                }
            }
            if self.propagate().is_err() {
                return false;
            }
        }
    }

    fn can_hold_minimum(&self, members: &[usize], walled_cells: &[usize]) -> bool {
        self.solver
            .minimum_counts
            .iter()
            .enumerate()
            .filter(|(_, minimum)| **minimum > 0)
            .all(|(piece_index, &minimum)| {
                let piece_domain = self.solver.piece_variants[piece_index];
                let available = members
                    .iter()
                    .chain(walled_cells)
                    .filter(|&&cell| !self.domains[cell].intersection(piece_domain).is_empty())
                    .count();
                available >= minimum as usize
            })
    }

    fn possible_passage_components(&self) -> Vec<Vec<usize>> {
        let open_faces: Vec<[bool; WFC_FACE_COUNT]> = self
            .domains
            .iter()
            .map(|domain| {
                let mut open = [false; WFC_FACE_COUNT];
                for variant in domain.intersection(self.solver.passage_variants).iter() {
                    for (face, &label) in self.solver.variants[variant].faces.iter().enumerate() {
                        open[face] |= self.solver.passage_labels[label];
                    }
                }
                open
            })
            .collect();
        let mut is_visited = vec![false; self.domains.len()];
        let mut components = Vec::new();
        for start in 0..self.domains.len() {
            if is_visited[start] || !open_faces[start].contains(&true) {
                continue;
            }
            is_visited[start] = true;
            let mut members = vec![start];
            let mut cursor = 0;
            while cursor < members.len() {
                let cell = members[cursor];
                cursor += 1;
                for face in 0..WFC_FACE_COUNT {
                    if !open_faces[cell][face] {
                        continue;
                    }
                    if let Some(neighbor) = neighbor_cell(self.solver.grid, cell, face)
                        && open_faces[neighbor][opposite_face(face)]
                        && !is_visited[neighbor]
                    {
                        is_visited[neighbor] = true;
                        members.push(neighbor);
                    }
                }
            }
            components.push(members);
        }
        components
    }

    fn restrict_to_terrain(
        &mut self,
        ground: &impl Fn([u32; 2]) -> WfcGroundCell,
    ) -> Result<(), Contradiction> {
        let [width, _, depth] = self.solver.grid;
        let ground_cells: Vec<WfcGroundCell> = (0..depth)
            .flat_map(|z| (0..width).map(move |x| [x, z]))
            .map(ground)
            .collect();
        for cell in 0..self.domains.len() {
            let [x, layer, z] = cell_coordinate(self.solver.grid, cell);
            let ground_cell = ground_cells[(z * width + x) as usize];
            let floor = layer as i32 * self.solver.layer_height;
            let forbidden = self
                .solver
                .piece_terrains
                .iter()
                .zip(&self.solver.piece_variants)
                .filter(|(terrain, _)| {
                    !terrain.accepts(
                        ground_cell,
                        floor,
                        self.solver.layer_height,
                        self.solver.surface_slack_below,
                        self.solver.surface_slack_above,
                    )
                })
                .fold(Domain::default(), |domain, (_, &variants)| {
                    domain.union(variants)
                });
            let remaining = self.domains[cell].without(forbidden);
            self.restrict(cell, remaining)?;
        }
        Ok(())
    }

    fn run(
        &mut self,
        random: &mut SeededRandom,
        mut remaining_backtracks: usize,
    ) -> Result<(), Contradiction> {
        let mut decisions: Vec<Decision> = Vec::new();
        let mut deepest_trail = 0;
        let mut backtracks_without_progress = 0usize;
        loop {
            let mut outcome = match self.choose(random) {
                Ok(None) => return Ok(()),
                Ok(Some((cell, variant))) => {
                    decisions.push(Decision {
                        trail_length: self.trail.len(),
                        cell,
                        variant,
                    });
                    self.restrict(cell, Domain::single(variant))
                        .and_then(|()| self.propagate())
                }
                Err(contradiction) => Err(contradiction),
            };
            while let Err(contradiction) = outcome {
                let Some(decision) = decisions.pop() else {
                    return Err(contradiction);
                };
                if remaining_backtracks == 0 {
                    return Err(contradiction);
                }
                remaining_backtracks -= 1;
                backtracks_without_progress += 1;
                if backtracks_without_progress.is_multiple_of(BACKTRACKS_BEFORE_JUMP) {
                    let jump = 1usize
                        << (backtracks_without_progress / BACKTRACKS_BEFORE_JUMP)
                            .min(MAXIMUM_JUMP_SHIFT);
                    decisions.truncate(decisions.len().saturating_sub(jump));
                    self.undo_to(decisions.last().map_or(0, |kept| kept.trail_length));
                    decisions.pop();
                    outcome = Ok(());
                    continue;
                }
                self.undo_to(decision.trail_length);
                let remaining =
                    self.domains[decision.cell].without(Domain::single(decision.variant));
                outcome = self
                    .restrict(decision.cell, remaining)
                    .and_then(|()| self.propagate());
            }
            if self.trail.len() > deepest_trail {
                deepest_trail = self.trail.len();
                backtracks_without_progress = 0;
            }
        }
    }

    fn choose(&self, random: &mut SeededRandom) -> Result<Option<(usize, usize)>, Contradiction> {
        let missing_pieces: Vec<usize> = (0..self.solver.minimum_counts.len())
            .filter(|&piece| self.placed_counts[piece] < self.solver.minimum_counts[piece])
            .collect();
        if let Some(&piece_index) = missing_pieces.first() {
            let missing_passage: Vec<usize> = missing_pieces
                .iter()
                .copied()
                .filter(|&piece| self.solver.piece_has_passage[piece])
                .collect();
            if !missing_passage.is_empty() && self.frontier.settled_passages > 0 {
                return self
                    .choose_from_frontier(&missing_passage, random)
                    .map(Some);
            }
            let piece_index = missing_passage.first().copied().unwrap_or(piece_index);
            return self.choose_required_piece(piece_index, random).map(Some);
        }
        Ok(self
            .open_cells
            .first()
            .map(|&(_, _, cell)| (cell, self.pick_variant(self.domains[cell], random))))
    }

    fn choose_required_piece(
        &self,
        piece_index: usize,
        random: &mut SeededRandom,
    ) -> Result<(usize, usize), Contradiction> {
        let piece_domain = self.solver.piece_variants[piece_index];
        let candidates: Vec<usize> = self
            .open_cells
            .iter()
            .map(|&(_, _, cell)| cell)
            .filter(|&cell| !self.domains[cell].intersection(piece_domain).is_empty())
            .collect();
        if candidates.is_empty() {
            return Err(Contradiction { cell: None });
        }
        let cell = candidates[random.below(candidates.len() as u64) as usize];
        let options = self.domains[cell].intersection(piece_domain);
        Ok((cell, self.pick_variant(options, random)))
    }

    fn choose_from_frontier(
        &self,
        missing_pieces: &[usize],
        random: &mut SeededRandom,
    ) -> Result<(usize, usize), Contradiction> {
        let openings = &self.frontier.openings;
        if openings.is_empty() {
            return Err(Contradiction { cell: None });
        }
        let (_, cell) = openings[random.below(openings.len() as u64) as usize];
        let required = missing_pieces
            .iter()
            .fold(Domain::default(), |domain, &piece| {
                domain.union(self.solver.piece_variants[piece])
            })
            .intersection(self.domains[cell]);
        if !required.is_empty() && random.below(REQUIRED_PIECE_ODDS) == 0 {
            return Ok((cell, self.pick_variant(required, random)));
        }
        Ok((cell, self.pick_variant(self.domains[cell], random)))
    }

    fn pick_variant(&self, options: Domain, random: &mut SeededRandom) -> usize {
        let total: u64 = options
            .iter()
            .map(|variant| self.solver.variants[variant].weight)
            .sum();
        let mut roll = random.below(total.max(1));
        for variant in options.iter() {
            let weight = self.solver.variants[variant].weight;
            if roll < weight {
                return variant;
            }
            roll -= weight;
        }
        options.first()
    }

    fn propagate(&mut self) -> Result<(), Contradiction> {
        while let Some(cell) = self.pending.pop() {
            self.is_pending[cell] = false;
            for face in 0..WFC_FACE_COUNT {
                let Some(neighbor) = neighbor_cell(self.solver.grid, cell, face) else {
                    continue;
                };
                let mut allowed = Domain::default();
                let mut unseen = self.domains[cell];
                while !unseen.is_empty() {
                    let label = self.solver.variants[unseen.first()].faces[face];
                    let label_variants = &self.solver.face_label_variants[label];
                    allowed = allowed.union(label_variants[opposite_face(face)]);
                    unseen = unseen.without(label_variants[face]);
                }
                self.restrict(neighbor, allowed)?;
            }
        }
        Ok(())
    }

    fn restrict(&mut self, cell: usize, allowed: Domain) -> Result<(), Contradiction> {
        let previous = self.domains[cell];
        let next = previous.intersection(allowed);
        if next == previous {
            return Ok(());
        }
        if next.is_empty() {
            return Err(Contradiction { cell: Some(cell) });
        }
        self.trail.push((cell, previous));
        self.replace_domain(cell, next);
        self.enqueue(cell);
        if next.count() == 1 {
            let piece_index = self.solver.variants[next.first()].placement.piece_index;
            let maximum = self.solver.maximum_counts[piece_index];
            if self.placed_counts[piece_index] > maximum {
                return Err(Contradiction { cell: Some(cell) });
            }
            if self.placed_counts[piece_index] == maximum {
                self.forbid_piece_elsewhere(piece_index)?;
            }
        }
        Ok(())
    }

    fn forbid_piece_elsewhere(&mut self, piece_index: usize) -> Result<(), Contradiction> {
        let piece_domain = self.solver.piece_variants[piece_index];
        let affected: Vec<usize> = self
            .open_cells
            .iter()
            .map(|&(_, _, cell)| cell)
            .filter(|&cell| !self.domains[cell].intersection(piece_domain).is_empty())
            .collect();
        for cell in affected {
            let remaining = self.domains[cell].without(piece_domain);
            self.restrict(cell, remaining)?;
        }
        Ok(())
    }

    fn enqueue(&mut self, cell: usize) {
        if !self.is_pending[cell] {
            self.is_pending[cell] = true;
            self.pending.push(cell);
        }
    }

    fn undo_to(&mut self, trail_length: usize) {
        for cell in std::mem::take(&mut self.pending) {
            self.is_pending[cell] = false;
        }
        while self.trail.len() > trail_length {
            if let Some((cell, previous)) = self.trail.pop() {
                self.replace_domain(cell, previous);
            }
        }
    }

    fn replace_domain(&mut self, cell: usize, next: Domain) {
        let previous = self.domains[cell];
        if previous.count() == 1 {
            let piece_index = self.solver.variants[previous.first()].placement.piece_index;
            self.placed_counts[piece_index] -= 1;
            self.unsettle(cell);
        } else {
            self.open_cells
                .remove(&(previous.count(), self.tie_breakers[cell], cell));
        }
        if next.count() == 1 {
            let piece_index = self.solver.variants[next.first()].placement.piece_index;
            self.placed_counts[piece_index] += 1;
        } else {
            self.open_cells
                .insert((next.count(), self.tie_breakers[cell], cell));
        }
        self.domains[cell] = next;
        if next.count() == 1 {
            self.settle(cell);
        } else if previous.count() == 1 {
            self.reopen_frontier_towards(cell);
        }
    }

    fn is_settled_passage(&self, cell: usize) -> bool {
        let domain = self.domains[cell];
        domain.count() == 1 && self.solver.passage_variants.contains(domain.first())
    }

    fn passage_neighbors(&self, cell: usize) -> impl Iterator<Item = (usize, usize)> + use<> {
        let faces = self.solver.variants[self.domains[cell].first()].faces;
        let is_open = faces.map(|label| self.solver.passage_labels[label]);
        let grid = self.solver.grid;
        (0..WFC_FACE_COUNT)
            .filter(move |&face| is_open[face])
            .filter_map(move |face| Some((face, neighbor_cell(grid, cell, face)?)))
    }

    fn open_frontier_from(&mut self, cell: usize) {
        self.frontier.settled_passages += 1;
        for (face, neighbor) in self.passage_neighbors(cell) {
            if self.domains[neighbor].count() > 1 {
                self.frontier.insert(cell, face, neighbor);
            }
        }
    }

    fn settle(&mut self, cell: usize) {
        for face in 0..WFC_FACE_COUNT {
            if let Some(neighbor) = neighbor_cell(self.solver.grid, cell, face) {
                self.frontier.remove(neighbor, opposite_face(face));
            }
        }
        if self.is_settled_passage(cell) {
            self.open_frontier_from(cell);
        }
    }

    fn unsettle(&mut self, cell: usize) {
        if self.is_settled_passage(cell) {
            self.frontier.settled_passages -= 1;
            for face in 0..WFC_FACE_COUNT {
                self.frontier.remove(cell, face);
            }
        }
    }

    fn reopen_frontier_towards(&mut self, cell: usize) {
        for face in 0..WFC_FACE_COUNT {
            let Some(neighbor) = neighbor_cell(self.solver.grid, cell, face) else {
                continue;
            };
            let towards_cell = opposite_face(face);
            if self.is_settled_passage(neighbor)
                && self
                    .passage_neighbors(neighbor)
                    .any(|(open_face, _)| open_face == towards_cell)
            {
                self.frontier.insert(neighbor, towards_cell, cell);
            }
        }
    }
}

pub fn assemble_wfc_voxels<Block>(
    rules: &WfcRules,
    solution: &WfcSolution,
    piece_voxel: impl Fn(usize, [u32; 3]) -> Option<Block>,
    mut emit: impl FnMut([u32; 3], Option<Block>),
) {
    let size = rules.piece_size;
    for (index, placement) in solution.cells.iter().enumerate() {
        let Some(placement) = placement else {
            continue;
        };
        if rules.pieces[placement.piece_index].structure.is_none() {
            continue;
        }
        let cell = cell_coordinate(solution.grid, index);
        for y in 0..size[1] {
            for z in 0..size[2] {
                for x in 0..size[0] {
                    let block = piece_voxel(placement.piece_index, [x, y, z]);
                    if block.is_none() && !rules.carve_air {
                        continue;
                    }
                    let rotated = structure_rotate_local_coordinate(
                        [x, y, z],
                        size,
                        placement.rotation_steps,
                    );
                    emit(
                        std::array::from_fn(|axis| cell[axis] * size[axis] + rotated[axis]),
                        block,
                    );
                }
            }
        }
    }
}

fn default_weight() -> u32 {
    1
}

fn default_attempts() -> u32 {
    DEFAULT_WFC_ATTEMPTS
}

fn rotation_count(piece: &WfcPiece) -> u32 {
    if piece.allow_rotation {
        ROTATION_COUNT
    } else {
        1
    }
}

fn opposite_face(face: usize) -> usize {
    face ^ 1
}

fn is_horizontal(face: usize) -> bool {
    face != FACE_UP && face != FACE_DOWN
}

fn piece_offers_label(piece: &WfcPiece, face: usize, label: &str) -> bool {
    piece
        .faces
        .as_array()
        .into_iter()
        .enumerate()
        .any(|(offered_face, offered_label)| {
            offered_label == label
                && (offered_face == face
                    || (piece.allow_rotation && is_horizontal(face) && is_horizontal(offered_face)))
        })
}

fn rotate_faces(faces: [usize; WFC_FACE_COUNT], rotation_steps: u32) -> [usize; WFC_FACE_COUNT] {
    (0..rotation_steps).fold(faces, |current, _| {
        let mut rotated = current;
        rotated[FACE_NORTH] = current[FACE_EAST];
        rotated[FACE_EAST] = current[FACE_SOUTH];
        rotated[FACE_SOUTH] = current[FACE_WEST];
        rotated[FACE_WEST] = current[FACE_NORTH];
        rotated
    })
}

fn cell_index(grid: [u32; 3], cell: [u32; 3]) -> usize {
    ((cell[1] * grid[2] + cell[2]) * grid[0] + cell[0]) as usize
}

fn cell_coordinate(grid: [u32; 3], index: usize) -> [u32; 3] {
    let index = index as u32;
    [
        index % grid[0],
        index / (grid[0] * grid[2]),
        (index / grid[0]) % grid[2],
    ]
}

fn neighbor_cell(grid: [u32; 3], index: usize, face: usize) -> Option<usize> {
    let cell = cell_coordinate(grid, index);
    let mut neighbor = [0u32; 3];
    for axis in 0..3 {
        neighbor[axis] = cell[axis].checked_add_signed(FACE_OFFSETS[face][axis])?;
        if neighbor[axis] >= grid[axis] {
            return None;
        }
    }
    Some(cell_index(grid, neighbor))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(structure: &str, weight: u32, allow_rotation: bool, faces: [&str; 6]) -> WfcPiece {
        let [east, west, up, down, south, north] = faces.map(str::to_owned);
        WfcPiece {
            structure: Some(structure.to_owned()),
            weight,
            allow_rotation,
            min_count: 0,
            max_count: None,
            layers: None,
            terrain: WfcTerrain::Free,
            faces: WfcFaces {
                east,
                west,
                up,
                down,
                south,
                north,
            },
        }
    }

    fn dungeon_rules(grid: [u32; 3]) -> WfcRules {
        let wall = vec!["rocha".to_owned()];
        WfcRules {
            piece_size: [4, 4, 4],
            grid,
            pieces: vec![
                piece("rocha", 6, false, ["rocha"; 6]),
                piece(
                    "corredor",
                    6,
                    true,
                    ["porta", "porta", "rocha", "rocha", "rocha", "rocha"],
                ),
                piece(
                    "curva",
                    4,
                    true,
                    ["porta", "rocha", "rocha", "rocha", "porta", "rocha"],
                ),
                piece(
                    "sala",
                    3,
                    false,
                    ["porta", "porta", "rocha", "rocha", "porta", "porta"],
                ),
                piece(
                    "fim",
                    1,
                    true,
                    ["porta", "rocha", "rocha", "rocha", "rocha", "rocha"],
                ),
                piece(
                    "escada_base",
                    1,
                    true,
                    ["porta", "rocha", "escada", "rocha", "rocha", "rocha"],
                ),
                piece(
                    "escada_topo",
                    1,
                    true,
                    ["porta", "rocha", "rocha", "escada", "rocha", "rocha"],
                ),
            ],
            border: WfcFaces {
                east: wall.clone(),
                west: wall.clone(),
                up: wall.clone(),
                down: wall.clone(),
                south: wall.clone(),
                north: wall,
            },
            passages: Vec::new(),
            oriented: Vec::new(),
            carve_air: false,
            max_attempts: DEFAULT_WFC_ATTEMPTS,
        }
    }

    fn rotated_labels(rules: &WfcRules, placement: WfcPlacement) -> [String; 6] {
        let faces = rules.pieces[placement.piece_index].faces.as_array();
        rotate_faces([0, 1, 2, 3, 4, 5], placement.rotation_steps)
            .map(|source_face| faces[source_face].clone())
    }

    fn assert_faces_match(rules: &WfcRules, solution: &WfcSolution) {
        for (index, placement) in solution.cells.iter().enumerate() {
            let Some(placement) = *placement else {
                continue;
            };
            let labels = rotated_labels(rules, placement);
            for (face, label) in labels.iter().enumerate() {
                match neighbor_cell(rules.grid, index, face) {
                    Some(neighbor) => {
                        if let Some(other) = solution.cells[neighbor] {
                            let other_labels = rotated_labels(rules, other);
                            assert_eq!(*label, other_labels[opposite_face(face)]);
                        } else {
                            assert!(!rules.passages.contains(label));
                        }
                    }
                    None => {
                        let border = rules.border.as_array()[face];
                        assert!(border.is_empty() || border.contains(label));
                    }
                }
            }
        }
    }

    fn count_piece(solution: &WfcSolution, piece_index: usize) -> u32 {
        solution
            .cells
            .iter()
            .flatten()
            .filter(|placement| placement.piece_index == piece_index)
            .count() as u32
    }

    #[test]
    fn solutions_respect_faces_and_border() {
        let rules = dungeon_rules([12, 3, 12]);
        let solver = WfcSolver::new(&rules).expect("regras validas");
        for seed in 0..40 {
            let solution = solver.solve_on_flat_ground(seed, 0).expect("solucao");
            assert!(solution.cells.iter().all(Option::is_some));
            assert_faces_match(&rules, &solution);
        }
    }

    #[test]
    fn same_seed_repeats_and_other_seed_varies() {
        let rules = dungeon_rules([10, 2, 10]);
        let first = WfcSolver::new(&rules)
            .expect("regras")
            .solve_on_flat_ground(77, 0);
        let second = WfcSolver::new(&rules)
            .expect("regras")
            .solve_on_flat_ground(77, 0);
        let other = WfcSolver::new(&rules)
            .expect("regras")
            .solve_on_flat_ground(78, 0);
        assert_eq!(first, second);
        assert_ne!(first, other);
    }

    #[test]
    fn counts_stay_between_minimum_and_maximum() {
        let mut rules = dungeon_rules([8, 2, 8]);
        rules.pieces[3].min_count = 2;
        rules.pieces[3].max_count = Some(3);
        rules.pieces[4].max_count = Some(5);
        rules.pieces[6].max_count = Some(0);
        let solver = WfcSolver::new(&rules).expect("regras");
        for seed in 0..40 {
            let solution = solver.solve_on_flat_ground(seed, 0).expect("solucao");
            assert_faces_match(&rules, &solution);
            assert!((2..=3).contains(&count_piece(&solution, 3)));
            assert!(count_piece(&solution, 4) <= 5);
            assert_eq!(count_piece(&solution, 5), 0);
            assert_eq!(count_piece(&solution, 6), 0);
        }
    }

    #[test]
    fn passages_leave_a_single_connected_area() {
        let mut rules = dungeon_rules([16, 4, 16]);
        rules.passages = vec!["porta".to_owned(), "escada".to_owned()];
        rules.pieces[3].min_count = 2;
        rules.pieces[3].max_count = Some(3);
        rules.pieces[5].min_count = 1;
        rules.pieces[5].max_count = Some(1);
        let solver = WfcSolver::new(&rules).expect("regras");
        let mut dropped_cells = 0;
        for seed in 0..40 {
            let solution = solver.solve_on_flat_ground(seed, 0).expect("solucao");
            assert_faces_match(&rules, &solution);
            assert!(count_piece(&solution, 3) >= 2);
            dropped_cells += solution.cells.iter().filter(|cell| cell.is_none()).count();
            let rooms: Vec<usize> = (0..solution.cells.len())
                .filter(|&index| solution.cells[index].is_some_and(|cell| cell.piece_index != 0))
                .collect();
            let mut reached = BTreeSet::from([rooms[0]]);
            let mut queue = vec![rooms[0]];
            while let Some(index) = queue.pop() {
                let labels = rotated_labels(&rules, solution.cells[index].expect("sala"));
                for (face, label) in labels.iter().enumerate() {
                    if rules.passages.contains(label) {
                        let neighbor = neighbor_cell(rules.grid, index, face).expect("vizinho");
                        if reached.insert(neighbor) {
                            queue.push(neighbor);
                        }
                    }
                }
            }
            assert_eq!(reached.len(), rooms.len());
        }
        assert!(dropped_cells > 0);
    }

    #[test]
    fn layers_and_oriented_labels_restrict_vertical_pieces() {
        let mut rules = dungeon_rules([8, 4, 8]);
        rules.oriented = vec!["escada".to_owned()];
        rules.passages = vec!["porta".to_owned(), "escada".to_owned()];
        rules.pieces[5].min_count = 2;
        rules.pieces[5].layers = Some([1, 1]);
        let solver = WfcSolver::new(&rules).expect("regras");
        for seed in 0..40 {
            let solution = solver.solve_on_flat_ground(seed, 0).expect("solucao");
            assert_faces_match(&rules, &solution);
            let mut stairs = 0;
            for (index, placement) in solution.cells.iter().enumerate() {
                let Some(placement) = placement.filter(|placement| placement.piece_index == 5)
                else {
                    continue;
                };
                stairs += 1;
                assert_eq!(cell_coordinate(rules.grid, index)[1], 1);
                let above = neighbor_cell(rules.grid, index, FACE_UP).expect("andar acima");
                assert_eq!(
                    solution.cells[above],
                    Some(WfcPlacement {
                        piece_index: 6,
                        rotation_steps: placement.rotation_steps,
                    })
                );
            }
            assert!(stairs >= 2);
        }

        rules.pieces[5].layers = Some([1, 4]);
        assert!(matches!(
            WfcSolver::new(&rules),
            Err(WfcRulesError::InvalidLayers { .. })
        ));
    }

    #[test]
    fn rejects_rules_that_can_never_work() {
        let mut rules = dungeon_rules([4, 1, 4]);
        rules.border.east = vec!["inexistente".to_owned()];
        let solver = WfcSolver::new(&rules).expect("regras");
        assert!(matches!(
            solver.solve_on_flat_ground(1, 0),
            Err(WfcSolveError::Impossible { cell: [3, 0, 0] })
        ));

        let mut rules = dungeon_rules([4, 1, 4]);
        rules.pieces[0].weight = 0;
        assert!(matches!(
            WfcSolver::new(&rules),
            Err(WfcRulesError::InvalidWeight { .. })
        ));

        let mut rules = dungeon_rules([4, 1, 4]);
        rules.piece_size = [4, 4, 5];
        assert!(matches!(
            WfcSolver::new(&rules),
            Err(WfcRulesError::RotationNeedsSquarePiece { .. })
        ));

        let rules = dungeon_rules([u32::MAX, u32::MAX, u32::MAX]);
        assert!(matches!(
            WfcSolver::new(&rules),
            Err(WfcRulesError::TooManyCells { .. })
        ));
    }

    #[test]
    fn minimum_that_only_fits_in_split_areas_is_refused_at_once() {
        let mut rules = dungeon_rules([9, 1, 3]);
        rules.passages = vec!["porta".to_owned()];
        for piece in &mut rules.pieces[1..] {
            piece.terrain = WfcTerrain::Buried;
        }
        rules.pieces[1].min_count = 5;
        let solver = WfcSolver::new(&rules).expect("regras");
        let split_by_valley = |[x, _]: [u32; 2]| WfcGroundCell {
            lowest: if x == 4 { 0 } else { 10 },
            highest: 10,
            is_flooded: false,
        };
        assert!(solver.solve_on_flat_ground(3, 10).is_ok());
        assert!(solver.solve(3, split_by_valley).is_ok());
        rules.pieces[1].min_count = 13;
        let solver = WfcSolver::new(&rules).expect("regras");
        assert_eq!(
            solver.solve(3, split_by_valley),
            Err(WfcSolveError::MinimumDoesNotFit)
        );
    }

    #[test]
    fn exhausted_attempts_report_the_blocked_cell() {
        let mut rules = dungeon_rules([3, 1, 1]);
        rules.border = WfcFaces::default();
        rules.pieces = vec![
            piece("a", 1, false, ["1", "2", "x", "x", "x", "x"]),
            piece("b", 1, false, ["2", "1", "x", "x", "x", "x"]),
        ];
        rules.pieces[0].max_count = Some(1);
        rules.pieces[1].max_count = Some(1);
        let error = WfcSolver::new(&rules)
            .expect("regras")
            .solve_on_flat_ground(5, 0);
        assert!(matches!(
            error,
            Err(WfcSolveError::AttemptsExhausted { attempts: 16, .. })
        ));
    }

    #[test]
    fn unmatched_faces_name_the_piece_and_label() {
        let mut rules = dungeon_rules([4, 1, 4]);
        assert!(rules.unmatched_faces().is_empty());
        rules.pieces[2].faces.up = "telhado".to_owned();
        assert_eq!(
            rules.unmatched_faces(),
            vec![WfcUnmatchedFace {
                piece_index: 2,
                face_name: "up",
                label: "telhado".to_owned(),
            }]
        );
    }

    #[test]
    fn face_rotation_follows_voxel_rotation() {
        let size = [5, 5, 5];
        let face_centers: [[u32; 3]; 6] = [
            [4, 2, 2],
            [0, 2, 2],
            [2, 4, 2],
            [2, 0, 2],
            [2, 2, 4],
            [2, 2, 0],
        ];
        for rotation_steps in 0..ROTATION_COUNT {
            let rotated = rotate_faces([0, 1, 2, 3, 4, 5], rotation_steps);
            for (face, &source_face) in rotated.iter().enumerate() {
                assert_eq!(
                    structure_rotate_local_coordinate(
                        face_centers[source_face],
                        size,
                        rotation_steps
                    ),
                    face_centers[face]
                );
            }
        }
    }

    #[test]
    fn assembly_rotates_pieces_and_carves_only_kept_cells() {
        let mut rules = dungeon_rules([2, 1, 1]);
        rules.piece_size = [2, 1, 2];
        rules.carve_air = true;
        let solution = WfcSolution {
            grid: [2, 1, 1],
            cells: vec![
                None,
                Some(WfcPlacement {
                    piece_index: 1,
                    rotation_steps: 1,
                }),
            ],
            attempts: 1,
        };
        let marker = |piece_index: usize, voxel: [u32; 3]| {
            (piece_index == 1 && voxel == [1, 0, 1]).then_some(9u16)
        };
        let mut voxels = BTreeMap::new();
        assemble_wfc_voxels(&rules, &solution, marker, |position, block| {
            assert!(voxels.insert(position, block).is_none());
        });
        assert_eq!(
            voxels,
            BTreeMap::from([
                ([2, 0, 0], None),
                ([3, 0, 0], Some(9)),
                ([2, 0, 1], None),
                ([3, 0, 1], None),
            ])
        );

        rules.carve_air = false;
        let mut solid_voxels = 0;
        assemble_wfc_voxels(&rules, &solution, marker, |_, _| solid_voxels += 1);
        assert_eq!(solid_voxels, 1);

        rules.carve_air = true;
        rules.pieces[1].structure = None;
        assemble_wfc_voxels(&rules, &solution, marker, |_, _| solid_voxels += 1);
        assert_eq!(solid_voxels, 1);
    }

    fn core_structure(name: &str) -> serde_json::Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../mods/core/structures")
            .join(format!("{name}.json"));
        let source = std::fs::read_to_string(path).expect("estrutura do mods/core");
        serde_json::from_str(&source).expect("json da estrutura")
    }

    fn walkable_from(solid: &BTreeMap<[u32; 3], bool>, start: [u32; 3]) -> BTreeSet<[u32; 3]> {
        let is_free = |x: u32, y: u32, z: u32| solid.get(&[x, y, z]) == Some(&false);
        let stands = |x: u32, y: u32, z: u32| {
            y > 0
                && is_free(x, y, z)
                && is_free(x, y + 1, z)
                && solid.get(&[x, y - 1, z]) == Some(&true)
        };
        assert!(stands(start[0], start[1], start[2]));
        let mut reached = BTreeSet::from([start]);
        let mut queue = vec![start];
        while let Some([x, y, z]) = queue.pop() {
            for face in [FACE_EAST, FACE_WEST, FACE_SOUTH, FACE_NORTH] {
                let (Some(next_x), Some(next_z)) = (
                    x.checked_add_signed(FACE_OFFSETS[face][0]),
                    z.checked_add_signed(FACE_OFFSETS[face][2]),
                ) else {
                    continue;
                };
                for next_y in [y + 1, y, y.saturating_sub(1)] {
                    let clears_head = next_y != y + 1 || is_free(x, y + 2, z);
                    let position = [next_x, next_y, next_z];
                    if clears_head && stands(next_x, next_y, next_z) && reached.insert(position) {
                        queue.push(position);
                    }
                }
            }
        }
        reached
    }

    #[test]
    fn core_dungeon_can_be_walked_from_the_entrance_to_every_room() {
        let rules: WfcRules = serde_json::from_value(core_structure("masmorra")).expect("regras");
        assert!(rules.unmatched_faces().is_empty());
        let layers: Vec<Option<Vec<Vec<Vec<char>>>>> = rules
            .pieces
            .iter()
            .map(|piece| {
                let document = core_structure(piece.structure.as_deref()?);
                let rows: Vec<Vec<String>> =
                    serde_json::from_value(document["layers_y"].clone()).expect("camadas");
                Some(
                    rows.iter()
                        .map(|layer| layer.iter().map(|row| row.chars().collect()).collect())
                        .collect(),
                )
            })
            .collect();
        let entrance = rules
            .pieces
            .iter()
            .position(|piece| piece.structure.as_deref() == Some("masmorra_entrada"))
            .expect("entrada");
        let entrance_layers = layers[entrance].as_ref().expect("camadas da entrada");
        let door_side = rules.piece_size[0] as usize - 1;
        let door_columns: Vec<usize> = (0..rules.piece_size[2] as usize)
            .filter(|&z| entrance_layers[1][z][door_side] == '.')
            .collect();
        assert_eq!(door_columns.len(), 2);
        let door_height = 3 + SURFACE_PIECE_SLACK as usize;
        for z in door_columns {
            assert!((1..=door_height).all(|y| entrance_layers[y][z][door_side] == '.'));
        }
        let solver = WfcSolver::new(&rules).expect("solver");
        for seed in 0..60 {
            let rise = if seed % 2 == 0 { 0 } else { 3 };
            let ground = |[x, _]: [u32; 2]| WfcGroundCell {
                lowest: 24 + (x as i32 - 6) * rise,
                highest: 25 + (x as i32 - 6) * rise,
                is_flooded: false,
            };
            let solution = solver.solve(seed, ground).expect("solucao");
            let mut solid = BTreeMap::new();
            assemble_wfc_voxels(
                &rules,
                &solution,
                |piece_index, [x, y, z]| {
                    let symbol = layers[piece_index].as_ref()?[y as usize][z as usize][x as usize];
                    (symbol != '.').then_some(symbol)
                },
                |position, symbol| {
                    let is_solid = symbol.is_some_and(|symbol| symbol != 'T');
                    assert!(solid.insert(position, is_solid).is_none());
                },
            );
            let origins: Vec<(usize, [u32; 3])> = solution
                .cells
                .iter()
                .enumerate()
                .filter_map(|(index, placement)| {
                    let piece_index = (*placement)?.piece_index;
                    rules.pieces[piece_index].structure.as_ref()?;
                    let cell = cell_coordinate(rules.grid, index);
                    let origin = std::array::from_fn(|axis| cell[axis] * rules.piece_size[axis]);
                    Some((piece_index, origin))
                })
                .collect();
            let [x, y, z] = origins
                .iter()
                .find(|(piece_index, _)| *piece_index == entrance)
                .expect("entrada no mapa")
                .1;
            for (piece_index, [x, y, _]) in &origins {
                let ground_cell = ground([x / rules.piece_size[0], 0]);
                if *piece_index == entrance {
                    assert!((*y as i32 - ground_cell.lowest).abs() <= SURFACE_PIECE_SLACK);
                } else {
                    let top = *y + rules.piece_size[1] - 1;
                    assert!((top as i32) < ground_cell.lowest);
                }
            }
            let reached = walkable_from(&solid, [x + 3, y + 1, z + 3]);
            for (piece_index, [x, y, z]) in origins {
                assert!(
                    reached.contains(&[x + 3, y + 1, z + 3]),
                    "semente {seed}: peça {piece_index} inalcançável em {:?}",
                    [x, y, z]
                );
            }
        }
    }

    #[test]
    fn rules_read_from_json_with_defaults() {
        let faces = r#"{"east":"a","west":"a","up":"a","down":"a","south":"a","north":"a"}"#;
        let source = format!(
            r#"{{"name":"x","kind":"wfc","piece_size":[4,4,4],"grid":[2,1,2],
            "pieces":[{{"structure":"sala","faces":{faces}}}],"border":{{"east":["a"]}}}}"#
        );
        let rules: WfcRules = serde_json::from_str(&source).expect("json");
        assert_eq!(rules.pieces[0].weight, 1);
        assert_eq!(rules.pieces[0].terrain, WfcTerrain::Free);
        assert_eq!(rules.max_attempts, DEFAULT_WFC_ATTEMPTS);
        assert_eq!(rules.border.east, vec!["a".to_owned()]);
        assert!(rules.border.west.is_empty());
        assert_eq!(rules.extents(), [8, 4, 8]);
        let text = serde_json::to_string(&rules).expect("serializar");
        assert_eq!(
            serde_json::from_str::<WfcRules>(&text).expect("json"),
            rules
        );
    }
}
