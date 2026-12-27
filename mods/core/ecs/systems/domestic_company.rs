use crate::shared::nature::{MobPositions, SeededRandom, distance_squared, mob_position, nearest_player, send_mob_to};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, RandomMobTickMessage, Res, Time};

const FOLLOW_CHANCE: f32 = 0.35;
const NOTICE_RADIUS: f32 = 9.0;
const CLOSE_ENOUGH_SQUARED: f32 = 6.0;
const FOLLOW_TICKS: u32 = 140;

pub(crate) fn domestic_company_system(
    mobs: MobPositions,
    mut commands: Commands,
    reader: MessageReader<RandomMobTickMessage>,
    _writer: MessageWriter<RandomMobTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        if !SeededRandom::new(tick.rng_seed).chance(FOLLOW_CHANCE) {
            continue;
        }
        let Some(position) = mob_position(&mobs, tick.entity_bits) else {
            continue;
        };
        if let Some(player) = nearest_player(position, NOTICE_RADIUS).filter(|&player| distance_squared(player, position) > CLOSE_ENOUGH_SQUARED) {
            send_mob_to(&mut commands, tick.entity_bits, player, FOLLOW_TICKS);
        }
    }
}
