use std::collections::HashMap;

use glam::{IVec3, Vec3};
use vox_vpack::audio::AudioEventKind;

use crate::voxel_fluid::FluidSample;
use crate::voxel_mirror::VoxelSample;

const PROBE_SECONDS: f32 = 0.1;
const PROBE_SAMPLES: usize = 96;
const PROBE_RADIUS: i32 = 14;
const CELL_BLOCKS: i32 = 8;
const LEVEL_RESPONSE: f32 = 0.35;
const FORGET_FACTOR: f32 = 0.85;
const START_LEVEL: f32 = 0.05;
const STOP_LEVEL: f32 = 0.015;
const EMITTERS_PER_KIND: usize = 4;
const FOLIAGE_WIND_REFERENCE: f32 = 8.0;
const APERTURE_WIND_REFERENCE: f32 = 10.0;
const APERTURE_WIND_MINIMUM: f32 = 3.0;
const MINIMUM_FLOW: f32 = 0.05;
const GUST_WIND_REFERENCE: f32 = 10.0;
const GUST_RISING: f32 = 1.25;
const GUST_FALLING: f32 = 1.05;
const AMBIENCE_KINDS: [AudioEventKind; 3] = [
    AudioEventKind::FluidFlow,
    AudioEventKind::WindFoliageRustle,
    AudioEventKind::WindApertureWhistle,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct EmitterKey {
    pub(crate) kind: AudioEventKind,
    pub(crate) cell: [i32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AmbientEmitter {
    pub(crate) key: EmitterKey,
    pub(crate) target: u32,
    pub(crate) position: Vec3,
    pub(crate) level: f32,
}

pub(crate) struct AmbienceSamplers<'a> {
    pub(crate) block: &'a dyn Fn([i32; 3]) -> Option<VoxelSample>,
    pub(crate) fluid: &'a dyn Fn([i32; 3]) -> FluidSample,
    pub(crate) wind_speed: &'a dyn Fn(Vec3) -> f32,
    pub(crate) is_foliage: &'a dyn Fn(u16) -> bool,
}

#[derive(Clone, Copy, Debug)]
struct EmitterState {
    target: u32,
    position: Vec3,
    level: f32,
    is_active: bool,
}

#[derive(Default)]
struct CellSamples {
    count: u32,
    hits: HashMap<AudioEventKind, HitSum>,
}

#[derive(Default)]
struct HitSum {
    strength: f32,
    count: u32,
    position: Vec3,
    target: u32,
}

#[derive(Default)]
pub(crate) struct AmbienceProbe {
    emitters: HashMap<EmitterKey, EmitterState>,
    seconds_until_probe: f32,
    random: AudioRandom,
    is_gusting: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AudioRandom(u32);

impl Default for AudioRandom {
    fn default() -> Self {
        Self(0x6D2B_79F5)
    }
}

impl AudioRandom {
    pub(crate) fn next_bits(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    pub(crate) fn next_share(&mut self) -> f32 {
        (self.next_bits() >> 8) as f32 / (1u32 << 24) as f32
    }

    pub(crate) fn between(&mut self, minimum: f32, maximum: f32) -> f32 {
        minimum + (maximum - minimum) * self.next_share()
    }

    pub(crate) fn jitter(&mut self, amount: f32) -> f32 {
        1.0 + self.between(-amount, amount)
    }
}

impl AmbienceProbe {
    pub(crate) fn poll_gust(&mut self, gust: f32, wind_speed: f32) -> Option<f32> {
        if self.is_gusting {
            self.is_gusting = gust > GUST_FALLING;
            return None;
        }
        self.is_gusting = gust > GUST_RISING;
        self.is_gusting
            .then_some((wind_speed / GUST_WIND_REFERENCE).clamp(0.0, 1.5))
    }

    pub(crate) fn is_due(&mut self, delta_seconds: f32) -> bool {
        self.seconds_until_probe -= delta_seconds;
        if self.seconds_until_probe > 0.0 {
            return false;
        }
        self.seconds_until_probe = PROBE_SECONDS;
        true
    }

    pub(crate) fn advance(&mut self, listener: Vec3, samplers: &AmbienceSamplers<'_>) {
        let _zone = vox_tracy::zone_span("audio_ambience_probe");
        let center = listener.floor().as_ivec3();
        let mut cells: HashMap<[i32; 3], CellSamples> = HashMap::new();
        for _ in 0..PROBE_SAMPLES {
            let voxel = center + self.random_offset();
            let samples = cells.entry(cell_of(voxel)).or_default();
            samples.count += 1;
            if let Some((kind, target, strength)) = classify(voxel, samplers) {
                let hit = samples.hits.entry(kind).or_default();
                hit.strength += strength;
                hit.count += 1;
                hit.position += voxel.as_vec3() + 0.5;
                hit.target = target;
            }
        }
        self.absorb(&cells);
        self.forget_distant(center);
        self.choose_active();
    }

    pub(crate) fn active(&self) -> impl Iterator<Item = AmbientEmitter> + '_ {
        self.emitters
            .iter()
            .filter(|(_, state)| state.is_active)
            .map(|(key, state)| AmbientEmitter {
                key: *key,
                target: state.target,
                position: state.position,
                level: state.level.sqrt(),
            })
    }

    fn random_offset(&mut self) -> IVec3 {
        let side = PROBE_RADIUS as u32 * 2 + 1;
        IVec3::from_array(std::array::from_fn(|_| {
            (self.random.next_bits() % side) as i32 - PROBE_RADIUS
        }))
    }

    fn absorb(&mut self, cells: &HashMap<[i32; 3], CellSamples>) {
        for (cell, samples) in cells {
            for kind in AMBIENCE_KINDS {
                let key = EmitterKey { kind, cell: *cell };
                let hit = samples.hits.get(&kind);
                let share = hit.map_or(0.0, |hit| hit.strength / samples.count as f32);
                if let Some(state) = self.emitters.get_mut(&key) {
                    state.level += (share - state.level) * LEVEL_RESPONSE;
                    if let Some(hit) = hit {
                        let average = hit.position / hit.count as f32;
                        state.position = state.position.lerp(average, LEVEL_RESPONSE);
                        state.target = hit.target;
                    }
                } else if let Some(hit) = hit {
                    self.emitters.insert(
                        key,
                        EmitterState {
                            target: hit.target,
                            position: hit.position / hit.count as f32,
                            level: share * LEVEL_RESPONSE,
                            is_active: false,
                        },
                    );
                }
            }
        }
    }

    fn forget_distant(&mut self, center: IVec3) {
        let low = cell_of(center - PROBE_RADIUS);
        let high = cell_of(center + PROBE_RADIUS);
        self.emitters.retain(|key, state| {
            let is_near = (0..3).all(|axis| (low[axis]..=high[axis]).contains(&key.cell[axis]));
            if !is_near {
                state.level *= FORGET_FACTOR;
            }
            state.level > STOP_LEVEL * 0.5
        });
    }

    fn choose_active(&mut self) {
        for kind in AMBIENCE_KINDS {
            let mut ranked: Vec<(f32, EmitterKey)> = self
                .emitters
                .iter()
                .filter(|(key, state)| {
                    let threshold = if state.is_active {
                        STOP_LEVEL
                    } else {
                        START_LEVEL
                    };
                    key.kind == kind && state.level >= threshold
                })
                .map(|(key, state)| {
                    let preference = if state.is_active { 1.5 } else { 1.0 };
                    (state.level * preference, *key)
                })
                .collect();
            ranked.sort_by(|left, right| {
                right
                    .0
                    .total_cmp(&left.0)
                    .then(left.1.cell.cmp(&right.1.cell))
            });
            ranked.truncate(EMITTERS_PER_KIND);
            for (key, state) in &mut self.emitters {
                if key.kind == kind {
                    state.is_active = ranked.iter().any(|(_, chosen)| chosen == key);
                }
            }
        }
    }
}

fn classify(voxel: IVec3, samplers: &AmbienceSamplers<'_>) -> Option<(AudioEventKind, u32, f32)> {
    let position = voxel.as_vec3() + 0.5;
    let fluid = (samplers.fluid)(voxel.to_array());
    if fluid.fluid_id != 0 {
        let speed = fluid.flow_xz[0].hypot(fluid.flow_xz[1]);
        return (speed > MINIMUM_FLOW).then(|| {
            (
                AudioEventKind::FluidFlow,
                u32::from(fluid.fluid_id),
                speed.min(1.0),
            )
        });
    }
    let sample = (samplers.block)(voxel.to_array())?;
    if (samplers.is_foliage)(sample.block_id) {
        let speed = (samplers.wind_speed)(position);
        let strength = (speed / FOLIAGE_WIND_REFERENCE).clamp(0.0, 1.0);
        return Some((
            AudioEventKind::WindFoliageRustle,
            u32::from(sample.block_id),
            strength,
        ));
    }
    if sample.block_id != 0 {
        return None;
    }
    let side_block = aperture_block(voxel, samplers)?;
    let speed = (samplers.wind_speed)(position);
    (speed > APERTURE_WIND_MINIMUM).then(|| {
        (
            AudioEventKind::WindApertureWhistle,
            side_block,
            (speed / APERTURE_WIND_REFERENCE).min(1.0),
        )
    })
}

fn aperture_block(voxel: IVec3, samplers: &AmbienceSamplers<'_>) -> Option<u32> {
    let solid_block = |offset: IVec3| {
        (samplers.block)((voxel + offset).to_array())
            .filter(|sample| sample.solid)
            .map(|sample| u32::from(sample.block_id))
    };
    let along_x = [solid_block(IVec3::X), solid_block(IVec3::NEG_X)];
    let along_z = [solid_block(IVec3::Z), solid_block(IVec3::NEG_Z)];
    match (along_x, along_z) {
        ([Some(block), Some(_)], [None, None]) | ([None, None], [Some(block), Some(_)]) => {
            Some(block)
        }
        _ => None,
    }
}

fn cell_of(voxel: IVec3) -> [i32; 3] {
    voxel.to_array().map(|axis| axis.div_euclid(CELL_BLOCKS))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAVES: u16 = 4;

    fn run(probe: &mut AmbienceProbe, wind: f32, has_leaves: bool, has_river: bool) {
        for _ in 0..80 {
            probe.advance(
                Vec3::ZERO,
                &AmbienceSamplers {
                    block: &|voxel| {
                        Some(VoxelSample {
                            block_id: if has_leaves && voxel[0] > 0 {
                                LEAVES
                            } else {
                                0
                            },
                            solid: false,
                        })
                    },
                    fluid: &|voxel| FluidSample {
                        fluid_id: u8::from(has_river && voxel[1] < 0),
                        flow_xz: [0.8, 0.0],
                        ..FluidSample::default()
                    },
                    wind_speed: &|_| wind,
                    is_foliage: &|block| block == LEAVES,
                },
            );
        }
    }

    #[test]
    fn audio_ambience_rustles_with_wind_on_the_side_of_the_leaves() {
        let mut probe = AmbienceProbe::default();
        run(&mut probe, 6.0, true, false);
        let emitters: Vec<AmbientEmitter> = probe.active().collect();
        assert!(!emitters.is_empty() && emitters.len() <= EMITTERS_PER_KIND);
        for emitter in &emitters {
            assert_eq!(emitter.key.kind, AudioEventKind::WindFoliageRustle);
            assert_eq!(emitter.target, u32::from(LEAVES));
            assert!(emitter.position.x > 0.0);
        }
        run(&mut probe, 0.0, true, false);
        assert_eq!(probe.active().count(), 0);
    }

    #[test]
    fn audio_ambience_hears_only_moving_water() {
        let mut probe = AmbienceProbe::default();
        run(&mut probe, 0.0, false, true);
        assert!(probe.active().all(
            |emitter| emitter.key.kind == AudioEventKind::FluidFlow && emitter.position.y < 0.0
        ));
        assert!(probe.active().count() > 0);
        run(&mut probe, 0.0, false, false);
        assert_eq!(probe.active().count(), 0);
    }

    #[test]
    fn audio_ambience_gust_fires_once_per_rise() {
        let mut probe = AmbienceProbe::default();
        let fired: Vec<bool> = [1.0, 1.3, 1.4, 1.2, 1.0, 1.3]
            .into_iter()
            .map(|gust| probe.poll_gust(gust, 10.0).is_some())
            .collect();
        assert_eq!(fired, [false, true, false, false, false, true]);
    }
}
