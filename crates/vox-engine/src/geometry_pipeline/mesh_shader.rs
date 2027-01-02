use std::ffi::CStr;
use std::path::Path;

use ash::vk;
use vox_framegraph::{FrameGraph, GeometryPipelineKind};

use super::{
    GeometryDraw, GeometryFamily, GeometryPipeline, GeometryPipelineDescription, GeometrySources,
    create_geometry_pipeline,
};
use crate::voxel_gpu_pipelines::load_shader_module;
use crate::vulkan::GpuContext;

const MESH_TASKS_COMMAND_BYTES: u32 = size_of::<vk::DrawMeshTasksIndirectCommandEXT>() as u32;

pub(crate) struct MeshShaderGeometry {
    loader: ash::ext::mesh_shader::Device,
}

impl MeshShaderGeometry {
    pub(crate) fn new(loader: ash::ext::mesh_shader::Device) -> Self {
        Self { loader }
    }
}

impl GeometryPipeline for MeshShaderGeometry {
    fn kind(&self) -> GeometryPipelineKind {
        GeometryPipelineKind::MeshShader
    }

    fn create_pipeline(
        &self,
        gpu: &GpuContext,
        shader_directory: &Path,
        description: &GeometryPipelineDescription,
    ) -> ash::prelude::VkResult<vk::Pipeline> {
        let entry_point = mesh_entry_point(description.family);
        let module = load_shader_module(
            &gpu.device,
            &shader_directory.join(mesh_module_name(entry_point)),
        )?;
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(self.kind().geometry_shader_stage())
            .module(module)
            .name(entry_point);
        let pipeline = create_geometry_pipeline(gpu, description, stage);
        // SAFETY: a criação do pipeline já terminou e nada mais usa `module`.
        unsafe { gpu.device.destroy_shader_module(module, None) };
        pipeline
    }

    fn declare_assembly(
        &self,
        _graph: &mut FrameGraph,
        _family: GeometryFamily,
        sources: GeometrySources,
    ) -> GeometrySources {
        sources
    }

    fn record_draw(
        &self,
        command_buffer: vk::CommandBuffer,
        _family: GeometryFamily,
        draw: GeometryDraw,
    ) {
        // SAFETY: o chamador grava dentro de um passe com o pipeline da família já ligado.
        unsafe {
            match draw {
                GeometryDraw::Groups(group_count) => {
                    self.loader
                        .cmd_draw_mesh_tasks(command_buffer, group_count, 1, 1);
                }
                GeometryDraw::Indirect { buffer, offset } => {
                    self.loader.cmd_draw_mesh_tasks_indirect(
                        command_buffer,
                        buffer,
                        offset,
                        1,
                        MESH_TASKS_COMMAND_BYTES,
                    );
                }
                GeometryDraw::Expanded { .. } => {
                    unreachable!("o pipeline de mesh shader nunca declara geometria expandida")
                }
            }
        }
    }
}

fn mesh_entry_point(family: GeometryFamily) -> &'static CStr {
    match family {
        GeometryFamily::Terrain => c"build_brick_mesh",
        GeometryFamily::DistantTerrain => c"build_coarse_region_mesh",
        GeometryFamily::HeavyMeshlets => c"build_heavy_meshlet",
        GeometryFamily::MobMeshlets => c"build_mob_meshlet",
        GeometryFamily::MobProxies => c"build_mob_proxy_mesh",
        GeometryFamily::Subvoxels => c"build_subvoxel_proxy_mesh",
        GeometryFamily::FluidSurface => c"build_fluid_mesh",
        GeometryFamily::FluidMacro => c"build_macro_fluid_mesh",
        GeometryFamily::DistantFluid => c"build_coarse_fluid_mesh",
        GeometryFamily::RiverFalls => c"build_river_fall_mesh",
        GeometryFamily::FluidDroplets => c"fluid_micro_mesh",
        GeometryFamily::Particles => c"build_particle_mesh",
    }
}

fn mesh_module_name(entry_point: &CStr) -> String {
    format!("{}.mesh.spv", entry_point.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use vox_framegraph::reflect_spirv;

    use super::*;

    const FAMILIES: [GeometryFamily; 12] = [
        GeometryFamily::Terrain,
        GeometryFamily::DistantTerrain,
        GeometryFamily::HeavyMeshlets,
        GeometryFamily::MobMeshlets,
        GeometryFamily::MobProxies,
        GeometryFamily::Subvoxels,
        GeometryFamily::FluidSurface,
        GeometryFamily::FluidMacro,
        GeometryFamily::DistantFluid,
        GeometryFamily::RiverFalls,
        GeometryFamily::FluidDroplets,
        GeometryFamily::Particles,
    ];

    #[test]
    fn every_family_has_its_own_mesh_module() {
        let shader_directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin");
        for family in FAMILIES {
            let entry_point = mesh_entry_point(family);
            let path = shader_directory.join(mesh_module_name(entry_point));
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|error| panic!("{} deve existir: {error}", path.display()));
            let summary = reflect_spirv(&bytes).expect("reflexao do modulo de mesh");
            assert!(summary.requires_mesh_shader, "{family:?}");
            assert_eq!(
                summary.entry_point_names,
                [entry_point.to_string_lossy()],
                "{family:?}"
            );
        }
    }
}
