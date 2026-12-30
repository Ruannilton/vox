use std::path::Path;
use std::sync::Arc;

use ash::vk;
use bevy_ecs::prelude::World;
use vox_vpack::atmosphere::{BiomeAtmosphere, BiomeFog};

use crate::biome_lookup::BiomeLookup;
use crate::config::Config;
use crate::ecs::EcsWorld;
use crate::job_system::JobSystem;
use crate::particle_emitters::{EmissionFrame, WorldParticleEmitters};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_biome_map::VoxelBiomeMap;
use crate::voxel_clouds::{VoxelClouds, cloud_layer_state};
use crate::voxel_engine::VoxelEngine;
use crate::voxel_particles::{ParticleFrame, VoxelParticles, emission_rate_scale};
use crate::voxel_types::AtmosphereGlobals;
use crate::voxel_wind::{VoxelWind, WindFrameInput};
use crate::vulkan::GpuContext;
use crate::wind::WindState;
use crate::world_clock::{SkyState, sky_state};

const BLEND_TIME_SECONDS: f32 = 1.0;
const CAVE_ATMOSPHERE_MINIMUM_COVER: i32 = 5;
const TELEPORT_DISTANCE: f32 = 64.0;
const FOG_SUN_GLOW: f32 = 0.35;
const FOG_AMBIENT_SHARE: f32 = 0.6;
const FOG_DIRECT_SHARE: f32 = 0.45;
const MINIMUM_DAYLIGHT: f32 = 0.06;
const REFERENCE_DAY_FRACTION: f32 = 0.5;
const MAXIMUM_EMISSION_SECONDS: f32 = 0.1;
const FOG_BY_HOUR: [(f32, f32); 9] = [
    (0.0, 0.65),
    (0.2, 1.0),
    (0.28, 1.0),
    (0.42, 0.12),
    (0.5, 0.0),
    (0.62, 0.0),
    (0.78, 0.35),
    (0.88, 0.6),
    (1.0, 0.65),
];

pub struct WorldAtmosphere {
    biome_map: VoxelBiomeMap,
    underground_lookup: Option<BiomeLookup>,
    underground_active: bool,
    clouds: VoxelClouds,
    wind: VoxelWind,
    particles: VoxelParticles,
    emitters: WorldParticleEmitters,
    biomes: Arc<[BiomeAtmosphere]>,
    blend: Option<BiomeBlend>,
    last_camera_position: Option<[f32; 3]>,
}

pub struct AtmosphereInput<'a> {
    pub gpu: &'a GpuContext,
    pub config: &'a Config,
    pub assets: &'a VoxelAssets,
    pub voxel_engine: &'a VoxelEngine,
    pub ecs: &'a mut EcsWorld,
    pub command_buffer: vk::CommandBuffer,
    pub frame_slot: u32,
    pub camera_position: [f32; 3],
    pub delta_seconds: f32,
    pub current_time_seconds: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct AtmosphereFrame {
    pub(crate) globals: AtmosphereGlobals,
    pub(crate) cloud_pipeline: Option<vk::Pipeline>,
    pub(crate) particles: Option<ParticleFrame>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BiomeBlend {
    water: [f32; 3],
    sky: [f32; 3],
    fog: BiomeFog,
}

struct ParticleInput<'a> {
    gpu: &'a GpuContext,
    config: &'a Config,
    assets: &'a VoxelAssets,
    voxel_engine: &'a VoxelEngine,
    world: &'a mut World,
    frame_slot: u32,
    camera_position: [f32; 3],
    delta_seconds: f32,
    day_fraction: f32,
}

