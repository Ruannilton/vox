use std::f32::consts::TAU;

use bevy_ecs::prelude::Resource;

pub const WORLD_CLOCK_TICKS_PER_SECOND: u64 = 60;
pub const DEFAULT_DAY_LENGTH_TICKS: u64 = 20 * 60 * WORLD_CLOCK_TICKS_PER_SECOND;
pub const DEFAULT_START_DAY_FRACTION: f32 = 0.375;
pub const REPLAY_FIXED_DAY_FRACTION: f32 = 0.42;

const SOLAR_TILT_RADIANS: f32 = 22.0 * (std::f32::consts::PI / 180.0);
const MOON_CYCLE_DAYS: u64 = 8;

const NIGHT_ZENITH_COLOR: [f32; 3] = [0.022, 0.036, 0.085];
const TWILIGHT_ZENITH_COLOR: [f32; 3] = [0.11, 0.16, 0.34];
const DAY_ZENITH_COLOR: [f32; 3] = [0.18, 0.42, 0.86];

const NIGHT_HORIZON_COLOR: [f32; 3] = [0.055, 0.085, 0.155];
const TWILIGHT_HORIZON_COLOR: [f32; 3] = [0.78, 0.38, 0.24];
const DAY_HORIZON_COLOR: [f32; 3] = [0.46, 0.62, 0.82];

const SUN_HORIZON_COLOR: [f32; 3] = [1.0, 0.52, 0.24];
const SUN_HIGH_COLOR: [f32; 3] = [1.0, 0.98, 0.92];
const MOON_LIGHT_COLOR: [f32; 3] = [0.16, 0.23, 0.38];

const SKY_GLOW_COLOR: [f32; 3] = [1.0, 0.46, 0.18];
const NIGHT_GROUND_COLOR: [f32; 3] = [0.025, 0.035, 0.065];
const DAY_GROUND_COLOR: [f32; 3] = [0.18, 0.22, 0.24];

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DayPhase {
    Night = 0,
    Dawn = 1,
    Day = 2,
    Dusk = 3,
}

#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct WorldClock {
    pub day_length_ticks: u64,
    pub offset_ticks: i64,
    pub fixed_fraction: Option<f32>,
    pub last_phase: Option<DayPhase>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyState {
    pub primary_light_direction: [f32; 3],
    pub primary_light_color: [f32; 3],
    pub sun_direction: [f32; 3],
    pub moon_direction: [f32; 3],
    pub sky_zenith: [f32; 3],
    pub sky_horizon: [f32; 3],
    pub sky_glow_color: [f32; 3],
    pub sky_glow_strength: f32,
    pub ambient_ground: [f32; 3],
    pub exposure: f32,
    pub star_intensity: f32,
    pub moon_phase: f32,
    pub moon_illumination: f32,
    pub sun_elevation: f32,
    pub day_fraction: f32,
}

impl DayPhase {
    pub fn from_fraction(day_fraction: f32) -> Self {
        let normalized = normalize_day_fraction(day_fraction);
        if (0.20..0.30).contains(&normalized) {
            Self::Dawn
        } else if (0.30..0.70).contains(&normalized) {
            Self::Day
        } else if (0.70..0.80).contains(&normalized) {
            Self::Dusk
        } else {
            Self::Night
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Night => "night",
            Self::Dawn => "dawn",
            Self::Day => "day",
            Self::Dusk => "dusk",
        }
    }
}

impl Default for WorldClock {
    fn default() -> Self {
        let day_length_ticks = DEFAULT_DAY_LENGTH_TICKS;
        Self {
            day_length_ticks,
            offset_ticks: ticks_for_fraction(DEFAULT_START_DAY_FRACTION, day_length_ticks) as i64,
            fixed_fraction: None,
            last_phase: Some(DayPhase::from_fraction(DEFAULT_START_DAY_FRACTION)),
        }
    }
}

