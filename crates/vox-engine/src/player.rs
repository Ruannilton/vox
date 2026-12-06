use glam::Vec3;
use tracing::info;

use crate::camera::Camera;
use crate::config::Config;
use crate::events::EventBus;
use crate::gameplay::GameplayManager;
use crate::physics::{PHYSICS_FIXED_DELTA_TIME, PHYSICS_HANDLE_INVALID, PhysicsHandle};
use crate::voxel_engine::VoxelEngine;

pub const PLAYER_SIZE: [f32; 3] = [0.6, 2.0, 0.6];
pub const PLAYER_HALF_WIDTH: f32 = 0.3;
pub const PLAYER_EYE_HEIGHT: f32 = 2.0;
pub const PLAYER_WALK_SPEED: f32 = 6.0;
pub const PLAYER_SPRINT_FACTOR: f32 = 2.0;
pub const PLAYER_MOUSE_SENSITIVITY: f32 = 0.07;

const GLFW_KEY_W: i32 = 87;
const GLFW_KEY_A: i32 = 65;
const GLFW_KEY_S: i32 = 83;
const GLFW_KEY_D: i32 = 68;
const GLFW_KEY_LEFT_SHIFT: i32 = 340;

pub struct Player {
    pub camera: Camera,
    pub physics_body_handle: PhysicsHandle,
    pub space_pressed: bool,
    pub jump_tracking: bool,
    pub jump_base_y: f32,
    pub jump_apex_y: f32,
}

impl Player {
    pub fn create(
        voxel_engine: &VoxelEngine,
        position: Vec3,
        width: u32,
        height: u32,
        config: &Config,
    ) -> Self {
        let camera = Camera::create(position, Vec3::new(-50.0, -90.0, 0.0), 45.0, width, height, config);
        let body_position = [
            camera.position.x - PLAYER_HALF_WIDTH,
            camera.position.y - PLAYER_EYE_HEIGHT,
            camera.position.z - PLAYER_HALF_WIDTH,
        ];
        let physics_body_handle = voxel_engine.physics_body_create(body_position, PLAYER_SIZE, true);
        Self {
            camera,
            physics_body_handle,
            space_pressed: false,
            jump_tracking: false,
            jump_base_y: 0.0,
            jump_apex_y: 0.0,
        }
    }

    pub fn destroy(&mut self, voxel_engine: &VoxelEngine) {
        if self.physics_body_handle != PHYSICS_HANDLE_INVALID {
            voxel_engine.physics_body_remove(self.physics_body_handle);
            self.physics_body_handle = PHYSICS_HANDLE_INVALID;
        }
    }

    pub fn set_position(&mut self, voxel_engine: &VoxelEngine, position: Vec3) {
        if self.physics_body_handle == PHYSICS_HANDLE_INVALID {
            return;
        }
        voxel_engine.physics_command_set_position(
            self.physics_body_handle,
            [
                position.x - PLAYER_HALF_WIDTH,
                position.y - PLAYER_EYE_HEIGHT,
                position.z - PLAYER_HALF_WIDTH,
            ],
        );
        self.camera.position = position;
        self.camera.target = self.camera.position + self.camera.direction;
    }

    pub fn update_movement(&self, voxel_engine: &VoxelEngine, events: &EventBus) {
        if self.physics_body_handle == PHYSICS_HANDLE_INVALID {
            return;
        }
        let mut speed = PLAYER_WALK_SPEED;
        if events.is_pressed(GLFW_KEY_LEFT_SHIFT) {
            speed *= PLAYER_SPRINT_FACTOR;
        }

        let mut forward_input = 0.0f32;
        let mut right_input = 0.0f32;
        if events.is_pressed(GLFW_KEY_W) {
            forward_input += 1.0;
        }
        if events.is_pressed(GLFW_KEY_S) {
            forward_input -= 1.0;
        }
        if events.is_pressed(GLFW_KEY_D) {
            right_input += 1.0;
        }
        if events.is_pressed(GLFW_KEY_A) {
            right_input -= 1.0;
        }

        if forward_input != 0.0 && right_input != 0.0 {
            forward_input *= 0.70710678;
            right_input *= 0.70710678;
        }

        let radians_yaw = self.camera.rotation.y.to_radians();
        let forward_vector = Vec3::new(radians_yaw.cos(), 0.0, radians_yaw.sin());
        let right_vector = Vec3::new(-radians_yaw.sin(), 0.0, radians_yaw.cos());
        let wish_direction = forward_vector * forward_input + right_vector * right_input;

        voxel_engine.physics_command_set_velocity_xz(
            self.physics_body_handle,
            wish_direction.x * speed,
            wish_direction.z * speed,
        );
    }

    pub fn sync_camera(&mut self, voxel_engine: &VoxelEngine) {
        if self.physics_body_handle == PHYSICS_HANDLE_INVALID {
            return;
        }
        let snapshot = voxel_engine.physics_body_snapshot(self.physics_body_handle);
        let alpha = (snapshot.last_step_instant.elapsed().as_secs_f32() / PHYSICS_FIXED_DELTA_TIME)
            .clamp(0.0, 1.0);
        let prev = Vec3::from_array(snapshot.previous_position);
        let curr = Vec3::from_array(snapshot.position);
        let interpolated = prev + (curr - prev) * alpha;
        self.camera.position =
            interpolated + Vec3::new(PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH);
        self.camera.target = self.camera.position + self.camera.direction;
    }

    pub fn track_jump_apex(
        &mut self,
        voxel_engine: &VoxelEngine,
        gameplay: &mut GameplayManager,
    ) {
        if self.physics_body_handle == PHYSICS_HANDLE_INVALID {
            return;
        }
        let body = voxel_engine.physics_body_snapshot(self.physics_body_handle);
        if !self.jump_tracking {
            if gameplay.stats_jumps > 0
                && gameplay.stats_jumps != gameplay.stats_jumps_logged
                && !body.grounded
            {
                self.jump_tracking = true;
                self.jump_base_y = body.position[1];
                self.jump_apex_y = body.position[1];
                gameplay.stats_jumps_logged = gameplay.stats_jumps;
            }
            return;
        }
        self.jump_apex_y = self.jump_apex_y.max(body.position[1]);
        if body.grounded {
            info!(
                "VS-20 PULO apice: base={:.3} apex={:.3} delta={:.3} voxels",
                self.jump_base_y,
                self.jump_apex_y,
                self.jump_apex_y - self.jump_base_y
            );
            self.jump_tracking = false;
        }
    }

    pub fn on_space(
        &mut self,
        voxel_engine: &VoxelEngine,
        gameplay: &mut GameplayManager,
        pressed: bool,
    ) {
        if pressed == self.space_pressed {
            return;
        }
        self.space_pressed = pressed;
        if pressed {
            gameplay.jump(voxel_engine, self.physics_body_handle);
        }
    }

    pub fn on_mouse_move(&mut self, delta_x: f32, delta_y: f32) {
        self.camera.rotate(Vec3::new(
            delta_y * PLAYER_MOUSE_SENSITIVITY,
            delta_x * PLAYER_MOUSE_SENSITIVITY,
            0.0,
        ));
    }
}
