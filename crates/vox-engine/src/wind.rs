use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::Arc;

use bevy_ecs::prelude::{Component, Resource};
use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Vec2, Vec3};
use vox_vpack::atmosphere::{BiomeAtmosphere, BiomeWind};

use crate::biome_lookup::BiomeLookup;
use crate::job_system::JobSystem;
use crate::player::PLAYER_WALK_SPEED;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_mirror::MirrorManager;
use crate::wind_field::{WIND_SECTORS, WindField, WindFieldPair, WindFieldTracker, sector_direction};
use crate::world_clock::WORLD_CLOCK_TICKS_PER_SECOND;

pub(crate) const MAX_WIND_SOURCES: usize = 64;
pub(crate) const WIND_PUSH_THRESHOLD: f32 = 14.0;
pub(crate) const GUST_CELL_BLOCKS: [f32; 2] = [24.0, 8.0];
pub(crate) const GUST_WEIGHTS: [f32; 2] = [0.7, 0.3];
pub(crate) const ALTITUDE_GAIN: f32 = 0.5;
const ALTITUDE_START_ABOVE_SEA: f32 = 24.0;
const ALTITUDE_END_ABOVE_SEA: f32 = 160.0;
const GUST_LATTICE_MASK: i32 = 255;
const GUST_PERIOD_BLOCKS: f64 = GUST_CELL_BLOCKS[0] as f64 * (GUST_LATTICE_MASK + 1) as f64;
const GUST_SEEDS: [u32; 2] = [0x51AB_7C03, 0x1F83_D9AB];
const CALM_SPEED: f64 = 2.0;
const STORM_SPEED_GAIN: f64 = 16.0;
const SPEED_CONTRAST: [f64; 2] = [0.2, 0.8];
const SPEED_EXPONENT: f64 = 2.5;
const SPEED_OCTAVES: [NoiseOctave; 2] = [
    NoiseOctave { blocks: 1000.0, seconds: 300.0, weight: 0.7, seed: 0x2545_F491 },
    NoiseOctave { blocks: 380.0, seconds: 90.0, weight: 0.3, seed: 0x9E37_79B9 },
];
const HEADING_OCTAVES: [NoiseOctave; 1] = [NoiseOctave {
    blocks: 1400.0,
    seconds: 420.0,
    weight: 1.0,
    seed: 0x6C07_8965,
}];
const HEADING_SWING_RADIANS: f64 = 1.3;
const CLOUD_BASE_DIRECTION: [f64; 2] = [0.8, 0.6];
const CLOUD_SWINGS: [CloudSwing; 2] = [
    CloudSwing { axis: [-0.6, 0.8], amplitude: 0.75, period_seconds: 1380.0 },
    CloudSwing { axis: [0.6, 0.8], amplitude: 0.25, period_seconds: 540.0 },
];
const BIOME_BLEND_PER_TICK: f32 = 1.0 / 180.0;
const SOURCE_REACH_INTERVAL_TICKS: u64 = 10;
const SOURCE_REACH_STEP: f32 = 0.5;
const SOURCE_SPREAD: f32 = 0.5;
const PUSH_RESPONSE: f32 = 0.45;
const PLAYER_PUSH_CAP: f32 = 0.6 * PLAYER_WALK_SPEED;
const GROUND_MOB_PUSH_CAP: f32 = 3.0;
const FLYING_MOB_PUSH_CAP: f32 = 4.5;
const FLYING_MOB_PUSH_GAIN: f32 = 1.5;
const SPEED_BUCKET_BLOCKS: f32 = 2.0;

struct NoiseOctave {
    blocks: f64,
    seconds: f64,
    weight: f64,
    seed: u32,
}

