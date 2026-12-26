use glam::{Mat4, Vec3};

use crate::config::Config;
use crate::voxel_types::CHUNK_SIZE;

pub const OPENGL_TO_VULKAN_CLIP_CORRECTION: Mat4 = Mat4::from_cols_array_2d(&[
    [1.0, 0.0, 0.0, 0.0],
    [0.0, -1.0, 0.0, 0.0],
    [0.0, 0.0, -0.5, 0.0],
    [0.0, 0.0, 0.5, 1.0],
]);

pub const CAMERA_NEAR_PLANE: f32 = 0.08;

pub fn perspective_vulkan_reverse_z(
    fov_y_radians: f32,
    aspect_ratio: f32,
    near_plane: f32,
    far_plane: f32,
) -> Mat4 {
    let focal_length = 1.0 / (fov_y_radians * 0.5).tan();
    let depth_range = far_plane - near_plane;
    let z_scale = near_plane / depth_range;
    let z_offset = (far_plane * near_plane) / depth_range;
    Mat4::from_cols_array_2d(&[
        [focal_length / aspect_ratio, 0.0, 0.0, 0.0],
        [0.0, -focal_length, 0.0, 0.0],
        [0.0, 0.0, z_scale, -1.0],
        [0.0, 0.0, z_offset, 0.0],
    ])
}

#[derive(Clone, Debug)]
pub struct Camera {
    pub position: Vec3,
    pub rotation: Vec3,
    pub fov: f32,
    pub target: Vec3,
    pub direction: Vec3,
    pub up: Vec3,
    pub right: Vec3,
    pub projection: Mat4,
}

impl Camera {
    pub fn create(
        position: Vec3,
        rotation: Vec3,
        field_of_view: f32,
        width: u32,
        height: u32,
        config: &Config,
    ) -> Self {
        let mut camera = Self {
            position,
            rotation,
            fov: field_of_view,
            target: position,
            direction: Vec3::NEG_Z,
            up: Vec3::Y,
            right: Vec3::X,
            projection: Mat4::IDENTITY,
        };
        camera.resize(width, height, config);
        camera.rotate(Vec3::ZERO);
        camera
    }

    pub fn resize(&mut self, width: u32, height: u32, config: &Config) {
        let max_render_chunks = config.radius_vision.max(config.lod_radius_coarse);
        let far_plane = 500.0f32.max(((max_render_chunks + 3) as f32) * (CHUNK_SIZE as f32));
        let aspect = (width.max(1) as f32) / (height.max(1) as f32);
        self.projection = perspective_vulkan_reverse_z(
            self.fov.to_radians(),
            aspect,
            CAMERA_NEAR_PLANE,
            far_plane,
        );
    }

    pub fn view(&self) -> Mat4 {
        Mat4::look_at_rh(self.position, self.target, self.up)
    }

    pub fn get_view_projection(&self) -> Mat4 {
        self.projection * self.view()
    }

    pub fn rotate(&mut self, delta_rotation: Vec3) {
        self.rotation += delta_rotation;
        self.rotation.x = self.rotation.x.clamp(-89.0, 89.0);

        let radians_pitch = self.rotation.x.to_radians();
        let radians_yaw = self.rotation.y.to_radians();

        self.direction = Vec3::new(
            radians_yaw.cos() * radians_pitch.cos(),
            radians_pitch.sin(),
            radians_yaw.sin() * radians_pitch.cos(),
        )
        .normalize();

        self.target = self.position + self.direction;
        self.right = self.direction.cross(Vec3::Y).normalize();
        self.up = self.right.cross(self.direction);
    }

    pub fn move_relative(&mut self, forward_amount: f32, right_amount: f32, up_amount: f32) {
        self.position += self.direction * forward_amount;
        self.position += self.right * right_amount;
        self.position += Vec3::Y * up_amount;
        self.target = self.position + self.direction;
    }

