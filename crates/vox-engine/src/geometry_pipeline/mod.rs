mod compute_expansion;
mod mesh_shader;

use std::ffi::CStr;
use std::path::Path;

use ash::vk;
use vox_framegraph::{
    FrameGraph, GeometryPipelineKind, PassHandle, ResourceHandle, ResourceUsage, buffer_address,
};

use crate::voxel_gpu_pipelines::{
    RT_ALBEDO_ROUGHNESS_FORMAT, RT_GUIDE_NORMAL_BLOCK_FORMAT, RT_OIT_ACCUM_FORMAT,
    RT_OIT_REVEAL_FORMAT, create_graphics_pipeline,
};
use crate::voxel_queue_usage::DrawQueue;
use crate::vulkan::GpuContext;

pub(crate) use compute_expansion::ComputeExpansionGeometry;
pub(crate) use mesh_shader::MeshShaderGeometry;

pub(crate) type AssemblyBinder = Box<dyn Fn(&ash::Device, vk::CommandBuffer, vk::DeviceAddress)>;
pub(crate) type UsageRecorder =
    Box<dyn Fn(&ash::Device, vk::CommandBuffer, &[(DrawQueue, vk::Buffer)])>;

const PHASE_CONSTANT: u32 = 0;
const SUBVOXEL_MODE_CONSTANT: u32 = 0;
const TRANSLUCENT_CONSTANT: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GeometryFamily {
    Terrain,
    DistantTerrain,
    HeavyMeshlets,
    MobMeshlets,
    MobProxies,
    Subvoxels,
    FluidSurface,
    FluidMacro,
    DistantFluid,
    RiverFalls,
    FluidDroplets,
    Particles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GeometryTarget {
    GBuffer,
    Translucent,
    TranslucentWithoutDepth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GeometryVariant {
    FirstPhase,
    SecondPhase,
    Translucent,
    SubvoxelOutside,
    SubvoxelInside,
    SubvoxelTranslucent,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum GeometryDraw {
    Groups(u32),
    Indirect {
        buffer: vk::Buffer,
        groups_offset: vk::DeviceSize,
        vertices_offset: vk::DeviceSize,
    },
    Expanded {
        buffer: vk::Buffer,
        address: vk::DeviceAddress,
        variant: GeometryVariant,
    },
}

pub(crate) struct GeometryExpansion {
    pub(crate) family: GeometryFamily,
    pub(crate) variant: GeometryVariant,
    pub(crate) sources: GeometrySources,
    pub(crate) bind: AssemblyBinder,
}

pub(crate) struct GeometryAssembly {
    pub(crate) pass_name: &'static str,
    pub(crate) telemetry_tag: u32,
    pub(crate) expansions: Vec<GeometryExpansion>,
    pub(crate) world: Vec<ResourceHandle>,
    pub(crate) record_usage: Option<UsageRecorder>,
}

#[derive(Clone, Copy)]
pub(crate) struct GeometryPipelineDescription<'a> {
    pub(crate) family: GeometryFamily,
    pub(crate) variant: GeometryVariant,
    pub(crate) fragment_module: vk::ShaderModule,
    pub(crate) fragment_entry: &'a CStr,
    pub(crate) layout: vk::PipelineLayout,
    pub(crate) target: GeometryTarget,
    pub(crate) cull_mode: vk::CullModeFlags,
}

struct SpecializationConstants {
    map_entries: Vec<vk::SpecializationMapEntry>,
    values: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GeometrySources {
    pub(crate) storage: Vec<ResourceHandle>,
    pub(crate) indirect: Vec<ResourceHandle>,
    pub(crate) expanded: Option<ResourceHandle>,
}

pub(crate) trait GeometryPipeline: Send + Sync {
    fn kind(&self) -> GeometryPipelineKind;

    fn create_pipeline(
        &self,
        gpu: &GpuContext,
        shader_directory: &Path,
        description: &GeometryPipelineDescription,
    ) -> ash::prelude::VkResult<vk::Pipeline>;

    fn declare_assembly(
        &self,
        _graph: &mut FrameGraph,
        assembly: GeometryAssembly,
    ) -> Vec<GeometrySources> {
        assembly
            .expansions
            .into_iter()
            .map(|expansion| expansion.sources)
            .collect()
    }

    fn destroy(&self, _gpu: &GpuContext) {}

    fn record_draw(
        &self,
        command_buffer: vk::CommandBuffer,
        family: GeometryFamily,
        draw: GeometryDraw,
    );
}

#[cfg(test)]
impl GeometryFamily {
    pub(crate) const ALL: [Self; 12] = [
        Self::Terrain,
        Self::DistantTerrain,
        Self::HeavyMeshlets,
        Self::MobMeshlets,
        Self::MobProxies,
        Self::Subvoxels,
        Self::FluidSurface,
        Self::FluidMacro,
        Self::DistantFluid,
        Self::RiverFalls,
        Self::FluidDroplets,
        Self::Particles,
    ];
}

impl GeometryVariant {
    fn specialization(self) -> &'static [(u32, u32)] {
        match self {
            Self::FirstPhase => &[],
            Self::SecondPhase => &[(PHASE_CONSTANT, 1)],
            Self::Translucent => &[(TRANSLUCENT_CONSTANT, 1)],
            Self::SubvoxelOutside => &[(SUBVOXEL_MODE_CONSTANT, 0)],
            Self::SubvoxelInside => &[(SUBVOXEL_MODE_CONSTANT, 1)],
            Self::SubvoxelTranslucent => &[(SUBVOXEL_MODE_CONSTANT, 2)],
        }
    }
}

impl SpecializationConstants {
    fn new(constants: &[(u32, u32)]) -> Self {
        Self {
            map_entries: constants
                .iter()
                .enumerate()
                .map(|(index, (constant_id, _))| {
                    vk::SpecializationMapEntry::default()
                        .constant_id(*constant_id)
                        .offset((index * size_of::<u32>()) as u32)
                        .size(size_of::<u32>())
                })
                .collect(),
            values: constants.iter().map(|(_, value)| *value).collect(),
        }
    }

    fn info(&self) -> vk::SpecializationInfo<'_> {
        vk::SpecializationInfo::default()
            .map_entries(&self.map_entries)
            .data(bytemuck::cast_slice(&self.values))
    }
}

impl GeometrySources {
    pub(crate) fn read_by(&self, graph: &mut FrameGraph, draw_pass: PassHandle) {
        for &handle in &self.indirect {
            let _ = graph.read(draw_pass, handle, ResourceUsage::IndirectRead);
        }
        for &handle in &self.storage {
            let _ = graph.read(draw_pass, handle, ResourceUsage::GeometryRead);
        }
    }

    pub(crate) fn draw(
        &self,
        device: &ash::Device,
        graph: &FrameGraph,
        variant: GeometryVariant,
        direct: GeometryDraw,
    ) -> GeometryDraw {
        self.expanded
            .map_or(direct, |handle| GeometryDraw::Expanded {
                buffer: graph.vk_buffer(handle),
                address: buffer_address(device, graph, handle),
                variant,
            })
    }
}

fn create_geometry_pipeline(
    gpu: &GpuContext,
    description: &GeometryPipelineDescription,
    geometry_stage: vk::PipelineShaderStageCreateInfo,
) -> ash::prelude::VkResult<vk::Pipeline> {
    let constants = SpecializationConstants::new(description.variant.specialization());
    let specialization = constants.info();
    let geometry_stage = geometry_stage.specialization_info(&specialization);
    let stages = [
        geometry_stage,
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(description.fragment_module)
            .name(description.fragment_entry),
    ];

    let color_formats = match description.target {
        GeometryTarget::GBuffer => [RT_GUIDE_NORMAL_BLOCK_FORMAT, RT_ALBEDO_ROUGHNESS_FORMAT],
        GeometryTarget::Translucent | GeometryTarget::TranslucentWithoutDepth => {
            [RT_OIT_ACCUM_FORMAT, RT_OIT_REVEAL_FORMAT]
        }
    };
    let depth_format = match description.target {
        GeometryTarget::GBuffer | GeometryTarget::Translucent => gpu.depth_format,
        GeometryTarget::TranslucentWithoutDepth => vk::Format::UNDEFINED,
    };
    let mut rendering_info = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(depth_format);

    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic_state =
        vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(description.cull_mode)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth_stencil = depth_state(description.target);
    let blend_attachments = blend_attachments(description.target);
    let color_blend =
        vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);

    let pipeline_info = vk::GraphicsPipelineCreateInfo::default()
        .push_next(&mut rendering_info)
        .stages(&stages)
        .viewport_state(&viewport_state)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .rasterization_state(&rasterization)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dynamic_state)
        .layout(description.layout);
    create_graphics_pipeline(gpu, &pipeline_info)
}