impl WorldAtmosphere {
    pub fn create(
        gpu: &GpuContext,
        shader_dir: &Path,
        config: &Config,
        assets: &VoxelAssets,
        job_system: Arc<JobSystem>,
    ) -> ash::prelude::VkResult<Self> {
        let one_time_cmd = gpu.frames[0].command_buffer;
        Ok(Self {
            biome_map: VoxelBiomeMap::create(
                gpu,
                config.frames_in_flight,
                assets
                    .can_use_cpu_worldgen_parity
                    .then(|| BiomeLookup::from_assets(assets, None)),
                &assets.biome_atmospheres,
                job_system,
            )?,
            underground_lookup: (assets.can_use_cpu_worldgen_parity
                && !assets.underground_biomes.biomes.is_empty())
            .then(|| BiomeLookup::from_assets(assets, None)),
            underground_active: false,
            clouds: VoxelClouds::create(
                gpu,
                shader_dir,
                one_time_cmd,
                assets.biomes.globals.semente as u32,
                config.render_features.clouds_active(),
            )?,
            wind: VoxelWind::create(gpu, config.frames_in_flight)?,
            particles: VoxelParticles::create(
                gpu,
                shader_dir,
                one_time_cmd,
                config.frames_in_flight,
                &assets.particle_catalog,
                config.render_features.particles,
            )?,
            emitters: WorldParticleEmitters::default(),
            biomes: Arc::clone(&assets.biome_atmospheres),
            blend: None,
            last_camera_position: None,
        })
    }

    pub fn ensure_features(
        &mut self,
        gpu: &GpuContext,
        config: &Config,
    ) -> ash::prelude::VkResult<()> {
        let one_time_cmd = gpu.frames[0].command_buffer;
        self.clouds
            .ensure_map(gpu, one_time_cmd, config.render_features.clouds_active())?;
        self.particles
            .ensure_pool(gpu, one_time_cmd, config.render_features.particles)
    }

    pub fn reset(&mut self) {
        self.underground_active = false;
        self.blend = None;
        self.last_camera_position = None;
        self.wind.reset();
        self.particles.reset();
        self.emitters.reset();
    }

    pub fn apply_scheduler_config(&mut self, config: &vox_config::SimulationSchedulerConfig) {
        self.biome_map.apply_scheduler_config(config);
    }

    pub fn stop_background_jobs(&mut self) {
        self.biome_map.stop();
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        self.particles.destroy(gpu);
        self.wind.destroy(gpu);
        self.clouds.destroy(gpu);
        self.biome_map.destroy(gpu);
    }

    pub fn prepare_frame(&mut self, input: AtmosphereInput<'_>) -> AtmosphereFrame {
        let _zone = vox_tracy::zone_span("atmosphere_prepare");
        let sky = input.ecs.current_sky_state();
        self.forget_after_teleport(input.camera_position);
        self.biome_map.record_updates(
            input.gpu,
            input.command_buffer,
            input.frame_slot,
            input.camera_position,
        );
        let (active_weights, is_underground) = self.active_biome_weights(input.camera_position);
        self.underground_active = is_underground;
        let blend = self.advance_blend(input.delta_seconds, &active_weights);
        let particles = self.prepare_particles(
            ParticleInput {
                gpu: input.gpu,
                config: input.config,
                assets: input.assets,
                voxel_engine: input.voxel_engine,
                world: &mut input.ecs.world,
                frame_slot: input.frame_slot,
                camera_position: input.camera_position,
                delta_seconds: input.delta_seconds,
                day_fraction: sky.day_fraction,
            },
            &active_weights,
        );
        let cloud_state = cloud_layer_state(
            input.config,
            &input.ecs.world_clock(),
            input.ecs.simulation_tick(),
            input.assets.biomes.globals.semente as u32,
        );
        let (wind_velocity, wind_globals_address) = {
            let sampler = input.ecs.world.resource::<WindState>().sampler();
            let address = self.wind.prepare_frame(WindFrameInput {
                gpu: input.gpu,
                command_buffer: input.command_buffer,
                frame_slot: input.frame_slot,
                sampler,
            });
            (sampler.velocity, address)
        };
        let mut globals = atmosphere_globals(
            &sky,
            &blend,
            input.config.render_features.ground_fog,
            is_underground,
        );
        globals.cloud_layer = cloud_state.layer;
        globals.cloud_motion = cloud_state.motion;
        globals.wind_and_time = [
            wind_velocity.x,
            0.0,
            wind_velocity.y,
            input.current_time_seconds,
        ];
        globals.biome_map_window = self.biome_map.window_texel_origin();
        globals.biome_tint_address = self.biome_map.address(input.gpu);
        globals.cloud_map_address = self.clouds.map_address(input.gpu);
        globals.wind_globals_address = wind_globals_address;
        globals.particle_globals_address = particles.map_or(0, |frame| frame.globals_address);

        AtmosphereFrame {
            globals,
            cloud_pipeline: self.clouds.active_pipeline(),
            particles,
        }
    }

