use std::f32::consts::TAU;

use bevy_ecs::prelude::Resource;

use crate::config::{Config, DAY_LENGTH_MINUTES_DEFAULT};
use crate::tick_schedule::TICKS_PER_SECOND;
use crate::voxel_types::{
    LIGHT_SKY_HORIZON, LIGHT_SKY_ZENITH, LIGHT_SUN_COLOR, LIGHT_SUN_DIRECTION,
};

pub const NEW_WORLD_DAY_FRACTION: f64 = 0.375;
pub const MOON_PHASE_COUNT: u64 = 8;
const SECONDS_PER_MINUTE: f64 = 60.0;
const SUNRISE_FRACTION: f32 = 0.25;
const SUN_FULL_ELEVATION: f32 = 0.12;
const SUN_WHITE_ELEVATION: f32 = 0.45;
const DAYLIGHT_START_ELEVATION: f32 = -0.18;
const DAYLIGHT_FULL_ELEVATION: f32 = 0.25;
const TWILIGHT_WIDTH: f32 = 0.22;
const STARS_VISIBLE_ELEVATION: f32 = -0.22;
const STARS_HIDDEN_ELEVATION: f32 = -0.02;
const MOON_NEW_PHASE_LIGHT: f32 = 0.45;
const TWILIGHT_AMBIENT_SHARE: f32 = 0.25;
const SUN_LOW_COLOR: [f32; 3] = [1.0, 0.52, 0.22];
const MOON_COLOR: [f32; 3] = [0.17, 0.22, 0.36];
const NIGHT_AMBIENT_ZENITH: [f32; 3] = [0.08, 0.11, 0.21];
const NIGHT_AMBIENT_HORIZON: [f32; 3] = [0.05, 0.06, 0.1];
const DAY_VISIBLE_ZENITH: [f32; 3] = [0.03, 0.2, 0.82];
const DAY_VISIBLE_HORIZON: [f32; 3] = [0.34, 0.58, 0.95];
const NIGHT_VISIBLE_ZENITH: [f32; 3] = [0.006, 0.01, 0.034];
const NIGHT_VISIBLE_HORIZON: [f32; 3] = [0.022, 0.034, 0.075];
const TWILIGHT_VISIBLE_ZENITH: [f32; 3] = [0.09, 0.13, 0.4];
const TWILIGHT_VISIBLE_HORIZON: [f32; 3] = [0.95, 0.42, 0.2];

#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct WorldClock {
    tick: u64,
    day_length_ticks: f64,
    offset_days: f64,
    fixed_fraction: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyState {
    pub day_fraction: f32,
    pub main_light_direction: [f32; 3],
    pub main_light_color: [f32; 3],
    pub ambient_zenith: [f32; 3],
    pub ambient_horizon: [f32; 3],
    pub visible_zenith: [f32; 3],
    pub visible_horizon: [f32; 3],
    pub sun_direction: [f32; 3],
    pub sun_elevation: f32,
    pub star_intensity: f32,
    pub moon_phase: f32,
    pub twilight: f32,
}

impl Default for WorldClock {
    fn default() -> Self {
        Self {
            tick: 0,
            day_length_ticks: day_length_ticks(DAY_LENGTH_MINUTES_DEFAULT),
            offset_days: NEW_WORLD_DAY_FRACTION,
            fixed_fraction: None,
        }
    }
}

impl WorldClock {
    pub fn configure(&mut self, config: &Config, time_of_day: Option<f32>, replaying: bool) {
        let elapsed_days = self.elapsed_days();
        self.day_length_ticks = day_length_ticks(config.day_length_minutes);
        self.restore_elapsed_days(elapsed_days);
        self.fixed_fraction = match time_of_day {
            Some(_) => None,
            None if replaying => Some(reference_day_fraction()),
            None => config.fixed_time,
        };
        if let Some(fraction) = time_of_day {
            self.set_day_fraction(fraction);
        }
    }

    pub fn set_day_fraction(&mut self, day_fraction: f32) {
        if self.is_fixed() {
            self.fixed_fraction = Some(day_fraction);
        } else {
            let whole_days = self.elapsed_days().floor();
            self.restore_elapsed_days(whole_days + f64::from(day_fraction));
        }
    }

    pub fn synchronize(&mut self, tick: u64) {
        self.tick = tick;
    }

    pub fn restore_elapsed_days(&mut self, elapsed_days: f64) {
        self.offset_days = elapsed_days - self.tick as f64 / self.day_length_ticks;
    }