    pub fn look_at(&mut self, target_position: Vec3) {
        let Some(direction) = (target_position - self.position).try_normalize() else {
            return;
        };
        self.rotation.x = direction.y.clamp(-1.0, 1.0).asin().to_degrees();
        if direction.x != 0.0 || direction.z != 0.0 {
            self.rotation.y = direction.z.atan2(direction.x).to_degrees();
        }
        self.rotate(Vec3::ZERO);
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec4;

    use super::*;

    #[test]
    fn test_vulkan_clip_correction_maps_depth_and_y() {
        let projection = perspective_vulkan_reverse_z(
            45.0f32.to_radians(),
            16.0 / 9.0,
            CAMERA_NEAR_PLANE,
            500.0,
        );
        let view = Mat4::look_at_rh(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y);
        let view_projection = projection * view;

        let near_clip = view_projection * Vec4::new(0.0, 0.0, -CAMERA_NEAR_PLANE, 1.0);
        let near_ndc_z = near_clip.z / near_clip.w;
        assert!((near_ndc_z - 1.0).abs() < 1e-4, "near_ndc_z={}", near_ndc_z);

        let far_clip = view_projection * Vec4::new(0.0, 0.0, -500.0, 1.0);
        let far_ndc_z = far_clip.z / far_clip.w;
        assert!(far_ndc_z.abs() < 1e-4, "far_ndc_z={}", far_ndc_z);

        let up_clip = view_projection * Vec4::new(0.0, 1.0, -5.0, 1.0);
        let up_ndc_y = up_clip.y / up_clip.w;
        assert!(up_ndc_y < 0.0, "up_ndc_y={}", up_ndc_y);
    }

    #[test]
    fn test_near_plane_corner_fits_inside_player_hull() {
        use crate::player::{PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH, PLAYER_SIZE};

        let half_fov_tan = (45.0f32.to_radians() * 0.5).tan();
        let ceiling_clearance = PLAYER_SIZE[1] - PLAYER_EYE_HEIGHT;
        for aspect in [16.0f32 / 9.0, 21.0f32 / 9.0] {
            let corner_radius = CAMERA_NEAR_PLANE
                * (1.0 + half_fov_tan * half_fov_tan * (1.0 + aspect * aspect)).sqrt();
            assert!(
                corner_radius < PLAYER_HALF_WIDTH,
                "aspect={} corner_radius={} >= PLAYER_HALF_WIDTH={}",
                aspect,
                corner_radius,
                PLAYER_HALF_WIDTH
            );
            assert!(
                corner_radius < ceiling_clearance,
                "aspect={} corner_radius={} >= ceiling_clearance={}",
                aspect,
                corner_radius,
                ceiling_clearance
            );
        }
    }

    #[test]
    fn test_camera_rotation_and_movement_directions() {
        let config = Config::default();
        let mut camera = Camera::create(
            Vec3::new(0.0, 40.0, 0.0),
            Vec3::new(0.0, -90.0, 0.0),
            45.0,
            1280,
            720,
            &config,
        );
        assert!((camera.direction - Vec3::NEG_Z).length() < 1e-4);
        assert!((camera.right - Vec3::X).length() < 1e-4);

        let mut pitched_up = camera.clone();
        pitched_up.rotate(Vec3::new(10.0, 0.0, 0.0));
        assert!(pitched_up.direction.y > 0.0);

        camera.rotate(Vec3::new(0.0, 10.0, 0.0));
        assert!(camera.direction.x > 0.0);
    }

    #[test]
    fn test_look_at_updates_rotation_and_survives_rotate() {
        let config = Config::default();
        let mut camera = Camera::create(
            Vec3::new(0.0, 40.0, 0.0),
            Vec3::new(0.0, -90.0, 0.0),
            45.0,
            1280,
            720,
            &config,
        );

        camera.look_at(Vec3::new(10.0, 40.0, 10.0));
        assert!(camera.rotation.x.abs() < 1e-4);
        assert!((camera.rotation.y - 45.0).abs() < 1e-4);

        let direction = camera.direction;
        camera.rotate(Vec3::ZERO);
        assert!((camera.direction - direction).length() < 1e-4);

        camera.look_at(Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(camera.rotation.x, -89.0);
        assert!((camera.rotation.y - 45.0).abs() < 1e-4);
        assert!(camera.right.is_finite());

        let rotation = camera.rotation;
        camera.look_at(camera.position);
        assert_eq!(camera.rotation, rotation);
    }
}