impl WorldClock {
    pub fn from_settings(
        day_length_minutes: u32,
        fixed_time: Option<f32>,
        cli_time_of_day: Option<f32>,
        is_replay: bool,
    ) -> Self {
        let day_length_ticks =
            (u64::from(day_length_minutes.max(1)) * 60 * WORLD_CLOCK_TICKS_PER_SECOND).max(60);
        let (fixed_fraction, start_fraction) = if let Some(cli_fraction) = cli_time_of_day {
            let normalized = normalize_day_fraction(cli_fraction);
            let fixed = if is_replay || fixed_time.is_some() {
                Some(normalized)
            } else {
                None
            };
            (fixed, normalized)
        } else if is_replay {
            (Some(REPLAY_FIXED_DAY_FRACTION), REPLAY_FIXED_DAY_FRACTION)
        } else if let Some(config_fixed) = fixed_time {
            let normalized = normalize_day_fraction(config_fixed);
            (Some(normalized), normalized)
        } else {
            (None, DEFAULT_START_DAY_FRACTION)
        };
        let mut clock = Self {
            day_length_ticks,
            offset_ticks: ticks_for_fraction(start_fraction, day_length_ticks) as i64,
            fixed_fraction,
            last_phase: None,
        };
        clock.last_phase = Some(clock.day_phase(0));
        clock
    }

    pub fn total_ticks(&self, simulation_tick: u64) -> u64 {
        (simulation_tick as i128 + self.offset_ticks as i128).max(0) as u64
    }

    pub fn day_fraction(&self, simulation_tick: u64) -> f32 {
        if let Some(fixed) = self.fixed_fraction {
            return normalize_day_fraction(fixed);
        }
        let ticks = self.total_ticks(simulation_tick) % self.day_length_ticks.max(1);
        (ticks as f64 / self.day_length_ticks.max(1) as f64) as f32
    }

    pub fn day_index(&self, simulation_tick: u64) -> u64 {
        let length = self.day_length_ticks.max(1);
        if self.fixed_fraction.is_some() {
            return self.offset_ticks.max(0) as u64 / length;
        }
        self.total_ticks(simulation_tick) / length
    }

    pub fn day_phase(&self, simulation_tick: u64) -> DayPhase {
        DayPhase::from_fraction(self.day_fraction(simulation_tick))
    }

    pub fn saved_time_ticks(&self, simulation_tick: u64) -> u64 {
        if let Some(fixed) = self.fixed_fraction {
            let length = self.day_length_ticks.max(1);
            let day = self.day_index(simulation_tick);
            return day.saturating_mul(length)
                + ticks_for_fraction(normalize_day_fraction(fixed), length);
        }
        self.total_ticks(simulation_tick)
    }

    pub fn set_time_ticks(&mut self, simulation_tick: u64, target_total_ticks: u64) {
        self.offset_ticks = target_total_ticks as i64 - simulation_tick as i64;
        self.last_phase = Some(self.day_phase(simulation_tick));
    }

    pub fn set_day_fraction(&mut self, simulation_tick: u64, day_fraction: f32) {
        let length = self.day_length_ticks.max(1);
        if let Some(fixed) = self.fixed_fraction.as_mut() {
            *fixed = normalize_day_fraction(day_fraction);
        }
        let day = self.day_index(simulation_tick);
        self.set_time_ticks(
            simulation_tick,
            day.saturating_mul(length) + ticks_for_fraction(day_fraction, length),
        );
    }

    pub fn restore_saved_time(
        &mut self,
        simulation_tick: u64,
        saved_ticks: Option<u64>,
        saved_day_length_ticks: Option<u64>,
    ) {
        let current_length = self.day_length_ticks.max(1);
        let target_total_ticks = match saved_ticks {
            Some(ticks) => {
                let source_length = saved_day_length_ticks.unwrap_or(current_length).max(1);
                if source_length == current_length {
                    ticks
                } else {
                    let day = ticks / source_length;
                    let fraction = (ticks % source_length) as f64 / source_length as f64;
                    day.saturating_mul(current_length)
                        + ((fraction * current_length as f64).round() as u64)
                            .min(current_length - 1)
                }
            }
            None => ticks_for_fraction(DEFAULT_START_DAY_FRACTION, current_length),
        };
        if let Some(fixed) = self.fixed_fraction.as_mut() {
            let fraction =
                (target_total_ticks % current_length) as f64 / current_length as f64;
            *fixed = normalize_day_fraction(fraction as f32);
        }
        self.set_time_ticks(simulation_tick, target_total_ticks);
    }

    pub fn poll_phase_change(&mut self, simulation_tick: u64) -> Option<(DayPhase, DayPhase)> {
        let current = self.day_phase(simulation_tick);
        let previous = self.last_phase;
        self.last_phase = Some(current);
        match previous {
            Some(prev) if prev != current => Some((prev, current)),
            _ => None,
        }
    }

    pub fn sky_state(&self, simulation_tick: u64) -> SkyState {
        sky_state(
            self.day_fraction(simulation_tick),
            self.day_index(simulation_tick),
        )
    }
}

