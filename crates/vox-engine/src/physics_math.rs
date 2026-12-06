use glam::Vec3;
use rapier3d::prelude::{IVector, Pose, Vector};

pub(crate) fn vec3_to_rapier(value: Vec3) -> Vector {
    Vector::new(value.x, value.y, value.z)
}

pub(crate) fn rapier_to_vec3(value: Vector) -> Vec3 {
    Vec3::new(value.x, value.y, value.z)
}

pub(crate) fn ivec3_to_rapier(value: [i32; 3]) -> IVector {
    IVector::new(value[0], value[1], value[2])
}

pub(crate) fn translation_to_pose(position: Vec3) -> Pose {
    Pose::translation(position.x, position.y, position.z)
}

pub(crate) fn pose_to_translation(pose: &Pose) -> Vec3 {
    rapier_to_vec3(pose.translation)
}
