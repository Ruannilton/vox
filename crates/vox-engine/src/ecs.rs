use bevy_ecs::prelude::{Component, Entity, World};
use glam::Vec3;

use crate::physics::PhysicsHandle;

#[derive(Component, Clone, Copy, Debug)]
pub struct PlayerEntity {
    pub physics_handle: PhysicsHandle,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct TransformComponent {
    pub position: Vec3,
    pub rotation: Vec3,
}

pub struct EcsWorld {
    pub world: World,
    pub player_entity: Option<Entity>,
}

impl Default for EcsWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl EcsWorld {
    pub fn new() -> Self {
        Self {
            world: World::new(),
            player_entity: None,
        }
    }

    pub fn spawn_player(&mut self, physics_handle: PhysicsHandle, position: Vec3, rotation: Vec3) {
        let entity = self
            .world
            .spawn((
                PlayerEntity { physics_handle },
                TransformComponent { position, rotation },
            ))
            .id();
        self.player_entity = Some(entity);
    }

    pub fn sync_player_transform(&mut self, position: Vec3, rotation: Vec3) {
        if let Some(entity) = self.player_entity {
            if let Some(mut transform) = self.world.get_mut::<TransformComponent>(entity) {
                transform.position = position;
                transform.rotation = rotation;
            }
        }
    }
}
