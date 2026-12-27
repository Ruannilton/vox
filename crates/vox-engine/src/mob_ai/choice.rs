use crate::mob::{
    MOB_ACTION_ATTACK, MOB_ACTION_CHASE, MOB_ACTION_DRINK, MOB_ACTION_FLEE, MOB_ACTION_FOLLOW,
    MOB_ACTION_GRAZE, MOB_ACTION_IDLE, MOB_ACTION_SHELTER, MOB_ACTION_SLEEP, MOB_ACTION_WANDER,
};
use crate::mob_lifecycle::MOB_ACTION_COUNT;

const HUNT_MIN_HUNGER: f32 = 0.35;
const DRINK_MIN_THIRST: f32 = 0.4;
const EXHAUSTED_SLEEPINESS: f32 = 0.95;
const FOLLOW_MOTHER_SCORE: f32 = 0.95;
const FOLLOW_MOTHER_DISTANCE: f32 = 4.0;
const HERD_CLOSE_FRACTION: f32 = 0.4;
const ACTION_PRIORITY: [u8; 10] = [
    MOB_ACTION_FLEE,
    MOB_ACTION_ATTACK,
    MOB_ACTION_CHASE,
    MOB_ACTION_SHELTER,
    MOB_ACTION_SLEEP,
    MOB_ACTION_DRINK,
    MOB_ACTION_GRAZE,
    MOB_ACTION_FOLLOW,
    MOB_ACTION_WANDER,
    MOB_ACTION_IDLE,
];

#[derive(Clone, Copy, Debug)]
pub(crate) struct ChoiceInputs {
    pub(crate) hunger: f32,
    pub(crate) fear: f32,
    pub(crate) energy: f32,
    pub(crate) active_action: u8,
    pub(crate) hysteresis: f32,
    pub(crate) can_graze: bool,
    pub(crate) prey_distance: Option<f32>,
    pub(crate) attack_reach: f32,
    pub(crate) thirst: Option<f32>,
    pub(crate) sleepiness: Option<f32>,
    pub(crate) is_sleep_time: bool,
    pub(crate) home_distance: Option<f32>,
    pub(crate) home_radius: f32,
    pub(crate) mother_distance: Option<f32>,
    pub(crate) herd_distance: Option<f32>,
    pub(crate) herd_radius: f32,
    pub(crate) herd_cohesion: f32,
    pub(crate) loneliness: f32,
    pub(crate) blocked_actions: [bool; MOB_ACTION_COUNT],
}

impl Default for ChoiceInputs {
    fn default() -> Self {
        Self {
            hunger: 0.0,
            fear: 0.0,
            energy: 1.0,
            active_action: MOB_ACTION_IDLE,
            hysteresis: 0.0,
            can_graze: true,
            prey_distance: None,
            attack_reach: 0.0,
            thirst: None,
            sleepiness: None,
            is_sleep_time: false,
            home_distance: None,
            home_radius: 0.0,
            mother_distance: None,
            herd_distance: None,
            herd_radius: 1.0,
            herd_cohesion: 0.0,
            loneliness: 0.0,
            blocked_actions: [false; MOB_ACTION_COUNT],
        }
    }
}

pub(crate) fn choose_action(inputs: &ChoiceInputs) -> u8 {
    let mut best_action = MOB_ACTION_IDLE;
    let mut best_score = f32::NEG_INFINITY;
    for action in ACTION_PRIORITY {
        if inputs.blocked_actions[action as usize] {
            continue;
        }
        let Some(score) = action_score(action, inputs) else {
            continue;
        };
        let score = if is_continuation(inputs.active_action, action) {
            score + inputs.hysteresis
        } else {
            score
        };
        if score > best_score {
            best_score = score;
            best_action = action;
        }
    }
    best_action
}

fn is_continuation(active_action: u8, candidate: u8) -> bool {
    let is_hunting = |action| matches!(action, MOB_ACTION_CHASE | MOB_ACTION_ATTACK);
    active_action == candidate || (is_hunting(active_action) && is_hunting(candidate))
}

