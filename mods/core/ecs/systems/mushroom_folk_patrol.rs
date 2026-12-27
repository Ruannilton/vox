use crate::shared::nature::{MobPositions, distance_squared, mob_position, nearest_player, send_mob_to};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, RandomMobTickMessage, Res, Time, particles, spatial, voxel};

const GUARDED_RADIUS: f32 = 5.0;
const MUSHROOM_SEARCH_RADIUS: i32 = 5;
const PUSH_DISTANCE_SQUARED: f32 = 4.0;
const PUSH_IMPULSE: f32 = 3.0;
const APPROACH_TICKS: u32 = 80;

pub(crate) fn mushroom_folk_patrol_system(
    mobs: MobPositions,
    mut commands: Commands,
    reader: MessageReader<RandomMobTickMessage>,
    _writer: MessageWriter<RandomMobTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        let Some(position) = mob_position(&mobs, tick.entity_bits) else {
            continue;
        };
        let Some(player) = nearest_player(position, GUARDED_RADIUS) else {
            continue;
        };
        if voxel::find_nearest_with_tag(player.map(|axis| axis.floor() as i32), MUSHROOM_SEARCH_RADIUS, 2, "mushroom", 0).is_none() {
            continue;
        }
        send_mob_to(&mut commands, tick.entity_bits, player, APPROACH_TICKS);
        particles::emit("esporos", position, [0.0, 0.2, 0.0], 10);
        if distance_squared(position, player) < PUSH_DISTANCE_SQUARED {
            spatial::apply_radial_impulse(position, 2.0, PUSH_IMPULSE, 0.0);
        }
    }
}