    pub fn elapsed_days(&self) -> f64 {
        (self.tick as f64 / self.day_length_ticks + self.offset_days).max(0.0)
    }

    pub fn day_fraction(&self) -> f32 {
        self.fixed_fraction
            .map_or_else(|| self.elapsed_days().fract() as f32, f32::fract)
    }

    pub fn elapsed_seconds(&self) -> f64 {
        self.elapsed_days() * self.day_length_ticks / f64::from(TICKS_PER_SECOND)
    }

    pub fn day_index(&self) -> u64 {
        self.elapsed_days() as u64
    }

    pub fn is_fixed(&self) -> bool {
        self.fixed_fraction.is_some()
    }
}

pub fn sky_state(day_fraction: f32, day_index: u64) -> SkyState {
    let sun_direction = sun_direction_at(day_fraction);
    let sun_elevation = sun_direction[1];
    let daylight = smoothstep(
        DAYLIGHT_START_ELEVATION,
        DAYLIGHT_FULL_ELEVATION,
        sun_elevation,
    );
    let twilight = twilight_amount(sun_elevation);
    let moon_phase = (day_index % MOON_PHASE_COUNT) as f32 / MOON_PHASE_COUNT as f32;
    let moon_fullness = 0.5 + 0.5 * (moon_phase * TAU).cos();

    let (main_light_direction, main_light_color) = if sun_elevation >= 0.0 {
        let intensity = smoothstep(0.0, SUN_FULL_ELEVATION, sun_elevation);
        let warmth = smoothstep(0.0, SUN_WHITE_ELEVATION, sun_elevation);
        let color = mix(SUN_LOW_COLOR, rgb(LIGHT_SUN_COLOR), warmth);
        (sun_direction, scale(color, intensity))
    } else {
        let intensity = smoothstep(0.0, SUN_FULL_ELEVATION, -sun_elevation)
            * (MOON_NEW_PHASE_LIGHT + (1.0 - MOON_NEW_PHASE_LIGHT) * moon_fullness);
        (scale(sun_direction, -1.0), scale(MOON_COLOR, intensity))
    };

    let ambient_twilight = twilight * TWILIGHT_AMBIENT_SHARE;
    SkyState {
        day_fraction,
        main_light_direction,
        main_light_color,
        ambient_zenith: mix(NIGHT_AMBIENT_ZENITH, rgb(LIGHT_SKY_ZENITH), daylight),
        ambient_horizon: mix(
            mix(NIGHT_AMBIENT_HORIZON, rgb(LIGHT_SKY_HORIZON), daylight),
            TWILIGHT_VISIBLE_HORIZON,
            ambient_twilight,
        ),
        visible_zenith: mix(
            mix(NIGHT_VISIBLE_ZENITH, DAY_VISIBLE_ZENITH, daylight),
            TWILIGHT_VISIBLE_ZENITH,
            twilight * 0.6,
        ),
        visible_horizon: mix(
            mix(NIGHT_VISIBLE_HORIZON, DAY_VISIBLE_HORIZON, daylight),
            TWILIGHT_VISIBLE_HORIZON,
            twilight * 0.8,
        ),
        sun_direction,
        sun_elevation,
        star_intensity: 1.0
            - smoothstep(
                STARS_VISIBLE_ELEVATION,
                STARS_HIDDEN_ELEVATION,
                sun_elevation,
            ),
        moon_phase,
        twilight,
    }
}

pub fn reference_day_fraction() -> f32 {
    let [x, y, z, _] = LIGHT_SUN_DIRECTION;
    SUNRISE_FRACTION + (y * y + z * z).sqrt().atan2(x) / TAU
}

pub fn is_inside_day_range(day_fraction: f32, from: f32, to: f32) -> bool {
    if from <= to {
        (from..=to).contains(&day_fraction)
    } else {
        day_fraction >= from || day_fraction <= to
    }
}

fn day_length_ticks(minutes: u32) -> f64 {
    f64::from(minutes.max(1)) * SECONDS_PER_MINUTE * f64::from(TICKS_PER_SECOND)
}

fn sun_direction_at(day_fraction: f32) -> [f32; 3] {
    let angle = (day_fraction - SUNRISE_FRACTION) * TAU;
    let [_, reference_y, reference_z, _] = LIGHT_SUN_DIRECTION;
    let reference_height = (reference_y * reference_y + reference_z * reference_z).sqrt();
    [
        angle.cos(),
        angle.sin() * reference_y / reference_height,
        angle.sin() * reference_z / reference_height,
    ]
}

