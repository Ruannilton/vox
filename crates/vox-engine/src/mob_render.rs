use bevy_ecs::prelude::{Query, Res, ResMut, Resource};
use glam::{Quat, Vec3};

use crate::ecs::{FixedTimeAccumulator, PreviousTransform, Transform};
use crate::mob::{MobLocomotion, MobSpeciesCatalog, MobSpeciesId};
use crate::mob_baker::BakedMobAtlas;
use crate::voxel_types::{
    BoneTransform, MAX_MOB_POSE_BONES, MAX_MOB_PROXY_INSTANCES, MobRenderInstance, MobShadowDisc,
};

#[derive(Resource, Default)]
pub struct MobRenderFrameData {
    pub atlas: BakedMobAtlas,
    pub poses: Vec<BoneTransform>,
    pub instances: Vec<MobRenderInstance>,
    pub shadow_discs: Vec<MobShadowDisc>,
}

pub(crate) fn extract_mob_render_instances_system(
    fixed_time: Res<FixedTimeAccumulator>,
    catalog: Res<MobSpeciesCatalog>,
    mut frame_data: ResMut<MobRenderFrameData>,
    query: Query<(&MobSpeciesId, &Transform, &PreviousTransform, &MobLocomotion)>,
) {
    let _zone = vox_tracy::zone_span("mob_pose_upload");
    let alpha = fixed_time.render_alpha;
    frame_data.poses.clear();
    frame_data.instances.clear();
    frame_data.shadow_discs.clear();

    let frame = &mut *frame_data;
    for (species_id, transform, previous, locomotion) in &query {
        if frame.instances.len() >= MAX_MOB_PROXY_INSTANCES {
            break;
        }
        let Some(species) = catalog.get(species_id.0) else {
            continue;
        };
        let Some(archetype_id) = frame.atlas.archetype_id(&species.rig_name) else {
            continue;
        };
        let Some(archetype) = frame.atlas.archetypes.get(archetype_id as usize) else {
            continue;
        };
        if frame.poses.len() + archetype.bones.len() > MAX_MOB_POSE_BONES {
            break;
        }
        let interp_pos = previous.position.lerp(transform.position, alpha);
        let root_pos = interp_pos - Vec3::new(0.0, locomotion.half_extents.y, 0.0);
        let root_rot = Quat::from_rotation_y(locomotion.yaw_radians);
        let pose_offset = frame.poses.len() as u32;

        let mut world_bones: Vec<(Vec3, Quat)> = Vec::with_capacity(archetype.bones.len());
        for (idx, bone) in archetype.bones.iter().enumerate() {
            let local_t = Vec3::from_array(bone.rest_translation);
            let local_r = Quat::from_array(bone.rest_rotation_quat).normalize();
            let (parent_t, parent_r) = if bone.parent_index >= 0 && (bone.parent_index as usize) < idx
            {
                world_bones[bone.parent_index as usize]
            } else {
                (root_pos, root_rot)
            };
            let world_t = parent_t + parent_r * local_t;
            let world_r = (parent_r * local_r).normalize();
            world_bones.push((world_t, world_r));
            frame.poses.push(BoneTransform {
                rotation: world_r.to_array(),
                translation: world_t.to_array(),
                scale: 1.0,
            });
        }

        let ground_y = root_pos.y;
        let shadow_radius = locomotion.half_extents.x.max(locomotion.half_extents.z) * 1.15;
        let bounds_radius = archetype.bounds_radius.max(locomotion.half_extents.length());
        frame.instances.push(MobRenderInstance {
            pose_offset,
            archetype_id,
            packed_frames: [0, 0],
            world_bounds_center: interp_pos.to_array(),
            world_bounds_radius: bounds_radius,
            tint_rgba: 0xFFFF_FFFF,
            shadow_radius,
            ground_y,
            flags: 0,
        });
        frame.shadow_discs.push(MobShadowDisc {
            center_world: [root_pos.x, ground_y, root_pos.z],
            radius: shadow_radius,
        });
    }
}
