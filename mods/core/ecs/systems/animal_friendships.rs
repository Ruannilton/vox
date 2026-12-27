use crate::shared::nature::{MobPositions, SeededRandom, mob_position, send_mob_to};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, RandomMobTickMessage, Res, SPATIAL_FILTER_MOB_TAG, Time, fnv1a_64_hash, spatial};

const FRIENDSHIP_CHANCE: f32 = 0.3;
const FRIEND_SEARCH_RADIUS: f32 = 12.0;
const VISIT_TICKS: u32 = 160;
const PERCH_HEIGHT: f32 = 1.5;
const FRIEND_TAGS: [&str; 3] = ["fairy", "spirit", "large_herbivore"];

pub(crate) fn animal_friendships_system(
    mobs: MobPositions,
    mut commands: Commands,
    reader: MessageReader<RandomMobTickMessage>,
    _writer: MessageWriter<RandomMobTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        if !SeededRandom::new(tick.rng_seed).chance(FRIENDSHIP_CHANCE) {
            continue;
        }
        let Some(position) = mob_position(&mobs, tick.entity_bits) else {
            continue;
        };
        let friend = FRIEND_TAGS.iter().find_map(|tag| spatial::find_nearest_entity(position, FRIEND_SEARCH_RADIUS, SPATIAL_FILTER_MOB_TAG, fnv1a_64_hash(tag.as_bytes())));
        if let Some(friend) = friend.filter(|friend| friend.entity_bits != tick.entity_bits) {
            let [x, y, z] = friend.position;
            send_mob_to(&mut commands, tick.entity_bits, [x, y + PERCH_HEIGHT, z], VISIT_TICKS);
        }
    }
}
