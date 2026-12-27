use bevy_ecs::prelude::{Query, Res, ResMut, Resource};
use glam::{Quat, Vec3};

use crate::ecs::{FixedTimeAccumulator, PreviousTransform, Transform};
use crate::mob::{MobLocomotion, MobSpeciesCatalog, MobSpeciesId};
use crate::mob_baker::BakedMobAtlas;
use crate::mob_components::MobLifecycle;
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
    query: Query<(
        &MobSpeciesId,
        &Transform,
        &PreviousTransform,
        &MobLocomotion,
        &crate::mob_anim::MobAnimationState,
        Option<&MobLifecycle>,
    )>,
) {
    let _zone = vox_tracy::zone_span("mob_pose_upload");
    let alpha = fixed_time.render_alpha;
    frame_data.poses.clear();
    frame_data.instances.clear();
    frame_data.shadow_discs.clear();

    let frame = &mut *frame_data;
    for (species_id, transform, previous, locomotion, anim_state, lifecycle) in &query {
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
        let root_pos = interp_pos - Vec3::new(0.0, locomotion.half_extents[1], 0.0);
        let root_rot = Quat::from_rotation_y(locomotion.yaw_radians);
        let pose_offset = frame.poses.len() as u32;

        let body_scale = lifecycle.map_or(1.0, |lifecycle| lifecycle.scale);

        crate::mob_anim::evaluate_archetype_pose(
            archetype,
            anim_state,
            root_pos,
            root_rot,
            body_scale,
            &mut frame.poses,
        );

        let ground_y = root_pos.y;
        let half_extents = Vec3::from_array(locomotion.half_extents);
        let shadow_radius = half_extents.x.max(half_extents.z) * 1.15;
        let bounds_radius = (archetype.bounds_radius * body_scale).max(half_extents.length());
        frame.instances.push(MobRenderInstance {
            pose_offset,
            archetype_id,
            packed_frames: anim_state.packed_frames,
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