fn depth_state(target: GeometryTarget) -> vk::PipelineDepthStencilStateCreateInfo<'static> {
    let has_depth = target != GeometryTarget::TranslucentWithoutDepth;
    vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(has_depth)
        .depth_write_enable(target == GeometryTarget::GBuffer)
        .depth_compare_op(if has_depth {
            vk::CompareOp::GREATER
        } else {
            vk::CompareOp::ALWAYS
        })
}

fn blend_attachments(target: GeometryTarget) -> [vk::PipelineColorBlendAttachmentState; 2] {
    if target == GeometryTarget::GBuffer {
        return [vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA); 2];
    }
    [
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA),
        vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ZERO)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_COLOR)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ZERO)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::R),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_opaque_geometry_writes_depth() {
        let opaque = depth_state(GeometryTarget::GBuffer);
        assert_eq!(opaque.depth_test_enable, vk::TRUE);
        assert_eq!(opaque.depth_write_enable, vk::TRUE);
        assert_eq!(opaque.depth_compare_op, vk::CompareOp::GREATER);

        let translucent = depth_state(GeometryTarget::Translucent);
        assert_eq!(translucent.depth_test_enable, vk::TRUE);
        assert_eq!(translucent.depth_write_enable, vk::FALSE);
        assert_eq!(translucent.depth_compare_op, vk::CompareOp::GREATER);

        let without_depth = depth_state(GeometryTarget::TranslucentWithoutDepth);
        assert_eq!(without_depth.depth_test_enable, vk::FALSE);
        assert_eq!(without_depth.depth_write_enable, vk::FALSE);
        assert_eq!(without_depth.depth_compare_op, vk::CompareOp::ALWAYS);
    }

    #[test]
    fn only_translucent_geometry_blends() {
        for attachment in blend_attachments(GeometryTarget::GBuffer) {
            assert_eq!(attachment.blend_enable, vk::FALSE);
            assert_eq!(attachment.color_write_mask, vk::ColorComponentFlags::RGBA);
        }
        for target in [
            GeometryTarget::Translucent,
            GeometryTarget::TranslucentWithoutDepth,
        ] {
            let [accumulation, revealage] = blend_attachments(target);
            assert_eq!(accumulation.blend_enable, vk::TRUE);
            assert_eq!(accumulation.dst_color_blend_factor, vk::BlendFactor::ONE);
            assert_eq!(revealage.blend_enable, vk::TRUE);
            assert_eq!(
                revealage.dst_color_blend_factor,
                vk::BlendFactor::ONE_MINUS_SRC_COLOR
            );
            assert_eq!(revealage.color_write_mask, vk::ColorComponentFlags::R);
        }
    }

    #[test]
    fn sources_become_geometry_and_indirect_reads() {
        for kind in GeometryPipelineKind::ALL {
            let mut graph = FrameGraph::begin_frame(false);
            graph.set_geometry_pipeline(kind);
            let queue = graph.import_buffer(
                "queue",
                vk::Buffer::null(),
                64,
                vk::PipelineStageFlags2::TOP_OF_PIPE,
            );
            let pass = graph.add_graphics_pass("draw", vk::Extent2D::default(), None, true, 0);
            let sources = GeometrySources {
                storage: vec![queue],
                indirect: vec![queue],
                expanded: None,
            };
            sources.read_by(&mut graph, pass);
            let usages: Vec<ResourceUsage> = graph.passes[pass.0 as usize]
                .reads
                .iter()
                .map(|access| access.usage)
                .collect();
            assert_eq!(
                usages,
                [ResourceUsage::IndirectRead, ResourceUsage::GeometryRead]
            );
        }
    }
}
