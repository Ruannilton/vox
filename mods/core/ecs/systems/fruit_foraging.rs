use crate::shared::nature::{block_at, block_id, center_of, distance_squared, send_mob_to, voxel_of};
use vox_mod_sdk::{Commands, EntityId, MessageReader, MessageWriter, MobVitals, Query, RandomMobTickMessage, Res, Time, Transform, voxel};

const HUNGRY: f32 = 0.35;
const MEAL_SATIETY: f32 = 0.45;
const FOOD_SEARCH_RADIUS: i32 = 9;
const EATING_DISTANCE_SQUARED: f32 = 6.5;
const WALK_TICKS: u32 = 180;
const EATEN_FRUIT: [(&str, &str); 9] = [
    ("core:amoreira_com_frutos", "core:amoreira"),
    ("core:mirtilo_com_frutos", "core:mirtilo"),
    ("core:galho_macieira_com_frutos", "core:galho_macieira"),
    ("core:trigo_4", "core:trigo_1"),
    ("core:cenoura_4", "core:cenoura_1"),
    ("core:abobora_4", "core:abobora_1"),
    ("core:repolho_4", "core:repolho_1"),
    ("core:morango_4", "core:morango_1"),
    ("core:ervas_4", "core:ervas_1"),
];

pub(crate) fn fruit_foraging_system(
    mut mobs: Query<'_, (EntityId, &'static Transform, &'static mut MobVitals)>,
    mut commands: Commands,
    reader: MessageReader<RandomMobTickMessage>,
    _writer: MessageWriter<RandomMobTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        let Some((_, transform, vitals)) = mobs.iter_mut().find(|(entity, _, _)| entity.0 == tick.entity_bits) else {
            continue;
        };
        if vitals.hunger < HUNGRY {
            continue;
        }
        let Some(fruit) = voxel::find_nearest_with_tag(voxel_of(transform.position), FOOD_SEARCH_RADIUS, 3, "edible_fruit", 0) else {
            continue;
        };
        if distance_squared(transform.position, center_of(fruit)) > EATING_DISTANCE_SQUARED {
            send_mob_to(&mut commands, tick.entity_bits, center_of(fruit), WALK_TICKS);
            continue;
        }
        if let Some(leftover) = leftover_of(fruit) {
            commands.queue_set_block(fruit, leftover);
            vitals.hunger = (vitals.hunger - MEAL_SATIETY).max(0.0);
        }
    }
}

fn leftover_of(fruit: [i32; 3]) -> Option<u32> {
    let eaten = block_at(fruit)?;
    EATEN_FRUIT.iter().find(|(full, _)| block_id(full) == Some(eaten)).and_then(|(_, leftover)| block_id(leftover))
}
