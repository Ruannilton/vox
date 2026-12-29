use bevy_ecs::prelude::{Entity, Query, Res, ResMut, Without};
use glam::Vec3;

use crate::ecs::Transform;
use crate::mob::{MOB_ACTION_FLEE, MobBrainState, MobPerception, MobSpeciesId, MobVitals};
use crate::mob_components::MobHerd;
use crate::mob_lifecycle::{MobActionMemory, MobDying, push_mob_message};
use crate::mob_perception::companion_filter;
use crate::spatial_index::SpatialEntityGrid;
use crate::tick_schedule::{SimulationClock, TICKS_PER_SECOND};
use crate::wasm_ecs_runtime::DynamicMessageBus;

const FAST_STEP_SECONDS: f32 = 3.0 / TICKS_PER_SECOND;
const ALERT_ACTIVE_SECONDS: f32 = 3.0;
const ALERT_REFRACTORY_SECONDS: f32 = 4.0;
const ALERT_TOTAL_SECONDS: f32 = ALERT_ACTIVE_SECONDS + ALERT_REFRACTORY_SECONDS;
const ALERT_FEAR: f32 = 0.8;
const MAX_ALERTED_COMPANIONS: usize = 16;

#[derive(Clone, Copy, Debug)]
struct AlertSource {
    entity: Entity,
    position: Vec3,
    threat_position: Vec3,
    threat_entity_bits: u64,
    hops: u32,
}

type HerdAlertMobQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static MobSpeciesId,
        &'static Transform,
        &'static MobBrainState,
        Option<&'static MobPerception>,
        &'static mut MobHerd,
        &'static mut MobVitals,
        &'static mut MobActionMemory,
    ),
    Without<MobDying>,
>;

pub(crate) fn mob_herd_alert_system(
    clock: Res<SimulationClock>,
    spatial_grid: Res<SpatialEntityGrid>,
    mut message_bus: Option<ResMut<DynamicMessageBus>>,
    mut query: HerdAlertMobQuery<'_, '_>,
) {
    let _zone = vox_tracy::zone_span("mob_herd_alert");
    let mut sources = Vec::new();
    for (entity, _, transform, brain, perception, mut herd, _, memory) in &mut query {
        herd.alert_timer_seconds = (herd.alert_timer_seconds - FAST_STEP_SECONDS).max(0.0);
        if brain.active_action != MOB_ACTION_FLEE {
            continue;
        }
        let was_alerted = herd.alert_timer_seconds > ALERT_REFRACTORY_SECONDS;
        let hops = if was_alerted { herd.alert_hops } else { 0 };
        if hops >= herd.alert_max_hops {
            continue;
        }
        let threat = perception
            .filter(|perception| perception.threat_kind != vox_mod_abi::THREAT_KIND_NONE)
            .map(|perception| {
                (
                    Vec3::from_array(perception.nearest_threat_pos),
                    perception.nearest_threat_entity_bits,
                )
            })
            .or_else(|| {
                memory
                    .is_frightened(clock.tick)
                    .then_some((memory.fright_position, memory.fright_entity_bits))
            });
        if let Some((threat_position, threat_entity_bits)) = threat {
            sources.push(AlertSource {
                entity,
                position: transform.position,
                threat_position,
                threat_entity_bits,
                hops,
            });
        }
    }
    for source in sources {
        let Ok((_, species_id, _, _, _, herd, _, _)) = query.get(source.entity) else {
            continue;
        };
        let companions = spatial_grid.query_sphere(
            source.position,
            herd.alert_radius,
            companion_filter(herd, species_id.0),
            MAX_ALERTED_COMPANIONS,
        );
        for companion in companions {
            let Some(companion_entity) = Entity::try_from_bits(companion.entity_bits)
                .filter(|companion| *companion != source.entity)
            else {
                continue;
            };
            let Ok((_, species_id, _, brain, _, mut herd, mut vitals, mut memory)) =
                query.get_mut(companion_entity)
            else {
                continue;
            };
            if herd.alert_timer_seconds > 0.0 || brain.active_action == MOB_ACTION_FLEE {
                continue;
            }
            herd.alert_timer_seconds = ALERT_TOTAL_SECONDS;
            herd.alert_hops = source.hops + 1;
            herd.alert_position = source.threat_position.to_array();
            vitals.fear = vitals.fear.max(ALERT_FEAR);
            memory.frighten(
                source.threat_position,
                source.threat_entity_bits,
                clock.tick + (ALERT_ACTIVE_SECONDS * TICKS_PER_SECOND) as u64,
            );
            if let Some(bus) = message_bus.as_deref_mut() {
                push_mob_message(
                    bus,
                    vox_mod_abi::MESSAGE_MOB_ALERTED,
                    &vox_mod_abi::MobAlertedMessage {
                        entity_bits: companion.entity_bits,
                        source_entity_bits: source.entity.to_bits(),
                        threat_position: source.threat_position.to_array(),
                        species_id: u32::from(species_id.0),
                        hop: source.hops + 1,
                        reserved: 0,
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::{Schedule, World};

    use super::*;
    use crate::spatial_index::SpatialEntityEntry;

    fn herd_world(positions: &[f32]) -> (World, Vec<Entity>) {
        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        let mut grid = SpatialEntityGrid::default();
        let members = positions
            .iter()
            .map(|&position_x| {
                let position = Vec3::new(position_x, 1.0, 0.0);
                let entity = world
                    .spawn((
                        MobSpeciesId(3),
                        Transform {
                            position,
                            ..Default::default()
                        },
                        MobBrainState::default(),
                        MobHerd::default(),
                        MobVitals::default(),
                        MobActionMemory::default(),
                    ))
                    .id();
                grid.insert(SpatialEntityEntry {
                    entity,
                    position,
                    species_id: Some(3),
                    is_player: false,
                });
                entity
            })
            .collect();
        world.insert_resource(grid);
        (world, members)
    }

    #[test]
    fn alert_spreads_until_the_hop_limit() {
        let (mut world, members) = herd_world(&[0.0, 8.0, 16.0, 24.0]);
        world.get_mut::<MobBrainState>(members[0]).unwrap().active_action = MOB_ACTION_FLEE;
        world
            .get_mut::<MobActionMemory>(members[0])
            .unwrap()
            .frighten(Vec3::new(-3.0, 1.0, 0.0), 0, 1_000);
        let mut schedule = Schedule::default();
        schedule.add_systems(mob_herd_alert_system);
        schedule.run(&mut world);
        assert!(world.get::<MobActionMemory>(members[1]).unwrap().is_frightened(1));
        assert!(!world.get::<MobActionMemory>(members[2]).unwrap().is_frightened(1));

        world.get_mut::<MobBrainState>(members[1]).unwrap().active_action = MOB_ACTION_FLEE;
        schedule.run(&mut world);
        assert!(world.get::<MobActionMemory>(members[2]).unwrap().is_frightened(1));
        assert_eq!(world.get::<MobHerd>(members[2]).unwrap().alert_hops, 2);

        world.get_mut::<MobBrainState>(members[2]).unwrap().active_action = MOB_ACTION_FLEE;
        schedule.run(&mut world);
        assert!(!world.get::<MobActionMemory>(members[3]).unwrap().is_frightened(1));
    }
}
