use vox_vpack::mob_spawn_rules::TimeOfDayRange;

use crate::mob::{MOB_ACTION_SLEEP, MOB_STAGE_EXECUTING, MobBrainState, MobVitals};
use crate::mob_components::MobNeeds;

const SLEEP_RECOVERY_PER_SECOND: f32 = 0.05;
const SLEEP_ENERGY_PER_SECOND: f32 = 0.05;
const COMPANY_RECOVERY_PER_SECOND: f32 = 0.2;

pub(crate) fn update_needs(
    needs: &mut MobNeeds,
    vitals: &mut MobVitals,
    brain: &MobBrainState,
    has_company: bool,
    is_swimming: bool,
    delta_seconds: f32,
) {
    if needs.needs_flags & vox_mod_abi::NEEDS_FLAG_THIRST != 0 {
        needs.thirst = if is_swimming {
            0.0
        } else {
            (needs.thirst + needs.thirst_per_second * delta_seconds).clamp(0.0, 1.0)
        };
    }
    if needs.needs_flags & vox_mod_abi::NEEDS_FLAG_SLEEP != 0 {
        let is_sleeping = brain.active_action == MOB_ACTION_SLEEP
            && brain.sub_stage == MOB_STAGE_EXECUTING;
        let change = if is_sleeping {
            vitals.energy =
                (vitals.energy + SLEEP_ENERGY_PER_SECOND * delta_seconds).clamp(0.0, 1.0);
            -SLEEP_RECOVERY_PER_SECOND
        } else {
            needs.sleepiness_per_second
        };
        needs.sleepiness = (needs.sleepiness + change * delta_seconds).clamp(0.0, 1.0);
    }
    if needs.needs_flags & vox_mod_abi::NEEDS_FLAG_COMPANY != 0 {
        let change = if has_company {
            -COMPANY_RECOVERY_PER_SECOND
        } else {
            needs.loneliness_per_second
        };
        needs.loneliness = (needs.loneliness + change * delta_seconds).clamp(0.0, 1.0);
    }
}

pub(crate) fn is_sleep_time(needs: &MobNeeds, day_fraction: f32) -> bool {
    needs.needs_flags & vox_mod_abi::NEEDS_FLAG_SLEEP != 0
        && TimeOfDayRange {
            from: needs.sleep_start_day_fraction,
            to: needs.sleep_end_day_fraction,
        }
        .contains(day_fraction)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_grow_over_time_and_recover_with_their_action() {
        let mut needs = MobNeeds {
            needs_flags: vox_mod_abi::NEEDS_FLAG_THIRST
                | vox_mod_abi::NEEDS_FLAG_SLEEP
                | vox_mod_abi::NEEDS_FLAG_COMPANY,
            sleepiness: 0.5,
            ..Default::default()
        };
        let mut vitals = MobVitals {
            energy: 0.5,
            ..Default::default()
        };
        let mut brain = MobBrainState::default();
        update_needs(&mut needs, &mut vitals, &brain, false, false, 10.0);
        assert!(needs.thirst > 0.0 && needs.sleepiness > 0.5 && needs.loneliness > 0.0);

        brain.active_action = MOB_ACTION_SLEEP;
        brain.sub_stage = MOB_STAGE_EXECUTING;
        let sleepiness = needs.sleepiness;
        update_needs(&mut needs, &mut vitals, &brain, true, true, 1.0);
        assert_eq!(needs.thirst, 0.0);
        assert!(needs.sleepiness < sleepiness && vitals.energy > 0.5);
    }

    #[test]
    fn sleep_window_crosses_midnight() {
        let needs = MobNeeds::default();
        assert!(is_sleep_time(&needs, 0.95));
        assert!(is_sleep_time(&needs, 0.1));
        assert!(!is_sleep_time(&needs, 0.5));
    }
}