struct CloudSwing {
    axis: [f64; 2],
    amplitude: f64,
    period_seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CloudDrift {
    pub(crate) displacement: [f64; 2],
    pub(crate) velocity: [f64; 2],
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub(crate) struct WindSource {
    pub direction: [f32; 3],
    pub range: f32,
    pub radius: f32,
    pub strength: f32,
    // bit 0 = desligada | bit 1 = atravessa blocos
    pub flags: u32,
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub(crate) struct WindResistance {
    pub resistance: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub(crate) struct ActiveWindSource {
    pub(crate) position: [f32; 3],
    pub(crate) range: f32,
    pub(crate) direction: [f32; 3],
    pub(crate) radius: f32,
    pub(crate) strength: f32,
    pub(crate) reserved: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindSourceCandidate {
    pub(crate) entity_bits: u64,
    pub(crate) position: Vec3,
    pub(crate) source: WindSource,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WindSample {
    pub(crate) velocity: Vec3,
    pub(crate) free_speed: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct WindSampler {
    pub(crate) velocity: Vec2,
    pub(crate) gustiness: f32,
    pub(crate) gust_offset: [f64; 2],
    pub(crate) altitude_range: [f32; 2],
    pub(crate) fields: WindFieldPair,
    pub(crate) sources: Arc<[ActiveWindSource]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindChange {
    pub(crate) velocity: Vec2,
    pub(crate) sector: u32,
}

pub(crate) struct WindTick<'a> {
    pub(crate) tick: u64,
    pub(crate) total_ticks: u64,
    pub(crate) focus: Vec3,
    pub(crate) delta_seconds: f32,
    pub(crate) biomes: Option<&'a mut BiomeLookup>,
    pub(crate) mirror: Option<&'a MirrorManager>,
    pub(crate) sources: Vec<WindSourceCandidate>,
}

#[derive(Resource)]
pub(crate) struct WindState {
    seed: u32,
    biome_winds: Arc<[BiomeWind]>,
    biome_wind: Option<BiomeWind>,
    sampler: WindSampler,
    tracker: WindFieldTracker,
    source_reach: HashMap<u64, (WindSource, Vec3, f32)>,
    announced: Option<[u32; 2]>,
    push_enabled: bool,
    waits_for_field: bool,
}

impl Default for WindState {
    fn default() -> Self {
        Self {
            seed: 0,
            biome_winds: Arc::default(),
            biome_wind: None,
            sampler: WindSampler::default(),
            tracker: WindFieldTracker::default(),
            source_reach: HashMap::new(),
            announced: None,
            push_enabled: true,
            waits_for_field: false,
        }
    }
}

impl WindState {
    pub(crate) fn configure_job_system(&mut self, job_system: Arc<JobSystem>) {
        self.tracker.configure_job_system(job_system);
    }

    pub(crate) fn apply_scheduler_config(
        &mut self,
        config: &vox_config::SimulationSchedulerConfig,
    ) {
        self.tracker.configure_schedule(
            u64::from(config.wind_interval_ticks),
            config.wind_pages_per_tick as usize,
        );
    }

    pub(crate) fn stop_jobs(&mut self) {
        self.tracker.stop_jobs();
    }

    pub(crate) fn configure_content(&mut self, assets: &VoxelAssets) {
        self.seed = assets.biomes.globals.semente as u32;
        self.biome_winds = assets
            .biome_atmospheres
            .iter()
            .map(|atmosphere: &BiomeAtmosphere| atmosphere.wind)
            .collect();
        self.sampler.altitude_range = altitude_range(assets.biomes.globals.sea_level);
        self.tracker
            .configure_permeable_blocks(assets.wind_permeable_blocks());
        self.forget_world();
    }

    pub(crate) fn configure_runtime(&mut self, push_enabled: bool, waits_for_field: bool) {
        self.push_enabled = push_enabled;
        self.waits_for_field = waits_for_field;
    }

    pub(crate) fn forget_world(&mut self) {
        self.biome_wind = None;
        self.source_reach.clear();
        self.tracker.reset();
        self.sampler.fields = WindFieldPair::default();
        self.sampler.sources = Arc::default();
    }

    pub(crate) fn sampler(&self) -> &WindSampler {
        &self.sampler
    }

    pub(crate) fn player_push(&self, position: Vec3) -> Vec2 {
        if !self.push_enabled {
            return Vec2::ZERO;
        }
        self.sampler
            .push_velocity(position)
            .clamp_length_max(PLAYER_PUSH_CAP)
    }

    pub(crate) fn mob_push(
        &self,
        position: Vec3,
        flies: bool,
        resistance: Option<&WindResistance>,
    ) -> Vec2 {
        let exposure =
            1.0 - resistance.map_or(0.0, |resistance| resistance.resistance.clamp(0.0, 1.0));
        if !self.push_enabled || exposure <= 0.0 {
            return Vec2::ZERO;
        }
        let (gain, cap) = if flies {
            (FLYING_MOB_PUSH_GAIN, FLYING_MOB_PUSH_CAP)
        } else {
            (1.0, GROUND_MOB_PUSH_CAP)
        };
        (self.sampler.push_velocity(position) * gain).clamp_length_max(cap) * exposure
    }

    pub(crate) fn advance(&mut self, mut tick: WindTick<'_>) -> Option<WindChange> {
        let _zone = vox_tracy::zone_span("wind_tick");
        let biome = self.advance_biome(tick.biomes.take(), tick.focus);
        self.sampler.velocity = regional_wind(
            self.seed,
            tick.total_ticks,
            f64::from(tick.focus.x),
            f64::from(tick.focus.z),
        ) * biome.strength;
        self.sampler.gustiness = biome.gustiness;
        for axis in 0..2 {
            let step = f64::from(self.sampler.velocity[axis] * tick.delta_seconds);
            self.sampler.gust_offset[axis] =
                (self.sampler.gust_offset[axis] + step).rem_euclid(GUST_PERIOD_BLOCKS);
        }
        self.sampler.sources = self.active_sources(&tick);
        if let Some(mirror) = tick.mirror {
            self.sampler.fields = self.tracker.advance(
                tick.tick,
                tick.focus,
                self.sampler.velocity,
                mirror,
                self.waits_for_field,
            );
        }
        self.poll_change()
    }

    fn advance_biome(&mut self, biomes: Option<&mut BiomeLookup>, focus: Vec3) -> BiomeWind {
        let target = biomes
            .and_then(|biomes| biomes.biome_at(focus.x.floor() as i32, focus.z.floor() as i32))
            .and_then(|biome| self.biome_winds.get(biome as usize).copied());
        let blended = match (self.biome_wind, target) {
            (Some(current), Some(target)) => BiomeWind {
                strength: approach(current.strength, target.strength),
                gustiness: approach(current.gustiness, target.gustiness),
            },
            (Some(current), None) => current,
            (None, Some(target)) => target,
            (None, None) => return BiomeWind::default(),
        };
        self.biome_wind = Some(blended);
        blended
    }

    fn active_sources(&mut self, tick: &WindTick<'_>) -> Arc<[ActiveWindSource]> {
        let mut candidates: Vec<(f32, &WindSourceCandidate)> = tick
            .sources
            .iter()
            .filter(|candidate| source_is_active(&candidate.source))
            .map(|candidate| (candidate.position.distance_squared(tick.focus), candidate))
            .collect();
        candidates.sort_by(|first, second| {
            first
                .0
                .total_cmp(&second.0)
                .then(first.1.entity_bits.cmp(&second.1.entity_bits))
        });
        candidates.truncate(MAX_WIND_SOURCES);
        if candidates.is_empty() {
            self.source_reach.clear();
            return Arc::default();
        }
        let mut reach_by_entity = HashMap::with_capacity(candidates.len());
        let active = candidates
            .into_iter()
            .map(|(_, candidate)| {
                let known = self
                    .source_reach
                    .get(&candidate.entity_bits)
                    .filter(|(source, position, _)| {
                        *source == candidate.source
                            && *position == candidate.position
                            && (tick.tick + candidate.entity_bits) % SOURCE_REACH_INTERVAL_TICKS
                                != 0
                    })
                    .map(|(_, _, reach)| *reach);
                let reach = known.unwrap_or_else(|| {
                    source_reach(candidate.position, &candidate.source, tick.mirror)
                });
                reach_by_entity.insert(
                    candidate.entity_bits,
                    (candidate.source, candidate.position, reach),
                );
                ActiveWindSource {
                    position: candidate.position.to_array(),
                    range: reach,
                    direction: Vec3::from_array(candidate.source.direction)
                        .normalize_or_zero()
                        .to_array(),
                    radius: candidate.source.radius,
                    strength: candidate.source.strength,
                    reserved: [0.0; 3],
                }
            })
            .collect();
        self.source_reach = reach_by_entity;
        active
    }

    fn poll_change(&mut self) -> Option<WindChange> {
        let velocity = self.sampler.velocity;
        let sector = nearest_sector(velocity);
        let bucket = (velocity.length() / SPEED_BUCKET_BLOCKS) as u32;
        (self.announced.replace([sector, bucket]) != Some([sector, bucket]))
            .then_some(WindChange { velocity, sector })
    }
}

impl WindSampler {
    pub(crate) fn wind_at(&self, position: Vec3) -> WindSample {
        let gust = self.gust_at(position) * self.altitude_factor(position.y);
        let relative = self.fields.relative_wind(position, self.velocity);
        WindSample {
            velocity: relative.velocity * gust + self.source_wind(position),
            free_speed: self.velocity.length() * gust,
        }
    }

    pub(crate) fn push_velocity(&self, position: Vec3) -> Vec2 {
        let gust = self.gust_at(position) * self.altitude_factor(position.y);
        let relative = self.fields.relative_wind(position, self.velocity);
        let wind = relative.velocity * (gust * relative.coverage) + self.source_wind(position);
        push_from_wind(Vec2::new(wind.x, wind.z))
    }

    pub(crate) fn altitude_factor(&self, height: f32) -> f32 {
        let [start, end] = self.altitude_range;
        if end <= start {
            return 1.0;
        }
        1.0 + ALTITUDE_GAIN * smooth(((height - start) / (end - start)).clamp(0.0, 1.0))
    }

    pub(crate) fn gust_at(&self, position: Vec3) -> f32 {
        let traveled: [f32; 2] = std::array::from_fn(|axis| {
            let coordinate = f64::from([position.x, position.z][axis]);
            (coordinate - self.gust_offset[axis]).rem_euclid(GUST_PERIOD_BLOCKS) as f32
        });
        (1.0 + self.gustiness * gust_noise(traveled)).max(0.0)
    }

    fn source_wind(&self, position: Vec3) -> Vec3 {
        self.sources
            .iter()
            .map(|source| source_contribution(source, position))
            .sum()
    }
}

pub(crate) fn altitude_range(sea_level: f32) -> [f32; 2] {
    [
        sea_level + ALTITUDE_START_ABOVE_SEA,
        sea_level + ALTITUDE_END_ABOVE_SEA,
    ]
}

pub(crate) fn cloud_drift(seed: u32, elapsed_seconds: f64) -> CloudDrift {
    let mut drift = CloudDrift {
        displacement: CLOUD_BASE_DIRECTION.map(|axis| axis * elapsed_seconds),
        velocity: CLOUD_BASE_DIRECTION,
    };
    for (index, swing) in CLOUD_SWINGS.iter().enumerate() {
        let frequency = TAU / swing.period_seconds;
        let phase = TAU * lattice_value([index as i32, 0, 0], seed);
        let angle = (frequency * elapsed_seconds + phase).rem_euclid(TAU);
        for axis in 0..2 {
            drift.displacement[axis] +=
                swing.axis[axis] * swing.amplitude / frequency * (angle.sin() - phase.sin());
            drift.velocity[axis] += swing.axis[axis] * swing.amplitude * angle.cos();
        }
    }
    drift
}

pub(crate) fn regional_wind(seed: u32, total_ticks: u64, x: f64, z: f64) -> Vec2 {
    let seconds = total_ticks as f64 / WORLD_CLOCK_TICKS_PER_SECOND as f64;
    let [cloud_x, cloud_z] = cloud_drift(seed, seconds).velocity;
    let swing = octave_noise(&HEADING_OCTAVES, seed, seconds, x, z) * 2.0 - 1.0;
    let heading = cloud_z.atan2(cloud_x) + swing * HEADING_SWING_RADIANS;
    let level = octave_noise(&SPEED_OCTAVES, seed, seconds, x, z);
    let [low, high] = SPEED_CONTRAST;
    let intensity = ((level - low) / (high - low)).clamp(0.0, 1.0);
    let speed = CALM_SPEED + STORM_SPEED_GAIN * intensity.powf(SPEED_EXPONENT);
    Vec2::new(
        (heading.cos() * speed) as f32,
        (heading.sin() * speed) as f32,
    )
}

pub(crate) fn gust_noise(traveled: [f32; 2]) -> f32 {
    GUST_CELL_BLOCKS
        .iter()
        .zip(GUST_WEIGHTS)
        .zip(GUST_SEEDS)
        .map(|((cell_blocks, weight), seed)| {
            let scaled = traveled.map(|axis| axis / cell_blocks);
            let cell = scaled.map(|axis| axis.floor() as i32);
            let fraction: [f32; 2] =
                std::array::from_fn(|axis| smooth(scaled[axis] - scaled[axis].floor()));
            let corner = |step_x: i32, step_z: i32| {
                let wrapped = [
                    (cell[0] + step_x) & GUST_LATTICE_MASK,
                    (cell[1] + step_z) & GUST_LATTICE_MASK,
                    0,
                ];
                lattice_value(wrapped, seed) as f32
            };
            let near = mix(corner(0, 0), corner(1, 0), fraction[0]);
            let far = mix(corner(0, 1), corner(1, 1), fraction[0]);
            weight * (mix(near, far, fraction[1]) * 2.0 - 1.0)
        })
        .sum()
}

pub(crate) fn push_from_wind(wind: Vec2) -> Vec2 {
    let speed = wind.length();
    if speed <= WIND_PUSH_THRESHOLD {
        return Vec2::ZERO;
    }
    wind / speed * (speed - WIND_PUSH_THRESHOLD) * PUSH_RESPONSE
}

pub(crate) fn nearest_sector(velocity: Vec2) -> u32 {
    let turns = f64::from(velocity.y).atan2(f64::from(velocity.x)) / TAU;
    ((turns * f64::from(WIND_SECTORS)).round() as i32).rem_euclid(WIND_SECTORS as i32) as u32
}

pub(crate) fn residual_rotation(field: &WindField, velocity: Vec2) -> [f32; 2] {
    let direction = velocity.normalize_or_zero();
    let [sector_x, sector_z] = sector_direction(field.sector);
    if direction == Vec2::ZERO {
        return [1.0, 0.0];
    }
    [
        sector_x * direction.x + sector_z * direction.y,
        sector_x * direction.y - sector_z * direction.x,
    ]
}

fn source_is_active(source: &WindSource) -> bool {
    source.flags & vox_mod_abi::WIND_SOURCE_FLAG_DISABLED == 0
        && source.range > 0.0
        && source.radius > 0.0
        && source.strength != 0.0
        && source.range.is_finite()
        && source.strength.is_finite()
}

fn source_reach(position: Vec3, source: &WindSource, mirror: Option<&MirrorManager>) -> f32 {
    let direction = Vec3::from_array(source.direction).normalize_or_zero();
    let Some(mirror) = mirror.filter(|_| {
        direction != Vec3::ZERO
            && source.flags & vox_mod_abi::WIND_SOURCE_FLAG_IGNORES_BLOCKS == 0
    }) else {
        return source.range;
    };
    let origin_voxel = position.floor().as_ivec3();
    let steps = (source.range / SOURCE_REACH_STEP).ceil() as u32;
    (1..=steps)
        .map(|step| step as f32 * SOURCE_REACH_STEP)
        .find(|distance| {
            let voxel: IVec3 = (position + direction * *distance).floor().as_ivec3();
            voxel != origin_voxel
                && mirror
                    .voxel_get(voxel.to_array())
                    .is_some_and(|sample| sample.solid)
        })
        .unwrap_or(source.range)
        .min(source.range)
}

fn source_contribution(source: &ActiveWindSource, position: Vec3) -> Vec3 {
    let offset = position - Vec3::from_array(source.position);
    let direction = Vec3::from_array(source.direction);
    if direction == Vec3::ZERO {
        let distance = offset.length();
        let fade = (1.0 - distance / source.range).max(0.0);
        return offset.normalize_or_zero() * (source.strength * fade);
    }
    let along = offset.dot(direction);
    if along < 0.0 || along > source.range {
        return Vec3::ZERO;
    }
    let progress = along / source.range;
    let radius = source.radius * (1.0 + SOURCE_SPREAD * progress);
    let aside = (offset - direction * along).length();
    let fade = (1.0 - progress) * smooth((1.0 - aside / radius).clamp(0.0, 1.0));
    direction * (source.strength * fade)
}

fn octave_noise(octaves: &[NoiseOctave], seed: u32, seconds: f64, x: f64, z: f64) -> f64 {
    octaves
        .iter()
        .map(|octave| {
            let coordinates = [
                x / octave.blocks,
                z / octave.blocks,
                seconds / octave.seconds,
            ];
            octave.weight * lattice_noise(coordinates, seed ^ octave.seed)
        })
        .sum()
}

fn lattice_noise(coordinates: [f64; 3], seed: u32) -> f64 {
    let cell = coordinates.map(|axis| axis.floor() as i64 as i32);
    let fraction = coordinates.map(|axis| {
        let amount = axis - axis.floor();
        amount * amount * (3.0 - 2.0 * amount)
    });
    (0..8)
        .map(|corner| {
            let steps: [i32; 3] = std::array::from_fn(|axis| (corner >> axis) & 1);
            let weight: f64 = (0..3)
                .map(|axis| {
                    if steps[axis] == 1 {
                        fraction[axis]
                    } else {
                        1.0 - fraction[axis]
                    }
                })
                .product();
            let lattice: [i32; 3] =
                std::array::from_fn(|axis| cell[axis].wrapping_add(steps[axis]));
            weight * lattice_value(lattice, seed)
        })
        .sum()
}

fn lattice_value(cell: [i32; 3], seed: u32) -> f64 {
    let mut value = seed
        ^ (cell[0] as u32).wrapping_mul(0x8DA6_B343)
        ^ (cell[1] as u32).wrapping_mul(0xD816_3841)
        ^ (cell[2] as u32).wrapping_mul(0xCB1A_B31F);
    value = (value ^ (value >> 16)).wrapping_mul(0x45D9_F3B3);
    value = (value ^ (value >> 16)).wrapping_mul(0x45D9_F3B3);
    f64::from((value ^ (value >> 16)) & 0xFFFF) / 65535.0
}

fn approach(current: f32, target: f32) -> f32 {
    mix(current, target, BIOME_BLEND_PER_TICK)
}

fn mix(first: f32, second: f32, amount: f32) -> f32 {
    first + (second - first) * amount
}

fn smooth(amount: f32) -> f32 {
    amount * amount * (3.0 - 2.0 * amount)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const TEST_SEED: u32 = 1337;

    fn sampler(velocity: Vec2) -> WindSampler {
        WindSampler {
            velocity,
            ..WindSampler::default()
        }
    }

    fn candidate(source: WindSource) -> WindSourceCandidate {
        WindSourceCandidate {
            entity_bits: 7,
            position: Vec3::new(4.5, 4.5, 4.5),
            source,
        }
    }

    fn tick_with_sources(sources: Vec<WindSourceCandidate>) -> WindTick<'static> {
        WindTick {
            tick: 1,
            total_ticks: 1,
            focus: Vec3::ZERO,
            delta_seconds: 1.0 / 60.0,
            biomes: None,
            mirror: None,
            sources,
        }
    }

    #[test]
    fn wind_regional_is_repeatable_and_continuous() {
        for sample in 0..400u64 {
            let tick = sample * 977;
            let x = sample as f64 * 61.0 - 9000.0;
            let wind = regional_wind(TEST_SEED, tick, x, 300.0);
            assert_eq!(wind, regional_wind(TEST_SEED, tick, x, 300.0));
            assert!((1.99..=18.01).contains(&wind.length()));
            assert!((wind - regional_wind(TEST_SEED, tick + 1, x, 300.0)).length() < 0.02);
            assert!((wind - regional_wind(TEST_SEED, tick, x + 1.0, 300.0)).length() < 0.2);
        }
    }

    #[test]
    fn wind_regional_changes_with_time_and_region() {
        let sectors = |winds: Vec<Vec2>| {
            let mut sectors: Vec<u32> = winds.into_iter().map(nearest_sector).collect();
            sectors.sort_unstable();
            sectors.dedup();
            sectors.len()
        };
        let by_time = (0..60).map(|minute| regional_wind(TEST_SEED, minute * 3600, 0.0, 0.0));
        let by_region = (0..60).map(|step| regional_wind(TEST_SEED, 0, step as f64 * 500.0, 0.0));
        assert!(sectors(by_time.collect()) >= 6);
        assert!(sectors(by_region.collect()) >= 6);
        let strongest = (0..4000u64)
            .map(|step| regional_wind(TEST_SEED, step * 1200, 0.0, 0.0).length())
            .fold(0.0, f32::max);
        assert!(strongest > WIND_PUSH_THRESHOLD);
    }

    #[test]
    fn wind_regional_cloud_drift_matches_its_velocity() {
        for second in [0.0, 91.0, 1234.5, 86_400.0] {
            let drift = cloud_drift(TEST_SEED, second);
            let next = cloud_drift(TEST_SEED, second + 0.01);
            for axis in 0..2 {
                let slope = (next.displacement[axis] - drift.displacement[axis]) / 0.01;
                assert!((slope - drift.velocity[axis]).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn wind_regional_gust_moves_with_the_wind() {
        let mut moving = sampler(Vec2::new(5.0, 0.0));
        moving.gustiness = 0.5;
        let before = moving.gust_at(Vec3::new(10.0, 0.0, 3.0));
        moving.gust_offset[0] = 8.0;
        assert!((moving.gust_at(Vec3::new(18.0, 0.0, 3.0)) - before).abs() < 1e-4);
        assert!((moving.gust_at(Vec3::new(6144.0 + 18.0, 0.0, 3.0)) - before).abs() < 1e-2);
    }

    #[test]
    fn biome_wind_blends_and_altitude_strengthens() {
        let mut state = WindState {
            biome_wind: Some(BiomeWind { strength: 1.0, gustiness: 0.2 }),
            ..WindState::default()
        };
        state.sampler.altitude_range = altitude_range(100.0);
        assert_eq!(state.advance_biome(None, Vec3::ZERO).strength, 1.0);
        assert_eq!(state.sampler.altitude_factor(100.0), 1.0);
        assert_eq!(state.sampler.altitude_factor(400.0), 1.0 + ALTITUDE_GAIN);
        assert!(approach(1.0, 2.0) - 1.0 < 0.01);
    }

    #[test]
    fn wind_push_starts_only_above_the_threshold() {
        assert_eq!(push_from_wind(Vec2::new(WIND_PUSH_THRESHOLD, 0.0)), Vec2::ZERO);
        let push = push_from_wind(Vec2::new(0.0, -(WIND_PUSH_THRESHOLD + 4.0)));
        assert!(push.x.abs() < 1e-6 && push.y < -1.0);
        let uncovered = sampler(Vec2::new(40.0, 0.0));
        assert_eq!(uncovered.push_velocity(Vec3::ZERO), Vec2::ZERO);
        assert!(uncovered.wind_at(Vec3::ZERO).velocity.x > 39.0);
    }

    pub(crate) fn storm_source(strength: f32) -> WindState {
        let mut state = WindState::default();
        state.configure_runtime(true, false);
        state.advance(tick_with_sources(vec![candidate(WindSource {
            direction: [1.0, 0.0, 0.0],
            range: 16.0,
            radius: 4.0,
            strength,
            flags: 0,
        })]));
        state
    }

    #[test]
    fn wind_push_respects_caps_resistance_and_setting() {
        let position = Vec3::new(5.5, 4.5, 4.5);
        let mut state = storm_source(200.0);
        assert!((state.player_push(position).x - PLAYER_PUSH_CAP).abs() < 1e-4);
        assert!((state.mob_push(position, false, None).x - GROUND_MOB_PUSH_CAP).abs() < 1e-4);
        assert!((state.mob_push(position, true, None).x - FLYING_MOB_PUSH_CAP).abs() < 1e-4);
        let half = WindResistance { resistance: 0.5 };
        let resisted = state.mob_push(position, false, Some(&half));
        assert!((resisted.x - GROUND_MOB_PUSH_CAP * 0.5).abs() < 1e-4);
        let full = WindResistance { resistance: 1.0 };
        assert_eq!(state.mob_push(position, true, Some(&full)), Vec2::ZERO);
        state.configure_runtime(false, false);
        assert_eq!(state.player_push(position), Vec2::ZERO);
        assert_eq!(state.mob_push(position, true, None), Vec2::ZERO);
        assert_eq!(storm_source(10.0).player_push(position), Vec2::ZERO);
    }

    #[test]
    fn wind_regional_gust_matches_the_shader_simulation() {
        for (point, expected) in [
            ([0.0, 0.0], 0.308644),
            ([5.5, -3.25], 0.347932),
            ([130.75, 512.5], 0.102197),
            ([-900.125, 77.0], -0.49898),
        ] {
            assert!((gust_noise(point) - expected).abs() < 1e-4);
        }
    }

    #[test]
    fn wind_source_blows_forward_and_fades() {
        let mut state = WindState::default();
        state.advance(tick_with_sources(vec![candidate(WindSource {
            direction: [0.0, 0.0, 2.0],
            range: 10.0,
            radius: 2.0,
            strength: 20.0,
            flags: 0,
        })]));
        let sampler = state.sampler();
        let near = sampler.source_wind(Vec3::new(4.5, 4.5, 5.5));
        let far = sampler.source_wind(Vec3::new(4.5, 4.5, 12.5));
        assert!(near.z > far.z && far.z > 0.0);
        assert_eq!(sampler.source_wind(Vec3::new(4.5, 4.5, 3.0)), Vec3::ZERO);
        assert_eq!(sampler.source_wind(Vec3::new(9.5, 4.5, 6.0)), Vec3::ZERO);
    }

    #[test]
    fn wind_source_radial_and_disabled() {
        let radial = WindSource {
            range: 6.0,
            radius: 6.0,
            strength: 10.0,
            ..WindSource::default()
        };
        let disabled = WindSource {
            flags: vox_mod_abi::WIND_SOURCE_FLAG_DISABLED,
            ..radial
        };
        let mut state = WindState::default();
        state.advance(tick_with_sources(vec![candidate(radial)]));
        assert!(state.sampler().source_wind(Vec3::new(6.5, 4.5, 4.5)).x > 5.0);
        state.advance(tick_with_sources(vec![candidate(disabled)]));
        assert!(state.sampler().sources.is_empty());
    }

    #[test]
    fn wind_source_stops_at_a_wall() {
        let mut mirror = MirrorManager::new(1, 1);
        let page = mirror.acquire_page([0, 0, 0]).expect("pagina");
        mirror.fill_empty(page, &[false, true]);
        crate::voxel_mirror::mirror_page_apply(&mut mirror.pool[page], [4, 4, 9], 1, &[false, true]);
        let source = WindSource {
            direction: [0.0, 0.0, 1.0],
            range: 12.0,
            radius: 1.0,
            strength: 1.0,
            flags: 0,
        };
        let position = Vec3::new(4.5, 4.5, 4.5);
        assert_eq!(source_reach(position, &source, Some(&mirror)), 4.5);
        let through = WindSource {
            flags: vox_mod_abi::WIND_SOURCE_FLAG_IGNORES_BLOCKS,
            ..source
        };
        assert_eq!(source_reach(position, &through, Some(&mirror)), 12.0);
    }
}
