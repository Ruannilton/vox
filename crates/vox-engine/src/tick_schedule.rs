use bevy_ecs::prelude::{IntoScheduleConfigs, Res, Resource, Schedule, SystemSet};

use crate::ecs::ECS_FIXED_DELTA_TIME;

pub(crate) const TICKS_PER_SECOND: f32 = 60.0;

pub const TICK_PERIOD_EVERY_TICK: u64 = 1;
pub const TICK_PERIOD_FAST: u64 = 3;
pub const TICK_PERIOD_MEDIUM: u64 = 10;
pub const TICK_PERIOD_SLOW: u64 = 30;
pub const TICK_PERIOD_VERY_SLOW: u64 = 60;

pub const TICK_PHASE_FAST: u64 = 1;
pub const TICK_PHASE_MEDIUM: u64 = 2;
pub const TICK_PHASE_SLOW: u64 = 0;
pub const TICK_PHASE_VERY_SLOW: u64 = 15;

#[derive(Resource, Clone, Copy, Debug)]
pub struct SimulationClock {
    pub tick: u64,
    pub fixed_delta_seconds: f32,
}

impl Default for SimulationClock {
    fn default() -> Self {
        Self {
            tick: 0,
            fixed_delta_seconds: ECS_FIXED_DELTA_TIME,
        }
    }
}

impl SimulationClock {
    pub fn advance_tick(&mut self) {
        self.tick = self.tick.saturating_add(1);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FixedTickSet {
    EveryTick,
    Fast,
    Medium,
    Slow,
    VerySlow,
}

pub fn on_tick_interval(period: u64, phase: u64) -> impl FnMut(Res<SimulationClock>) -> bool {
    let clamped_period = period.max(1);
    let normalized_phase = phase % clamped_period;
    move |clock: Res<SimulationClock>| {
        clock.tick > 0 && (clock.tick % clamped_period) == normalized_phase
    }
}

pub(crate) fn period_elapsed_since_last_run(tick: u64, period: u64, run_interval: u64) -> bool {
    tick > 0 && tick % period.max(1) < run_interval
}

pub fn configure_fixed_tick_sets(schedule: &mut Schedule) {
    schedule.configure_sets(
        (
            FixedTickSet::EveryTick,
            FixedTickSet::Fast.run_if(on_tick_interval(TICK_PERIOD_FAST, TICK_PHASE_FAST)),
            FixedTickSet::Medium.run_if(on_tick_interval(TICK_PERIOD_MEDIUM, TICK_PHASE_MEDIUM)),
            FixedTickSet::Slow.run_if(on_tick_interval(TICK_PERIOD_SLOW, TICK_PHASE_SLOW)),
            FixedTickSet::VerySlow
                .run_if(on_tick_interval(TICK_PERIOD_VERY_SLOW, TICK_PHASE_VERY_SLOW)),
        )
            .chain(),
    );
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::{ResMut, World};

    use super::*;

    #[derive(Resource, Default)]
    struct TickCounts {
        every: u32,
        fast: u32,
        medium: u32,
        slow: u32,
        very_slow: u32,
        custom: u32,
    }

    #[test]
    fn fixed_tick_sets_and_custom_interval_fire_at_exact_rates() {
        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        world.insert_resource(TickCounts::default());

        let mut schedule = Schedule::default();
        configure_fixed_tick_sets(&mut schedule);
        schedule.add_systems(
            (|mut counts: ResMut<TickCounts>| counts.every += 1).in_set(FixedTickSet::EveryTick),
        );
        schedule.add_systems(
            (|mut counts: ResMut<TickCounts>| counts.fast += 1).in_set(FixedTickSet::Fast),
        );
        schedule.add_systems(
            (|mut counts: ResMut<TickCounts>| counts.medium += 1).in_set(FixedTickSet::Medium),
        );
        schedule.add_systems(
            (|mut counts: ResMut<TickCounts>| counts.slow += 1).in_set(FixedTickSet::Slow),
        );
        schedule.add_systems(
            (|mut counts: ResMut<TickCounts>| counts.very_slow += 1).in_set(FixedTickSet::VerySlow),
        );
        schedule.add_systems(
            (|mut counts: ResMut<TickCounts>| counts.custom += 1).run_if(on_tick_interval(7, 3)),
        );

        for _ in 0..120 {
            world.resource_mut::<SimulationClock>().advance_tick();
            schedule.run(&mut world);
        }

        let counts = world.resource::<TickCounts>();
        assert_eq!(counts.every, 120);
        assert_eq!(counts.fast, 40);
        assert_eq!(counts.medium, 12);
        assert_eq!(counts.slow, 4);
        assert_eq!(counts.very_slow, 2);
        assert_eq!(counts.custom, 17);
    }
}