fn action_score(action: u8, inputs: &ChoiceInputs) -> Option<f32> {
    let hunt_score = inputs
        .prey_distance
        .filter(|_| inputs.hunger >= HUNT_MIN_HUNGER)
        .map(|distance| (distance, inputs.hunger * 1.25 + 0.15));
    let sleep_score = inputs.sleepiness.and_then(|sleepiness| {
        (inputs.is_sleep_time || sleepiness >= EXHAUSTED_SLEEPINESS)
            .then_some(0.9 + sleepiness * 0.3)
    });
    match action {
        MOB_ACTION_IDLE => Some(0.25),
        MOB_ACTION_WANDER => Some(0.30 + inputs.energy * 0.15),
        MOB_ACTION_GRAZE => inputs.can_graze.then_some(inputs.hunger * 1.1),
        MOB_ACTION_FLEE => Some(if inputs.fear >= 0.35 {
            1.2 + inputs.fear
        } else {
            0.0
        }),
        MOB_ACTION_CHASE => hunt_score.map(|(_, score)| score),
        MOB_ACTION_ATTACK => hunt_score
            .filter(|(distance, _)| *distance <= inputs.attack_reach)
            .map(|(_, score)| score + 0.2),
        MOB_ACTION_DRINK => inputs
            .thirst
            .filter(|thirst| *thirst >= DRINK_MIN_THIRST)
            .map(|thirst| thirst * 1.15),
        MOB_ACTION_SLEEP => sleep_score,
        MOB_ACTION_SHELTER => sleep_score
            .filter(|_| {
                inputs
                    .home_distance
                    .is_some_and(|distance| distance > inputs.home_radius)
            })
            .map(|score| score + 0.1),
        MOB_ACTION_FOLLOW => follow_score(inputs),
        _ => None,
    }
}

fn follow_score(inputs: &ChoiceInputs) -> Option<f32> {
    if let Some(mother_distance) = inputs.mother_distance {
        return (mother_distance > FOLLOW_MOTHER_DISTANCE).then_some(FOLLOW_MOTHER_SCORE);
    }
    let herd_distance = inputs.herd_distance?;
    let close_distance = inputs.herd_radius * HERD_CLOSE_FRACTION;
    if herd_distance <= close_distance {
        return None;
    }
    let remoteness = ((herd_distance - close_distance) / inputs.herd_radius.max(1.0)).min(1.0);
    Some(0.35 + inputs.herd_cohesion * (0.2 + 0.4 * remoteness) + inputs.loneliness * 0.3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hysteresis_keeps_grazing_and_flee_overrides_it() {
        let mut inputs = ChoiceInputs {
            hunger: 0.45,
            energy: 0.5,
            active_action: MOB_ACTION_GRAZE,
            hysteresis: 0.28,
            ..Default::default()
        };
        assert_eq!(choose_action(&inputs), MOB_ACTION_GRAZE);
        inputs.fear = 0.7;
        assert_eq!(choose_action(&inputs), MOB_ACTION_FLEE);
    }

    #[test]
    fn hungry_predator_chases_then_attacks_in_reach() {
        let mut inputs = ChoiceInputs {
            hunger: 0.6,
            can_graze: false,
            prey_distance: Some(8.0),
            attack_reach: 1.6,
            hysteresis: 0.28,
            ..Default::default()
        };
        assert_eq!(choose_action(&inputs), MOB_ACTION_CHASE);
        inputs.active_action = MOB_ACTION_CHASE;
        inputs.prey_distance = Some(1.2);
        assert_eq!(choose_action(&inputs), MOB_ACTION_ATTACK);
        inputs.hunger = 0.1;
        assert_eq!(choose_action(&inputs), MOB_ACTION_WANDER);
    }

    #[test]
    fn sleepy_mob_returns_home_before_sleeping() {
        let mut inputs = ChoiceInputs {
            sleepiness: Some(0.5),
            is_sleep_time: true,
            home_distance: Some(20.0),
            home_radius: 4.0,
            ..Default::default()
        };
        assert_eq!(choose_action(&inputs), MOB_ACTION_SHELTER);
        inputs.home_distance = Some(2.0);
        assert_eq!(choose_action(&inputs), MOB_ACTION_SLEEP);
        inputs.home_distance = Some(20.0);
        inputs.blocked_actions[MOB_ACTION_SHELTER as usize] = true;
        assert_eq!(choose_action(&inputs), MOB_ACTION_SLEEP);
    }

    #[test]
    fn baby_follows_distant_mother_and_herd_member_regroups() {
        let baby = ChoiceInputs {
            mother_distance: Some(9.0),
            ..Default::default()
        };
        assert_eq!(choose_action(&baby), MOB_ACTION_FOLLOW);
        let member = ChoiceInputs {
            herd_distance: Some(13.0),
            herd_radius: 14.0,
            herd_cohesion: 0.6,
            energy: 0.5,
            ..Default::default()
        };
        assert_eq!(choose_action(&member), MOB_ACTION_FOLLOW);
        let grouped = ChoiceInputs {
            herd_distance: Some(3.0),
            ..member
        };
        assert_eq!(choose_action(&grouped), MOB_ACTION_WANDER);
    }
}