pub fn normalize_day_fraction(day_fraction: f32) -> f32 {
    if !day_fraction.is_finite() {
        return DEFAULT_START_DAY_FRACTION;
    }
    let wrapped = day_fraction.rem_euclid(1.0);
    if wrapped >= 1.0 { 0.0 } else { wrapped }
}

pub fn sky_state(day_fraction: f32, day_index: u64) -> SkyState {
    let fraction = normalize_day_fraction(day_fraction);
    let sun_angle = (fraction - 0.25) * TAU;
    let cos_tilt = SOLAR_TILT_RADIANS.cos();
    let sin_tilt = SOLAR_TILT_RADIANS.sin();
    let sun_sin = sun_angle.sin();
    let sun_direction = normalize_vec3([sun_angle.cos(), sun_sin * cos_tilt, sun_sin * sin_tilt]);
    let moon_direction = [-sun_direction[0], -sun_direction[1], -sun_direction[2]];

    let sun_elevation = sun_direction[1];
    let moon_elevation = moon_direction[1];

    let moon_phase = (day_index % MOON_CYCLE_DAYS) as f32 / (MOON_CYCLE_DAYS as f32);
    let moon_illumination = 0.5 + 0.5 * (moon_phase * TAU).cos();
    let moon_phase_brightness = lerp_f32(0.55, 1.0, moon_illumination);

    let sun_intensity = smoothstep(0.02, 0.24, sun_elevation);
    let moon_intensity = smoothstep(0.02, 0.24, moon_elevation);
    let (primary_light_direction, primary_light_color) = if sun_elevation >= 0.0 {
        let direction = clamp_light_direction_above_horizon(sun_direction, 0.04);
        let high_factor = smoothstep(0.04, 0.45, sun_elevation);
        let color = lerp_vec3(SUN_HORIZON_COLOR, SUN_HIGH_COLOR, high_factor);
        (direction, scale_vec3(color, sun_intensity))
    } else {
        let direction = clamp_light_direction_above_horizon(moon_direction, 0.04);
        (
            direction,
            scale_vec3(MOON_LIGHT_COLOR, moon_intensity * moon_phase_brightness),
        )
    };

    let day_weight = smoothstep(-0.08, 0.30, sun_elevation);
    let twilight_weight = (1.0 - smoothstep(0.0, 0.26, sun_elevation.abs()))
        * smoothstep(-0.24, -0.02, sun_elevation);
    let night_weight = smoothstep(0.04, -0.18, sun_elevation);

    let base_zenith = lerp_vec3(NIGHT_ZENITH_COLOR, DAY_ZENITH_COLOR, day_weight);
    let sky_zenith = lerp_vec3(base_zenith, TWILIGHT_ZENITH_COLOR, twilight_weight * 0.65);

    let base_horizon = lerp_vec3(NIGHT_HORIZON_COLOR, DAY_HORIZON_COLOR, day_weight);
    let sky_horizon = lerp_vec3(
        base_horizon,
        TWILIGHT_HORIZON_COLOR,
        twilight_weight * 0.85,
    );

    let sky_glow_strength = twilight_weight * 0.75;
    let ambient_ground = lerp_vec3(NIGHT_GROUND_COLOR, DAY_GROUND_COLOR, day_weight);
    let star_intensity = smoothstep(-0.02, -0.18, sun_elevation);
    let exposure = lerp_f32(1.0, 1.35, night_weight);

    SkyState {
        primary_light_direction,
        primary_light_color,
        sun_direction,
        moon_direction,
        sky_zenith,
        sky_horizon,
        sky_glow_color: SKY_GLOW_COLOR,
        sky_glow_strength,
        ambient_ground,
        exposure,
        star_intensity,
        moon_phase,
        moon_illumination,
        sun_elevation,
        day_fraction: fraction,
    }
}

fn ticks_for_fraction(day_fraction: f32, day_length_ticks: u64) -> u64 {
    let length = day_length_ticks.max(1);
    let fraction = normalize_day_fraction(day_fraction) as f64;
    ((fraction * length as f64).round() as u64).min(length - 1)
}

fn clamp_light_direction_above_horizon(direction: [f32; 3], min_y: f32) -> [f32; 3] {
    normalize_vec3([direction[0], direction[1].max(min_y), direction[2]])
}