    fn forget_after_teleport(&mut self, camera_position: [f32; 3]) {
        let teleported = self.last_camera_position.is_some_and(|previous| {
            (0..3)
                .map(|axis| (camera_position[axis] - previous[axis]).powi(2))
                .sum::<f32>()
                > TELEPORT_DISTANCE * TELEPORT_DISTANCE
        });
        if teleported {
            self.blend = None;
            self.particles.reset();
        }
        self.last_camera_position = Some(camera_position);
    }

    fn active_biome_weights(&mut self, camera_position: [f32; 3]) -> (Vec<(u16, f32)>, bool) {
        if let Some(lookup) = self.underground_lookup.as_mut() {
            let world_x = camera_position[0].floor() as i32;
            let world_y = camera_position[1].floor() as i32;
            let world_z = camera_position[2].floor() as i32;
            if let Some(column) = lookup.column_info(world_x, world_z)
                && world_y <= column.height as i32 - CAVE_ATMOSPHERE_MINIMUM_COVER
                && let Some(underground_biome) =
                    lookup.cave_biome_at_column(column, [world_x, world_y, world_z])
            {
                return (vec![(underground_biome as u16, 1.0)], true);
            }
        }
        (self.biome_map.weights().to_vec(), false)
    }

    fn advance_blend(&mut self, delta_seconds: f32, weights: &[(u16, f32)]) -> BiomeBlend {
        let target = BiomeBlend::from_weights(&self.biomes, weights);
        let blend = match self.blend {
            Some(current) => {
                current.towards(&target, 1.0 - (-delta_seconds.max(0.0) / BLEND_TIME_SECONDS).exp())
            }
            None => target,
        };
        self.blend = (!weights.is_empty()).then_some(blend);
        blend
    }

    fn prepare_particles(
        &mut self,
        input: ParticleInput<'_>,
        weights: &[(u16, f32)],
    ) -> Option<ParticleFrame> {
        if !self.particles.is_active() {
            return None;
        }
        let rate_scale = emission_rate_scale(input.config.render_features.particles);
        let densities = ambient_densities(&self.biomes, weights, input.day_fraction);
        let spawns = self.emitters.collect(
            input.world,
            input.voxel_engine.mirror(),
            input.assets,
            &EmissionFrame {
                camera_position: input.camera_position,
                day_fraction: input.day_fraction,
                delta_seconds: input.delta_seconds.clamp(0.0, MAXIMUM_EMISSION_SECONDS),
                rate_scale,
            },
        );
        self.particles.prepare_frame(
            input.gpu,
            input.frame_slot,
            input.delta_seconds,
            &densities,
            &spawns,
        )
    }
}

impl BiomeBlend {
    fn neutral() -> Self {
        let neutral = BiomeAtmosphere::neutral(0.0);
        Self {
            water: neutral.water,
            sky: neutral.sky,
            fog: neutral.fog,
        }
    }

    fn from_weights(biomes: &[BiomeAtmosphere], weights: &[(u16, f32)]) -> Self {
        let known: Vec<(&BiomeAtmosphere, f32)> = weights
            .iter()
            .filter_map(|(biome_index, weight)| {
                biomes
                    .get(usize::from(*biome_index))
                    .map(|biome| (biome, *weight))
            })
            .collect();
        let total: f32 = known.iter().map(|(_, weight)| weight).sum();
        if total <= 0.0 {
            return Self::neutral();
        }
        let average = |value: &dyn Fn(&BiomeAtmosphere) -> f32| {
            known
                .iter()
                .map(|(biome, weight)| value(biome) * weight)
                .sum::<f32>()
                / total
        };
        let density = average(&|biome| biome.fog.density);
        let by_density = |value: &dyn Fn(&BiomeAtmosphere) -> f32| {
            if density > 0.0 {
                average(&|biome| value(biome) * biome.fog.density) / density
            } else {
                average(value)
            }
        };
        Self {
            water: std::array::from_fn(|channel| average(&|biome| biome.water[channel])),
            sky: std::array::from_fn(|channel| average(&|biome| biome.sky[channel])),
            fog: BiomeFog {
                color: std::array::from_fn(|channel| by_density(&|biome| biome.fog.color[channel])),
                density,
                base: by_density(&|biome| biome.fog.base),
                height: by_density(&|biome| biome.fog.height),
            },
        }
    }

