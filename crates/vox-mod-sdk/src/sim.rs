pub fn rng_hash(world_seed: u64, tick: u64, x: i32, y: i32, z: i32, salt: u64) -> u64 {
    let mut state = world_seed ^ tick.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    state ^= (x as u32 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state ^= (y as u32 as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^= (z as u32 as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    state ^= salt.wrapping_mul(0xA076_1D64_78BD_642F);
    state ^= state >> 30;
    state = state.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state ^= state >> 27;
    state = state.wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^ (state >> 31)
}

pub fn next_f32(state: &mut u64) -> f32 {
    let mut value = (*state).max(1);
    value ^= value << 13;
    value ^= value >> 7;
    value ^= value << 17;
    *state = value.max(1);
    ((value >> 40) as f32) * (1.0 / ((1u64 << 24) as f32))
}

pub fn catch_up_steps(last_tick: u64, current_tick: u64, period_ticks: u64) -> u64 {
    if current_tick <= last_tick || period_ticks == 0 {
        return 0;
    }
    (current_tick - last_tick) / period_ticks
}

pub fn catch_up_binomial(trials: u64, probability: f32, state: &mut u64) -> u64 {
    let clamped_probability = probability.clamp(0.0, 1.0) as f64;
    if trials == 0 || clamped_probability <= 0.0 {
        return 0;
    }
    if clamped_probability >= 1.0 {
        return trials;
    }
    if trials <= 64 {
        let mut successes = 0u64;
        for _ in 0..trials {
            if (next_f32(state) as f64) < clamped_probability {
                successes += 1;
            }
        }
        return successes;
    }
    let expected = (trials as f64) * clamped_probability;
    let variance = expected * (1.0 - clamped_probability);
    let std_dev = variance.sqrt();
    let u1 = (next_f32(state) as f64).max(1e-7);
    let u2 = next_f32(state) as f64;
    let z0 = (-2.0 * u1.ln()).sqrt() * (core::f64::consts::TAU * u2).cos();
    let approx = (expected + z0 * std_dev).round().max(0.0);
    approx.min(trials as f64) as u64
}

pub fn mtth_to_probability(
    mean_interval_seconds: f32,
    ticks_per_second: f32,
    period_ticks: u32,
    samples_per_chunk: u32,
    domain_size: u32,
) -> f32 {
    if mean_interval_seconds <= 0.0
        || ticks_per_second <= 0.0
        || period_ticks == 0
        || samples_per_chunk == 0
        || domain_size == 0
    {
        return 0.0;
    }
    let expected_ticks = (mean_interval_seconds as f64) * (ticks_per_second as f64);
    let cycles = expected_ticks / (period_ticks as f64);
    if cycles <= 0.0 {
        return 1.0;
    }
    let sample_hit_rate = (samples_per_chunk as f64) / (domain_size as f64);
    let expected_hits = cycles * sample_hit_rate;
    if expected_hits <= 0.0 {
        return 1.0;
    }
    let probability = 1.0 - (-1.0 / expected_hits).exp();
    probability.clamp(0.0, 1.0) as f32
}

pub fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    if (edge1 - edge0).abs() <= 1e-6 {
        return if value >= edge1 { 1.0 } else { 0.0 };
    }
    let normalized = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    normalized * normalized * (3.0 - 2.0 * normalized)
}

pub fn flicker_wave(time_seconds: f32, frequency_hz: f32, phase_offset: f32) -> f32 {
    let base = frequency_hz.max(0.0) * core::f32::consts::TAU * time_seconds + phase_offset;
    (base.sin() * 0.65 + (base * 2.31 + 1.1).sin() * 0.35).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_is_deterministic_and_bounded() {
        let a = rng_hash(1337, 42, -5, 12, 99, 7);
        let b = rng_hash(1337, 42, -5, 12, 99, 7);
        assert_eq!(a, b);
        assert_ne!(a, rng_hash(1337, 43, -5, 12, 99, 7));

        let mut state = a;
        for _ in 0..128 {
            let value = next_f32(&mut state);
            assert!((0.0..1.0).contains(&value));
        }
    }

    #[test]
    fn mtth_and_catch_up_helpers_behave_correctly() {
        assert_eq!(catch_up_steps(10, 100, 30), 3);
        assert_eq!(catch_up_steps(100, 10, 30), 0);
        assert_eq!(catch_up_steps(0, 100, 0), 0);

        let mut seed = 12345u64;
        assert_eq!(catch_up_binomial(100, 0.0, &mut seed), 0);
        assert_eq!(catch_up_binomial(100, 1.0, &mut seed), 100);
        let sample = catch_up_binomial(1000, 0.25, &mut seed);
        assert!((100..=400).contains(&sample));

        let prob_fast = mtth_to_probability(10.0, 60.0, 1, 3, 32768);
        let prob_slow = mtth_to_probability(120.0, 60.0, 1, 3, 32768);
        assert!(prob_fast > prob_slow);
        assert!(prob_fast > 0.0 && prob_fast <= 1.0);
        assert_eq!(smoothstep(0.0, 1.0, 0.5), 0.5);
        assert!((-1.0..=1.0).contains(&flicker_wave(1.25, 3.0, 0.4)));
    }
}