fn twilight_amount(sun_elevation: f32) -> f32 {
    let distance = (sun_elevation - 0.03) / TWILIGHT_WIDTH;
    (1.0 - distance * distance).max(0.0).powi(2)
}

fn smoothstep(start: f32, end: f32, value: f32) -> f32 {
    let amount = ((value - start) / (end - start)).clamp(0.0, 1.0);
    amount * amount * (3.0 - 2.0 * amount)
}

fn mix(first: [f32; 3], second: [f32; 3], amount: f32) -> [f32; 3] {
    std::array::from_fn(|channel| first[channel] + (second[channel] - first[channel]) * amount)
}

fn scale(color: [f32; 3], factor: f32) -> [f32; 3] {
    color.map(|channel| channel * factor)
}

fn rgb(color: [f32; 4]) -> [f32; 3] {
    [color[0], color[1], color[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY_TICKS: u64 = 20 * 60 * 60;

    #[test]
    fn world_clock_advances_with_ticks_and_turns_the_day() {
        let mut clock = WorldClock::default();
        assert!((clock.day_fraction() - 0.375).abs() < 1e-6);
        assert_eq!(clock.day_index(), 0);
        clock.synchronize(DAY_TICKS / 8);
        assert!((clock.day_fraction() - 0.5).abs() < 1e-6);
        clock.synchronize(DAY_TICKS);
        assert!((clock.day_fraction() - 0.375).abs() < 1e-6);
        assert_eq!(clock.day_index(), 1);
    }

    #[test]
    fn world_clock_keeps_the_hour_when_restored_with_another_day_length() {
        let mut clock = WorldClock::default();
        clock.synchronize(12_345);
        clock.restore_elapsed_days(3.9);
        assert!((clock.day_fraction() - 0.9).abs() < 1e-5);
        assert_eq!(clock.day_index(), 3);
        let config = Config {
            day_length_minutes: 60,
            ..Config::default()
        };
        clock.configure(&config, None, false);
        assert!((clock.day_fraction() - 0.9).abs() < 1e-5);
    }

    #[test]
    fn world_clock_fixed_hour_ignores_ticks() {
        let mut clock = WorldClock::default();
        let config = Config {
            fixed_time: Some(0.5),
            ..Config::default()
        };
        clock.configure(&config, None, false);
        clock.synchronize(DAY_TICKS / 3);
        assert_eq!(clock.day_fraction(), 0.5);
        clock.configure(&config, Some(0.75), true);
        assert!((clock.day_fraction() - 0.75).abs() < 1e-5);
    }

    #[test]
    fn sky_state_at_the_reference_hour_matches_the_previous_light() {
        let sky = sky_state(reference_day_fraction(), 0);
        for axis in 0..3 {
            assert!((sky.main_light_direction[axis] - LIGHT_SUN_DIRECTION[axis]).abs() < 0.01);
            assert!((sky.main_light_color[axis] - LIGHT_SUN_COLOR[axis]).abs() < 1e-4);
            assert!((sky.ambient_zenith[axis] - LIGHT_SKY_ZENITH[axis]).abs() < 1e-4);
            assert!((sky.ambient_horizon[axis] - LIGHT_SKY_HORIZON[axis]).abs() < 1e-4);
        }
    }

    #[test]
    fn sky_state_changes_smoothly_and_never_goes_black() {
        const STEPS: u32 = 4_000;
        let mut previous = sky_state(0.0, 0);
        for step in 1..=STEPS {
            let current = sky_state((step as f32 / STEPS as f32).fract(), 0);
            for channel in 0..3 {
                let light_step =
                    (current.main_light_color[channel] - previous.main_light_color[channel]).abs();
                assert!(light_step < 0.02, "salto de luz no passo {step}");
            }
            let turn: f32 = (0..3)
                .map(|axis| {
                    current.main_light_direction[axis] * previous.main_light_direction[axis]
                })
                .sum();
            let intensity: f32 = current.main_light_color.iter().sum();
            assert!(turn > 0.99 || intensity < 0.01, "sombra saltou no passo {step}");
            assert!(current.ambient_zenith.iter().sum::<f32>() > 0.3);
            previous = current;
        }
    }

    #[test]
    fn day_ranges_can_cross_midnight() {
        assert!(is_inside_day_range(0.9, 0.75, 0.25));
        assert!(is_inside_day_range(0.1, 0.75, 0.25));
        assert!(!is_inside_day_range(0.5, 0.75, 0.25));
        assert!(is_inside_day_range(0.5, 0.25, 0.75));
    }
}
