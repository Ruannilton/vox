use crate::shared::nature::{center_of, nearest_player, send_mob_to};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, Query, Res, SPATIAL_FILTER_MOB_TAG, StructureVoxelBrokenMessage, Time, fnv1a_64_hash, particles, spatial, voxel};

const GUARD_RADIUS: f32 = 24.0;
const CHASE_TICKS: u32 = 400;
const GUARDIAN_AGE_SECONDS: f32 = 359_820.0;
const GUARDIAN_SPECIES: &str = "core:golem_de_musgo";

pub(crate) fn sacred_guardian_system(
    _query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<StructureVoxelBrokenMessage>,
    _writer: MessageWriter<StructureVoxelBrokenMessage>,
    _time: Res<Time>,
) {
    for message in reader.iter() {
        let broken = message.0;
        let shrine = center_of([broken.anchor_x, broken.anchor_y + 2, broken.anchor_z]);
        let guardian = spatial::find_nearest_entity(shrine, GUARD_RADIUS, SPATIAL_FILTER_MOB_TAG, fnv1a_64_hash(b"ruin_keeper"));
        match (guardian, nearest_player(shrine, GUARD_RADIUS)) {
            (Some(guardian), Some(intruder)) => send_mob_to(&mut commands, guardian.entity_bits, intruder, CHASE_TICKS),
            (None, _) => {
                let ground = voxel::get_surface_y(broken.anchor_x + 3, broken.anchor_z + 3, broken.anchor_y + 6).unwrap_or(broken.anchor_y);
                let entrance = [broken.anchor_x as f32 + 3.5, ground as f32 + 1.95, broken.anchor_z as f32 + 3.5];
                commands.spawn_mob(GUARDIAN_SPECIES, entrance, 0.0, GUARDIAN_AGE_SECONDS);
                particles::emit("esporos", entrance, [0.0, 0.2, 0.0], 30);
                return;
            }
            _ => {}
        }
    }
}
