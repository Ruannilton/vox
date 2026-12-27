use crate::shared::nature::{center_of, nearest_player, send_mob_to};
use vox_mod_sdk::{BlockBrokenMessage, Commands, MessageReader, MessageWriter, Query, Res, SPATIAL_FILTER_MOB_TAG, SpatialEntityHit, Time, fnv1a_64_hash, spatial};

const SWARM_SIZE: u32 = 4;
const ALERT_RADIUS: f32 = 16.0;
const CHASE_TICKS: u32 = 240;
const MAXIMUM_DEFENDERS: usize = 8;

pub(crate) fn hive_defense_system(
    _query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<BlockBrokenMessage>,
    _writer: MessageWriter<BlockBrokenMessage>,
    _time: Res<Time>,
) {
    for message in reader.iter() {
        let hive = center_of([message.0.x, message.0.y, message.0.z]);
        for index in 0..SWARM_SIZE {
            let offset = index as f32 * 0.4 - 0.6;
            commands.spawn_adult_mob("core:abelha", [hive[0] + offset, hive[1] + 0.4, hive[2] - offset], 0.0);
        }
        let Some(intruder) = nearest_player(hive, ALERT_RADIUS) else {
            continue;
        };
        let mut hits = [SpatialEntityHit::default(); MAXIMUM_DEFENDERS];
        let count = spatial::query_entities_in_sphere(hive, ALERT_RADIUS, SPATIAL_FILTER_MOB_TAG, fnv1a_64_hash(b"hive_defender"), &mut hits);
        for defender in &hits[..count.min(MAXIMUM_DEFENDERS)] {
            send_mob_to(&mut commands, defender.entity_bits, [intruder[0], intruder[1] + 1.2, intruder[2]], CHASE_TICKS);
        }
    }
}