    fn towards(&self, target: &Self, amount: f32) -> Self {
        let mix = |first: f32, second: f32| first + (second - first) * amount;
        let mix_color = |first: [f32; 3], second: [f32; 3]| {
            std::array::from_fn(|channel| mix(first[channel], second[channel]))
        };
        Self {
            water: mix_color(self.water, target.water),
            sky: mix_color(self.sky, target.sky),
            fog: BiomeFog {
                color: mix_color(self.fog.color, target.fog.color),
                density: mix(self.fog.density, target.fog.density),
                base: mix(self.fog.base, target.fog.base),
                height: mix(self.fog.height, target.fog.height),
            },
        }
    }
}

fn with_fourth([first, second, third]: [f32; 3], fourth: f32) -> [f32; 4] {
    [first, second, third, fourth]
}

fn atmosphere_globals(
    sky: &SkyState,
    blend: &BiomeBlend,
    ground_fog: bool,
    is_underground: bool,
) -> AtmosphereGlobals {
    let light_level = scene_light(sky);
    let reference_level = scene_light(&sky_state(REFERENCE_DAY_FRACTION, 0));
    let daylight =
        (luminance(light_level) / luminance(reference_level)).clamp(MINIMUM_DAYLIGHT, 1.0);
    let density = if ground_fog {
        let hour_factor = if is_underground {
            1.0
        } else {
            fog_strength_at_hour(sky.day_fraction)
        };
        blend.fog.density * hour_factor
    } else {
        0.0
    };
    AtmosphereGlobals {
        sky_tint: with_fourth(blend.sky, 0.0),
        fog_color_density: with_fourth(multiply(blend.fog.color, light_level), density),
        fog_height_params: [blend.fog.base, blend.fog.height, FOG_SUN_GLOW, 0.0],
        water_tint: with_fourth(blend.water, daylight),
        ..AtmosphereGlobals::default()
    }
}

fn ambient_densities(
    biomes: &[BiomeAtmosphere],
    weights: &[(u16, f32)],
    day_fraction: f32,
) -> Vec<(u32, f32)> {
    let mut densities: Vec<(u32, f32)> = Vec::new();
    for (biome_index, weight) in weights {
        let Some(biome) = biomes.get(usize::from(*biome_index)) else {
            continue;
        };
        for emitter in &biome.particles {
            let density = emitter.density * weight;
            if density <= 0.0 || !emitter.is_active(day_fraction) {
                continue;
            }
            match densities
                .iter_mut()
                .find(|(effect, _)| *effect == emitter.effect)
            {
                Some((_, accumulated)) => *accumulated += density,
                None => densities.push((emitter.effect, density)),
            }
        }
    }
    densities.sort_by(|first, second| second.1.total_cmp(&first.1));
    densities
}

fn fog_strength_at_hour(day_fraction: f32) -> f32 {
    let hour = day_fraction.rem_euclid(1.0);
    FOG_BY_HOUR
        .windows(2)
        .find(|keys| hour <= keys[1].0)
        .map_or(FOG_BY_HOUR[0].1, |keys| {
            let (start, start_strength) = keys[0];
            let (end, end_strength) = keys[1];
            start_strength + (end_strength - start_strength) * smoothstep(start, end, hour)
        })
}

fn scene_light(sky: &SkyState) -> [f32; 3] {
    std::array::from_fn(|channel| {
        (sky.sky_zenith[channel] + sky.sky_horizon[channel]) * FOG_AMBIENT_SHARE
            + sky.primary_light_color[channel] * FOG_DIRECT_SHARE
    })
}

fn luminance([red, green, blue]: [f32; 3]) -> f32 {
    red * 0.2126 + green * 0.7152 + blue * 0.0722
}

fn multiply(first: [f32; 3], second: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|channel| first[channel] * second[channel])
}