fn normalize_vec3(vector: [f32; 3]) -> [f32; 3] {
    let length_squared =
        vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2];
    if length_squared <= 1e-12 {
        return [0.0, 1.0, 0.0];
    }
    let inv_length = length_squared.sqrt().recip();
    [
        vector[0] * inv_length,
        vector[1] * inv_length,
        vector[2] * inv_length,
    ]
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_vec3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        lerp_f32(a[0], b[0], t),
        lerp_f32(a[1], b[1], t),
        lerp_f32(a[2], b[2], t),
    ]
}

fn scale_vec3(vector: [f32; 3], scale: f32) -> [f32; 3] {
    [vector[0] * scale, vector[1] * scale, vector[2] * scale]
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = edge1 - edge0;
    if denom.abs() <= 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: [f32; 3]) -> f32 {
        0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2]
    }

    fn dot_vec3(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    #[test]
    fn world_clock_fraction_rollover_and_fixed_time() {
        let mut clock = WorldClock::from_settings(20, None, Some(0.95), false);
        assert!((clock.day_fraction(0) - 0.95).abs() < 1e-4);
        assert_eq!(clock.day_index(0), 0);
        let rollover_tick = (clock.day_length_ticks as f64 * 0.10).round() as u64;
        assert_eq!(clock.day_index(rollover_tick), 1);
        assert!((clock.day_fraction(rollover_tick) - 0.05).abs() < 1e-3);

        let fixed = WorldClock::from_settings(20, Some(0.5), None, false);
        assert!((fixed.day_fraction(0) - 0.5).abs() < 1e-5);
        assert!((fixed.day_fraction(50_000) - 0.5).abs() < 1e-5);

        let replay = WorldClock::from_settings(20, None, None, true);
        assert_eq!(replay.fixed_fraction, Some(REPLAY_FIXED_DAY_FRACTION));
        assert!((replay.day_fraction(99_999) - REPLAY_FIXED_DAY_FRACTION).abs() < 1e-5);

        let cli_override = WorldClock::from_settings(20, Some(0.25), Some(0.75), false);
        assert_eq!(cli_override.fixed_fraction, Some(0.75));
        assert!((cli_override.day_fraction(12_345) - 0.75).abs() < 1e-5);

        assert_eq!(
            clock.poll_phase_change(0),
            None
        );
        assert_eq!(
            clock.poll_phase_change(rollover_tick),
            None
        );
        let dawn_tick = (clock.day_length_ticks as f64 * 0.30).round() as u64;
        assert_eq!(
            clock.poll_phase_change(dawn_tick),
            Some((DayPhase::Night, DayPhase::Dawn))
        );
    }

    #[test]
    fn world_clock_hour_can_be_chosen_without_changing_the_day() {
        let mut clock = WorldClock::from_settings(20, None, Some(0.9), false);
        let tick = clock.day_length_ticks;
        clock.set_day_fraction(tick, 0.25);
        assert_eq!(clock.day_index(tick), 1);
        assert!((clock.day_fraction(tick) - 0.25).abs() < 1e-4);

        let mut fixed = WorldClock::from_settings(20, Some(0.5), None, false);
        fixed.set_day_fraction(500, 0.75);
        assert_eq!(fixed.fixed_fraction, Some(0.75));
    }

    #[test]
    fn sky_state_transitions_smoothly_without_shadow_jumps() {
        let steps = 1440usize;
        let mut previous = sky_state(0.0, 0);
        let mut min_horizon_lum = f32::MAX;
        let mut min_zenith_lum = f32::MAX;

        for step in 1..=steps {
            let fraction = (step % steps) as f32 / (steps as f32);
            let current = sky_state(fraction, 0);
            min_horizon_lum = min_horizon_lum.min(luminance(current.sky_horizon));
            min_zenith_lum = min_zenith_lum.min(luminance(current.sky_zenith));

            if dot_vec3(current.primary_light_direction, previous.primary_light_direction) < 0.99 {
                assert_eq!(
                    luminance(current.primary_light_color),
                    0.0,
                    "shadow jump at step {step}"
                );
                assert_eq!(
                    luminance(previous.primary_light_color),
                    0.0,
                    "shadow jump at step {step}"
                );
            }
            assert!(
                (luminance(current.primary_light_color) - luminance(previous.primary_light_color))
                    .abs()
                    < 0.05
            );
            previous = current;
        }

        assert!(min_horizon_lum >= 0.05);
        assert!(min_zenith_lum >= 0.025);
        let replay_sky = sky_state(REPLAY_FIXED_DAY_FRACTION, 0);
        let legacy_sun = normalize_vec3([0.5016, 0.8025, 0.3010]);
        assert!(dot_vec3(replay_sky.primary_light_direction, legacy_sun) > 0.99);
    }
}
