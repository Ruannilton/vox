use std::collections::HashMap;

use bevy_ecs::prelude::{Res, Resource};
use vox_config::SimulationSchedulerConfig;

use crate::tick_schedule::SimulationClock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScheduledSystem {
    WindField = 0,
    Fluids = 1,
    FluidAudit = 2,
    BiomeMap = 3,
    PhysicsColliders = 4,
    Hydrology = 5,
    LargeAreas = 6,
    ChunkTickers = 7,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemScheduleRule {
    pub period_ticks: u64,
    pub phase_ticks: u64,
    pub budget: u32,
    pub enabled: bool,
}

#[derive(Resource, Clone, Debug)]
pub struct SimulationScheduler {
    config: SimulationSchedulerConfig,
    rules: [SystemScheduleRule; ScheduledSystem::COUNT],
    custom_rules: HashMap<u64, SystemScheduleRule>,
}

impl ScheduledSystem {
    pub const COUNT: usize = 8;
}

impl Default for SimulationScheduler {
    fn default() -> Self {
        Self::from_config(&SimulationSchedulerConfig::default())
    }
}

impl SimulationScheduler {
    pub fn from_config(config: &SimulationSchedulerConfig) -> Self {
        Self {
            config: config.clone(),
            rules: build_rules(config),
            custom_rules: HashMap::new(),
        }
    }

    pub fn apply_config(&mut self, config: &SimulationSchedulerConfig) {
        self.config = config.clone();
        self.rules = build_rules(config);
    }

    pub fn config(&self) -> &SimulationSchedulerConfig {
        &self.config
    }

    pub fn rule(&self, system: ScheduledSystem) -> SystemScheduleRule {
        self.rules[system as usize]
    }

    pub fn is_due(&self, system: ScheduledSystem, tick: u64) -> bool {
        rule_is_due(self.rule(system), tick)
    }

    pub fn period_ticks(&self, system: ScheduledSystem) -> u64 {
        self.rule(system).period_ticks.max(1)
    }

    pub fn budget(&self, system: ScheduledSystem) -> usize {
        self.rule(system).budget.max(1) as usize
    }

    pub fn register_custom(&mut self, system_id: u64, mut rule: SystemScheduleRule) {
        rule.period_ticks = rule.period_ticks.max(1);
        self.custom_rules.insert(system_id, rule);
    }

    pub fn is_custom_due(&self, system_id: u64, tick: u64) -> bool {
        self.custom_rules
            .get(&system_id)
            .copied()
            .is_some_and(|rule| rule_is_due(rule, tick))
    }
}

pub(crate) fn on_scheduled_system(
    system: ScheduledSystem,
) -> impl FnMut(Res<SimulationClock>, Res<SimulationScheduler>) -> bool {
    move |clock: Res<SimulationClock>, scheduler: Res<SimulationScheduler>| {
        scheduler.is_due(system, clock.tick)
    }
}

fn build_rules(config: &SimulationSchedulerConfig) -> [SystemScheduleRule; ScheduledSystem::COUNT] {
    [
        SystemScheduleRule {
            period_ticks: u64::from(config.wind_interval_ticks.max(1)),
            phase_ticks: ScheduledSystem::WindField as u64,
            budget: config.wind_pages_per_tick.max(1),
            enabled: true,
        },
        SystemScheduleRule {
            period_ticks: u64::from(config.fluid_interval_ticks.max(1)),
            phase_ticks: ScheduledSystem::Fluids as u64,
            budget: config.fluid_substeps_per_tick.max(1),
            enabled: true,
        },
        SystemScheduleRule {
            period_ticks: u64::from(config.fluid_audit_interval_ticks.max(1)),
            phase_ticks: ScheduledSystem::FluidAudit as u64,
            budget: 1,
            enabled: true,
        },
        SystemScheduleRule {
            period_ticks: u64::from(config.biome_map_interval_ticks.max(1)),
            phase_ticks: ScheduledSystem::BiomeMap as u64,
            budget: config.biome_tiles_per_step.max(1),
            enabled: true,
        },
        SystemScheduleRule {
            period_ticks: u64::from(config.collider_interval_ticks.max(1)),
            phase_ticks: ScheduledSystem::PhysicsColliders as u64,
            budget: config.collider_dispatch_budget.max(1),
            enabled: true,
        },
        SystemScheduleRule {
            period_ticks: u64::from(config.hydrology_interval_ticks.max(1)),
            phase_ticks: ScheduledSystem::Hydrology as u64,
            budget: config.hydrology_settlement_rows_per_band.max(4),
            enabled: true,
        },
        SystemScheduleRule {
            period_ticks: u64::from(config.large_areas_interval_ticks.max(1)),
            phase_ticks: ScheduledSystem::LargeAreas as u64,
            budget: 1,
            enabled: true,
        },
        SystemScheduleRule {
            period_ticks: u64::from(config.chunk_ticker_interval_ticks.max(1)),
            phase_ticks: ScheduledSystem::ChunkTickers as u64,
            budget: 1,
            enabled: true,
        },
    ]
}

fn rule_is_due(rule: SystemScheduleRule, tick: u64) -> bool {
    if !rule.enabled || tick == 0 {
        return false;
    }
    let period = rule.period_ticks.max(1);
    if period == 1 {
        return true;
    }
    tick % period == rule.phase_ticks % period
}

#[cfg(test)]
mod tests {
    use vox_config::SchedulerPreset;

    use super::*;

    #[test]
    fn apply_config_updates_periods_and_budgets_live() {
        let mut scheduler = SimulationScheduler::default();
        assert_eq!(scheduler.period_ticks(ScheduledSystem::Fluids), 3);
        assert_eq!(scheduler.budget(ScheduledSystem::WindField), 8);

        let performance = SimulationSchedulerConfig::for_preset(SchedulerPreset::Performance);
        scheduler.apply_config(&performance);
        assert_eq!(scheduler.period_ticks(ScheduledSystem::Fluids), 6);
        assert_eq!(scheduler.budget(ScheduledSystem::Fluids), 2);
        assert_eq!(scheduler.period_ticks(ScheduledSystem::WindField), 60);
        assert_eq!(scheduler.budget(ScheduledSystem::PhysicsColliders), 2);
    }

    #[test]
    fn staggering_separates_systems_with_same_period() {
        let config = SimulationSchedulerConfig {
            wind_interval_ticks: 4,
            fluid_interval_ticks: 4,
            biome_map_interval_ticks: 4,
            collider_interval_ticks: 4,
            ..SimulationSchedulerConfig::default()
        };
        let scheduler = SimulationScheduler::from_config(&config);
        let due_wind: Vec<u64> = (1..=8)
            .filter(|&tick| scheduler.is_due(ScheduledSystem::WindField, tick))
            .collect();
        let due_fluids: Vec<u64> = (1..=8)
            .filter(|&tick| scheduler.is_due(ScheduledSystem::Fluids, tick))
            .collect();
        let due_biome: Vec<u64> = (1..=8)
            .filter(|&tick| scheduler.is_due(ScheduledSystem::BiomeMap, tick))
            .collect();
        let due_collider: Vec<u64> = (1..=8)
            .filter(|&tick| scheduler.is_due(ScheduledSystem::PhysicsColliders, tick))
            .collect();

        assert_eq!(due_wind, vec![4, 8]);
        assert_eq!(due_fluids, vec![1, 5]);
        assert_eq!(due_biome, vec![3, 7]);
        assert_eq!(due_collider, vec![4, 8]);
    }

    #[test]
    fn custom_rules_support_future_systems() {
        let mut scheduler = SimulationScheduler::default();
        let system_id = 42;
        assert!(!scheduler.is_custom_due(system_id, 5));
        scheduler.register_custom(
            system_id,
            SystemScheduleRule {
                period_ticks: 5,
                phase_ticks: 2,
                budget: 3,
                enabled: true,
            },
        );
        let ticks: Vec<u64> = (0..=12)
            .filter(|&tick| scheduler.is_custom_due(system_id, tick))
            .collect();
        assert_eq!(ticks, vec![2, 7, 12]);
    }
}
