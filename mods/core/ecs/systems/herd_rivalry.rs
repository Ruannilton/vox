use crate::shared::nature::{MobPositions, SeededRandom, mob_position, send_mob_to};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, RandomMobTickMessage, Res, SPATIAL_FILTER_MOB_TAG, SpatialEntityHit, Time, fnv1a_64_hash, spatial};

const DUEL_CHANCE: f32 = 0.12;
const RIVAL_SEARCH_RADIUS: f32 = 9.0;
const DUEL_TICKS: u32 = 90;

pub(crate) fn herd_rivalry_system(
    mobs: MobPositions,
    mut commands: Commands,
    reader: MessageReader<RandomMobTickMessage>,
    _writer: MessageWriter<RandomMobTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        if !SeededRandom::new(tick.rng_seed).chance(DUEL_CHANCE) {
            continue;
        }
        let Some(position) = mob_position(&mobs, tick.entity_bits) else {
            continue;
        };
        let mut hits = [SpatialEntityHit::default(); 4];
        let count = spatial::query_entities_in_sphere(position, RIVAL_SEARCH_RADIUS, SPATIAL_FILTER_MOB_TAG, fnv1a_64_hash(b"rival"), &mut hits);
        if let Some(rival) = hits[..count.min(hits.len())].iter().find(|hit| hit.entity_bits != tick.entity_bits) {
            send_mob_to(&mut commands, tick.entity_bits, rival.position, DUEL_TICKS);
            send_mob_to(&mut commands, rival.entity_bits, position, DUEL_TICKS);
        }
    }
}