fn smoothstep(start: f32, end: f32, value: f32) -> f32 {
    let amount = ((value - start) / (end - start)).clamp(0.0, 1.0);
    amount * amount * (3.0 - 2.0 * amount)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_vpack::particles::{DayRange, ParticleEmitter};

    fn foggy_biome(density: f32, base: f32) -> BiomeAtmosphere {
        let mut biome = BiomeAtmosphere::neutral(base);
        biome.fog.density = density;
        biome
    }

    #[test]
    fn atmospheric_fog_is_absent_at_noon_and_dense_at_dawn() {
        assert_eq!(fog_strength_at_hour(0.55), 0.0);
        assert!(fog_strength_at_hour(0.25) > 0.99);
        assert!((fog_strength_at_hour(0.0) - fog_strength_at_hour(0.99999)).abs() < 1e-3);
        let mut previous = fog_strength_at_hour(0.0);
        for step in 1..=2000 {
            let strength = fog_strength_at_hour(step as f32 / 2000.0);
            assert!((strength - previous).abs() < 0.02);
            previous = strength;
        }
    }

    #[test]
    fn atmospheric_fog_blends_between_biomes_without_a_step() {
        let biomes = [foggy_biome(0.0, 170.0), foggy_biome(0.04, 130.0)];
        let mut blend = BiomeBlend::from_weights(&biomes, &[(0, 1.0)]);
        let target = BiomeBlend::from_weights(&biomes, &[(0, 0.5), (1, 0.5)]);
        assert!((target.fog.density - 0.02).abs() < 1e-6);
        assert!((target.fog.base - 130.0).abs() < 1e-3);
        for _ in 0..600 {
            let next = blend.towards(&target, 1.0 - (-1.0f32 / 60.0).exp());
            assert!((next.fog.density - blend.fog.density).abs() < 0.001);
            blend = next;
        }
        assert!((blend.fog.density - target.fog.density).abs() < 1e-4);
    }

    #[test]
    fn atmospheric_fog_option_and_neutral_biome_leave_density_at_zero() {
        let sky = sky_state(0.25, 0);
        let foggy = BiomeBlend::from_weights(&[foggy_biome(0.05, 100.0)], &[(0, 1.0)]);
        assert!(atmosphere_globals(&sky, &foggy, true, false).fog_color_density[3] > 0.0);
        assert_eq!(
            atmosphere_globals(&sky, &foggy, false, false).fog_color_density[3],
            0.0
        );
        let neutral = BiomeBlend::from_weights(&[], &[]);
        assert_eq!(
            atmosphere_globals(&sky, &neutral, true, false).fog_color_density[3],
            0.0
        );
    }

    #[test]
    fn underground_fog_remains_active_at_noon() {
        let noon = sky_state(0.5, 0);
        let foggy = BiomeBlend::from_weights(&[foggy_biome(0.04, 60.0)], &[(0, 1.0)]);
        assert_eq!(
            atmosphere_globals(&noon, &foggy, true, false).fog_color_density[3],
            0.0
        );
        assert!(atmosphere_globals(&noon, &foggy, true, true).fog_color_density[3] > 0.0);
    }

    #[test]
    fn atmosphere_daylight_is_full_at_the_reference_hour() {
        let reference = sky_state(REFERENCE_DAY_FRACTION, 0);
        let day = atmosphere_globals(&reference, &BiomeBlend::neutral(), true, false);
        let night = atmosphere_globals(&sky_state(0.0, 0), &BiomeBlend::neutral(), true, false);
        assert!((day.water_tint[3] - 1.0).abs() < 0.02);
        assert!(night.water_tint[3] < 0.3);
    }

    #[test]
    fn particle_emitters_mix_biomes_and_respect_the_hour() {
        let emitter = |effect, density, time_of_day| ParticleEmitter {
            effect,
            density,
            rate: 0.0,
            offset: [0.0; 3],
            area: [1.0; 3],
            time_of_day,
        };
        let mut meadow = BiomeAtmosphere::neutral(0.0);
        meadow.particles = vec![
            emitter(1, 0.2, None),
            emitter(2, 0.4, Some(DayRange { from: 0.8, to: 0.2 })),
        ];
        let mut swamp = BiomeAtmosphere::neutral(0.0);
        swamp.particles = vec![emitter(1, 0.6, None)];
        let biomes = [meadow, swamp];
        let day = ambient_densities(&biomes, &[(0, 0.5), (1, 0.5)], 0.5);
        assert_eq!(day.len(), 1);
        assert!((day[0].1 - 0.4).abs() < 1e-6);
        assert_eq!(ambient_densities(&biomes, &[(0, 1.0)], 0.9).len(), 2);
    }
}
