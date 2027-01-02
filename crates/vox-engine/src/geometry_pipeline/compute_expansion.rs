use std::collections::HashMap;
use std::ffi::CStr;
use std::path::Path;

use ash::vk;
use parking_lot::Mutex;
use vox_framegraph::{
    BufferDesc, FrameGraph, GeometryPipelineKind, QueueType, ResourceHandle, ResourceUsage,
    buffer_address,
};

use super::{
    AssemblyBinder, GeometryAssembly, GeometryDraw, GeometryFamily, GeometryPipeline,
    GeometryPipelineDescription, GeometrySources, GeometryVariant, SpecializationConstants,
    create_geometry_pipeline,
};
use crate::voxel_gpu_pipelines::load_shader_module;
use crate::voxel_queue_usage::DrawQueue;
use crate::voxel_types::{
    COARSE_FACE_CAPACITY, FLUID_FACE_CAPACITY, GEOMETRY_LIST_COMMAND_WORDS,
    GEOMETRY_LIST_DISPATCH_WORD, GEOMETRY_LIST_DRAW_COUNT_WORD, GEOMETRY_LIST_DRAW_MAXIMUM,
    GEOMETRY_LIST_PHASES, GEOMETRY_LIST_QUADS_PER_DRAW, GEOMETRY_LIST_STATE_WORDS,
    HEAVY_TRIANGLE_CAPACITY, MACRO_WATER_QUAD_CAPACITY, MOB_TRIANGLE_CAPACITY, MobPushConstants,
    RIVER_FALL_QUAD_CAPACITY, TERRAIN_FACE_CAPACITY, VoxelPushConstants,
};
use crate::vulkan::{GpuBuffer, GpuContext, upload_bytes_to_device_buffer_graphics};

const WORD_BYTES: usize = size_of::<u32>();
const COMMAND_BYTES: usize = GEOMETRY_LIST_COMMAND_WORDS * WORD_BYTES;
const RECORDS_OFFSET: usize = GEOMETRY_LIST_STATE_WORDS * WORD_BYTES
    + GEOMETRY_LIST_PHASES * GEOMETRY_LIST_DRAW_MAXIMUM * COMMAND_BYTES;
const DRAW_COMMAND_BYTES: u32 = size_of::<vk::DrawIndirectCommand>() as u32;
const QUAD_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];
const VERTICES_PER_QUAD: usize = 4;
const MOB_PROXY_VERTICES: u32 = 72;

type ExpansionKey = (GeometryFamily, GeometryVariant);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListPrimitive {
    Quads,
    Triangles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AssemblyLayout {
    World,
    Pipeline,
}

#[derive(Clone, Copy)]
struct ExpansionProgram {
    module: &'static str,
    prepare: &'static CStr,
    expand: &'static CStr,
    finalize: &'static CStr,
    vertex: &'static CStr,
    primitive: ListPrimitive,
    capacity: usize,
    record_bytes: usize,
    layout: AssemblyLayout,
}

#[derive(Clone, Copy)]
struct ShapeProgram {
    vertex: &'static CStr,
    vertices_per_group: u32,
}

#[derive(Clone, Copy)]
enum GeometryProgram {
    Expansion(ExpansionProgram),
    Shape(ShapeProgram),
    NeverDrawn,
}

#[derive(Clone, Copy)]
struct ExpansionPipelines {
    prepare: vk::Pipeline,
    expand: vk::Pipeline,
    finalize: vk::Pipeline,
    draw_layout: vk::PipelineLayout,
    draw_stages: vk::ShaderStageFlags,
    address_offset: u32,
    primitive: ListPrimitive,
}

#[derive(Default)]
struct ExpansionResources {
    pipelines: HashMap<ExpansionKey, ExpansionPipelines>,
    quad_indices: Option<GpuBuffer>,
}

struct RecordedExpansion {
    pipelines: ExpansionPipelines,
    list: ResourceHandle,
    queue: DrawQueue,
    bind: AssemblyBinder,
}

pub(crate) struct ComputeExpansionGeometry {
    device: ash::Device,
    resources: Mutex<ExpansionResources>,
}

// SAFETY: o buffer de índices só existe na placa (`mapped_ptr` nulo) e é destruído uma vez, com a GPU parada.
unsafe impl Send for ExpansionResources {}

impl ComputeExpansionGeometry {
    pub(crate) fn new(device: ash::Device) -> Self {
        Self {
            device,
            resources: Mutex::default(),
        }
    }

    fn register_expansion(
        &self,
        gpu: &GpuContext,
        module: vk::ShaderModule,
        program: &ExpansionProgram,
        description: &GeometryPipelineDescription,
    ) -> ash::prelude::VkResult<()> {
        let mut resources = self.resources.lock();
        if program.primitive == ListPrimitive::Quads && resources.quad_indices.is_none() {
            resources.quad_indices = Some(create_quad_indices(gpu)?);
        }
        let draw_stages = self.kind().draw_shader_stages();
        let (assembly_layout, draw_stages, address_offset) = match program.layout {
            AssemblyLayout::World => (
                gpu.compute_pipeline_layout,
                draw_stages,
                VoxelPushConstants::GEOMETRY_ADDRESS_OFFSET,
            ),
            AssemblyLayout::Pipeline => (
                description.layout,
                draw_stages | vk::ShaderStageFlags::COMPUTE,
                MobPushConstants::GEOMETRY_ADDRESS_OFFSET,
            ),
        };
        let create = |entry_point| {
            create_assembly_pipeline(
                gpu,
                module,
                entry_point,
                assembly_layout,
                description.variant,
            )
        };
        let pipelines = ExpansionPipelines {
            prepare: create(program.prepare)?,
            expand: create(program.expand)?,
            finalize: create(program.finalize)?,
            draw_layout: description.layout,
            draw_stages,
            address_offset,
            primitive: program.primitive,
        };
        resources
            .pipelines
            .insert((description.family, description.variant), pipelines);
        Ok(())
    }

    fn record_expanded_draw(
        &self,
        command_buffer: vk::CommandBuffer,
        key: ExpansionKey,
        buffer: vk::Buffer,
        address: vk::DeviceAddress,
    ) {
        let resources = self.resources.lock();
        let Some(pipelines) = resources.pipelines.get(&key) else {
            return;
        };
        let commands = commands_offset(key.1);
        let draw_count = draw_count_offset(key.1);
        // SAFETY: o chamador grava dentro do passe que declarou `buffer` como leitura indireta e de vértice.
        unsafe {
            self.device.cmd_push_constants(
                command_buffer,
                pipelines.draw_layout,
                pipelines.draw_stages,
                pipelines.address_offset,
                bytemuck::bytes_of(&address),
            );
            match (pipelines.primitive, resources.quad_indices.as_ref()) {
                (ListPrimitive::Quads, Some(indices)) => {
                    self.device.cmd_bind_index_buffer(
                        command_buffer,
                        indices.handle,
                        0,
                        vk::IndexType::UINT16,
                    );
                    self.device.cmd_draw_indexed_indirect_count(
                        command_buffer,
                        buffer,
                        commands,
                        buffer,
                        draw_count,
                        GEOMETRY_LIST_DRAW_MAXIMUM as u32,
                        COMMAND_BYTES as u32,
                    );
                }
                (ListPrimitive::Quads, None) => {}
                (ListPrimitive::Triangles, _) => self.device.cmd_draw_indirect_count(
                    command_buffer,
                    buffer,
                    commands,
                    buffer,
                    draw_count,
                    1,
                    COMMAND_BYTES as u32,
                ),
            }
        }
    }
}

impl GeometryPipeline for ComputeExpansionGeometry {
    fn kind(&self) -> GeometryPipelineKind {
        GeometryPipelineKind::ComputeExpansion
    }

    fn create_pipeline(
        &self,
        gpu: &GpuContext,
        shader_directory: &Path,
        description: &GeometryPipelineDescription,
    ) -> ash::prelude::VkResult<vk::Pipeline> {
        let vertex = match geometry_program(description.family) {
            GeometryProgram::Expansion(expansion) => {
                let module =
                    load_shader_module(&gpu.device, &shader_directory.join(expansion.module))?;
                let registered = self.register_expansion(gpu, module, &expansion, description);
                // SAFETY: a criação dos pipelines já terminou e nada mais usa `module`.
                unsafe { gpu.device.destroy_shader_module(module, None) };
                registered?;
                expansion.vertex
            }
            GeometryProgram::Shape(shape) => shape.vertex,
            GeometryProgram::NeverDrawn => return Ok(vk::Pipeline::null()),
        };
        let module = load_shader_module(
            &gpu.device,
            &shader_directory.join(vertex_module_name(vertex)),
        )?;
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(self.kind().geometry_shader_stage())
            .module(module)
            .name(vertex);
        let pipeline = create_geometry_pipeline(gpu, description, stage);
        // SAFETY: a criação do pipeline já terminou e nada mais usa `module`.
        unsafe { gpu.device.destroy_shader_module(module, None) };
        pipeline
    }

    fn declare_assembly(
        &self,
        graph: &mut FrameGraph,
        assembly: GeometryAssembly,
    ) -> Vec<GeometrySources> {
        let GeometryAssembly {
            pass_name,
            telemetry_tag,
            expansions,
            world,
            record_usage,
        } = assembly;
        if expansions.is_empty() {
            return Vec::new();
        }
        let pass = graph.add_pass(pass_name, QueueType::Graphics, None, false, telemetry_tag);
        for handle in world {
            let _ = graph.read(pass, handle, ResourceUsage::ComputeRead);
        }
        let mut recorded = Vec::with_capacity(expansions.len());
        let mut expanded_sources = Vec::with_capacity(expansions.len());
        for expansion in expansions {
            let key = (expansion.family, expansion.variant);
            let pipelines = self.resources.lock().pipelines.get(&key).copied();
            let (Some(pipelines), GeometryProgram::Expansion(program), Some(queue)) = (
                pipelines,
                geometry_program(expansion.family),
                list_queue(key),
            ) else {
                expanded_sources.push(expansion.sources);
                continue;
            };
            let mut sources = expansion.sources;
            for &handle in &sources.storage {
                let _ = graph.read(pass, handle, ResourceUsage::ComputeRead);
            }
            let list = match sources.expanded {
                Some(list) => graph.read_write(pass, list, ResourceUsage::ComputeReadWrite),
                None => {
                    let list = graph.create_buffer(
                        queue.plot_name(),
                        BufferDesc {
                            size: list_bytes(&program) as vk::DeviceSize,
                            usage: vk::BufferUsageFlags::STORAGE_BUFFER
                                | vk::BufferUsageFlags::INDIRECT_BUFFER
                                | vk::BufferUsageFlags::TRANSFER_SRC,
                        },
                        u32::MAX,
                    );
                    graph.write(pass, list, ResourceUsage::ComputeReadWrite)
                }
            };
            recorded.push(RecordedExpansion {
                pipelines,
                list,
                queue,
                bind: expansion.bind,
            });
            sources.storage.push(list);
            expanded_sources.push(GeometrySources {
                storage: sources.storage,
                indirect: vec![list],
                expanded: Some(list),
            });
        }
        graph.passes[pass.0 as usize].execute =
            Some(Box::new(move |device, command_buffer, frame_graph| {
                record_expansions(device, command_buffer, frame_graph, &recorded);
                if let Some(record_usage) = &record_usage {
                    let lists: Vec<(DrawQueue, vk::Buffer)> = recorded
                        .iter()
                        .map(|expansion| (expansion.queue, frame_graph.vk_buffer(expansion.list)))
                        .collect();
                    record_usage(device, command_buffer, &lists);
                }
            }));
        expanded_sources
    }

    fn destroy(&self, gpu: &GpuContext) {
        let resources = std::mem::take(&mut *self.resources.lock());
        for pipelines in resources.pipelines.into_values() {
            for pipeline in [pipelines.prepare, pipelines.expand, pipelines.finalize] {
                // SAFETY: o chamador já esperou a GPU terminar e os pipelines pertencem a este módulo.
                unsafe { gpu.device.destroy_pipeline(pipeline, None) };
            }
        }
        if let Some(mut indices) = resources.quad_indices {
            indices.destroy(gpu);
        }
    }

    fn record_draw(
        &self,
        command_buffer: vk::CommandBuffer,
        family: GeometryFamily,
        draw: GeometryDraw,
    ) {
        match draw {
            GeometryDraw::Expanded {
                buffer,
                address,
                variant,
            } => self.record_expanded_draw(command_buffer, (family, variant), buffer, address),
            GeometryDraw::Indirect {
                buffer,
                vertices_offset,
                ..
            } => {
                debug_assert!(matches!(
                    geometry_program(family),
                    GeometryProgram::Shape(_)
                ));
                // SAFETY: o chamador grava dentro de um passe com o pipeline da família já ligado.
                unsafe {
                    self.device.cmd_draw_indirect(
                        command_buffer,
                        buffer,
                        vertices_offset,
                        1,
                        DRAW_COMMAND_BYTES,
                    );
                }
            }
            GeometryDraw::Groups(group_count) => {
                if let GeometryProgram::Shape(shape) = geometry_program(family) {
                    // SAFETY: o chamador grava dentro de um passe com o pipeline da família já ligado.
                    unsafe {
                        self.device.cmd_draw(
                            command_buffer,
                            group_count * shape.vertices_per_group,
                            1,
                            0,
                            0,
                        );
                    }
                }
            }
        }
    }
}

fn geometry_program(family: GeometryFamily) -> GeometryProgram {
    match family {
        GeometryFamily::Terrain => GeometryProgram::Expansion(ExpansionProgram {
            module: "terrain_faces.spv",
            prepare: c"prepare_terrain_faces",
            expand: c"expand_terrain_faces",
            finalize: c"finalize_terrain_faces",
            vertex: c"terrain_face_vertex",
            primitive: ListPrimitive::Quads,
            capacity: TERRAIN_FACE_CAPACITY,
            record_bytes: 2 * WORD_BYTES,
            layout: AssemblyLayout::World,
        }),
        GeometryFamily::DistantTerrain => GeometryProgram::Expansion(ExpansionProgram {
            module: "lod.spv",
            prepare: c"prepare_coarse_faces",
            expand: c"expand_coarse_faces",
            finalize: c"finalize_coarse_faces",
            vertex: c"coarse_face_vertex",
            primitive: ListPrimitive::Quads,
            capacity: COARSE_FACE_CAPACITY,
            record_bytes: WORD_BYTES,
            layout: AssemblyLayout::World,
        }),
        GeometryFamily::HeavyMeshlets => GeometryProgram::Expansion(ExpansionProgram {
            module: "heavy.spv",
            prepare: c"prepare_heavy_triangles",
            expand: c"expand_heavy_triangles",
            finalize: c"finalize_heavy_triangles",
            vertex: c"heavy_triangle_vertex",
            primitive: ListPrimitive::Triangles,
            capacity: HEAVY_TRIANGLE_CAPACITY,
            record_bytes: WORD_BYTES,
            layout: AssemblyLayout::World,
        }),
        GeometryFamily::MobMeshlets => GeometryProgram::Expansion(ExpansionProgram {
            module: "mob_render.spv",
            prepare: c"prepare_mob_triangles",
            expand: c"expand_mob_triangles",
            finalize: c"finalize_mob_triangles",
            vertex: c"mob_triangle_vertex",
            primitive: ListPrimitive::Triangles,
            capacity: MOB_TRIANGLE_CAPACITY,
            record_bytes: WORD_BYTES,
            layout: AssemblyLayout::Pipeline,
        }),
        GeometryFamily::FluidSurface => GeometryProgram::Expansion(ExpansionProgram {
            module: "fluid_render.spv",
            prepare: c"prepare_fluid_faces",
            expand: c"expand_fluid_faces",
            finalize: c"finalize_fluid_faces",
            vertex: c"fluid_face_vertex",
            primitive: ListPrimitive::Quads,
            capacity: FLUID_FACE_CAPACITY,
            record_bytes: 4 * WORD_BYTES,
            layout: AssemblyLayout::World,
        }),
        GeometryFamily::FluidMacro => GeometryProgram::Expansion(ExpansionProgram {
            module: "fluid_render.spv",
            prepare: c"prepare_macro_water_quads",
            expand: c"expand_macro_water_quads",
            finalize: c"finalize_macro_water_quads",
            vertex: c"macro_water_quad_vertex",
            primitive: ListPrimitive::Quads,
            capacity: MACRO_WATER_QUAD_CAPACITY,
            record_bytes: 4 * WORD_BYTES,
            layout: AssemblyLayout::World,
        }),
        GeometryFamily::RiverFalls => GeometryProgram::Expansion(ExpansionProgram {
            module: "fluid_render.spv",
            prepare: c"prepare_river_fall_quads",
            expand: c"expand_river_fall_quads",
            finalize: c"finalize_river_fall_quads",
            vertex: c"river_fall_face_vertex",
            primitive: ListPrimitive::Quads,
            capacity: RIVER_FALL_QUAD_CAPACITY,
            record_bytes: WORD_BYTES,
            layout: AssemblyLayout::World,
        }),
        GeometryFamily::MobProxies => GeometryProgram::Shape(ShapeProgram {
            vertex: c"mob_proxy_shape_vertex",
            vertices_per_group: MOB_PROXY_VERTICES,
        }),
        GeometryFamily::Subvoxels => GeometryProgram::Shape(ShapeProgram {
            vertex: c"subvoxel_shape_vertex",
            vertices_per_group: 0,
        }),
        GeometryFamily::FluidDroplets => GeometryProgram::Shape(ShapeProgram {
            vertex: c"fluid_droplet_vertex",
            vertices_per_group: 0,
        }),
        GeometryFamily::Particles => GeometryProgram::Shape(ShapeProgram {
            vertex: c"particle_shape_vertex",
            vertices_per_group: 0,
        }),
        GeometryFamily::DistantFluid => GeometryProgram::NeverDrawn,
    }
}

fn vertex_module_name(entry_point: &CStr) -> String {
    format!("{}.vertex.spv", entry_point.to_string_lossy())
}

fn list_queue((family, variant): ExpansionKey) -> Option<DrawQueue> {
    let is_translucent = variant == GeometryVariant::Translucent;
    match family {
        GeometryFamily::Terrain if is_translucent => Some(DrawQueue::TranslucentFaces),
        GeometryFamily::Terrain => Some(DrawQueue::TerrainFaces),
        GeometryFamily::DistantTerrain => Some(DrawQueue::CoarseFaces),
        GeometryFamily::HeavyMeshlets if is_translucent => Some(DrawQueue::TranslucentTriangles),
        GeometryFamily::HeavyMeshlets => Some(DrawQueue::HeavyTriangles),
        GeometryFamily::MobMeshlets => Some(DrawQueue::MobTriangles),
        GeometryFamily::FluidSurface => Some(DrawQueue::FluidFaces),
        GeometryFamily::FluidMacro => Some(DrawQueue::MacroWaterQuads),
        GeometryFamily::RiverFalls => Some(DrawQueue::RiverFallQuads),
        GeometryFamily::MobProxies
        | GeometryFamily::Subvoxels
        | GeometryFamily::DistantFluid
        | GeometryFamily::FluidDroplets
        | GeometryFamily::Particles => None,
    }
}

fn list_bytes(program: &ExpansionProgram) -> usize {
    RECORDS_OFFSET + program.capacity * program.record_bytes
}

fn phase_index(variant: GeometryVariant) -> usize {
    usize::from(variant == GeometryVariant::SecondPhase)
}

fn commands_offset(variant: GeometryVariant) -> vk::DeviceSize {
    (GEOMETRY_LIST_STATE_WORDS * WORD_BYTES
        + phase_index(variant) * GEOMETRY_LIST_DRAW_MAXIMUM * COMMAND_BYTES) as vk::DeviceSize
}

fn draw_count_offset(variant: GeometryVariant) -> vk::DeviceSize {
    ((GEOMETRY_LIST_DRAW_COUNT_WORD + phase_index(variant)) * WORD_BYTES) as vk::DeviceSize
}

fn quad_indices() -> Vec<u16> {
    (0..GEOMETRY_LIST_QUADS_PER_DRAW)
        .flat_map(|quad| QUAD_INDICES.map(|index| (quad * VERTICES_PER_QUAD) as u16 + index))
        .collect()
}

fn create_quad_indices(gpu: &GpuContext) -> ash::prelude::VkResult<GpuBuffer> {
    let index_values = quad_indices();
    let index_bytes: &[u8] = bytemuck::cast_slice(&index_values);
    let indices = GpuBuffer::create(
        gpu,
        index_bytes.len() as vk::DeviceSize,
        vk::BufferUsageFlags::INDEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
    )?;
    upload_bytes_to_device_buffer_graphics(
        gpu,
        gpu.frames[0].command_buffer,
        index_bytes,
        indices.handle,
    )?;
    Ok(indices)
}

fn record_expansions(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    frame_graph: &FrameGraph,
    expansions: &[RecordedExpansion],
) {
    let bind = |expansion: &RecordedExpansion, pipeline| {
        (expansion.bind)(
            device,
            command_buffer,
            buffer_address(device, frame_graph, expansion.list),
        );
        // SAFETY: gravado dentro do passe de montagem, com o layout e as constantes ligados acima.
        unsafe {
            device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        }
    };
    for expansion in expansions {
        bind(expansion, expansion.pipelines.prepare);
        // SAFETY: as constantes e os descritores do preparo foram ligados por `bind`.
        unsafe { device.cmd_dispatch(command_buffer, 1, 1, 1) };
    }
    record_state_barrier(device, command_buffer);
    for expansion in expansions {
        bind(expansion, expansion.pipelines.expand);
        // SAFETY: o preparo gravou o comando de despacho e a barreira anterior o tornou visível.
        unsafe {
            device.cmd_dispatch_indirect(
                command_buffer,
                frame_graph.vk_buffer(expansion.list),
                (GEOMETRY_LIST_DISPATCH_WORD * WORD_BYTES) as vk::DeviceSize,
            );
        }
    }
    record_state_barrier(device, command_buffer);
    for expansion in expansions {
        bind(expansion, expansion.pipelines.finalize);
        // SAFETY: as constantes e os descritores do fechamento foram ligados por `bind`.
        unsafe { device.cmd_dispatch(command_buffer, 1, 1, 1) };
    }
}

fn record_state_barrier(device: &ash::Device, command_buffer: vk::CommandBuffer) {
    let barrier = [vk::MemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
        .src_access_mask(
            vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE,
        )
        .dst_stage_mask(
            vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::DRAW_INDIRECT,
        )
        .dst_access_mask(
            vk::AccessFlags2::SHADER_STORAGE_READ
                | vk::AccessFlags2::SHADER_STORAGE_WRITE
                | vk::AccessFlags2::INDIRECT_COMMAND_READ,
        )];
    let dependency = vk::DependencyInfo::default().memory_barriers(&barrier);
    // SAFETY: gravado fora de renderização, entre despachos do mesmo passe.
    unsafe { device.cmd_pipeline_barrier2(command_buffer, &dependency) };
}

fn create_assembly_pipeline(
    gpu: &GpuContext,
    module: vk::ShaderModule,
    entry_point: &CStr,
    layout: vk::PipelineLayout,
    variant: GeometryVariant,
) -> ash::prelude::VkResult<vk::Pipeline> {
    let constants = SpecializationConstants::new(variant.specialization());
    let specialization = constants.info();
    let stage = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::COMPUTE)
        .module(module)
        .name(entry_point)
        .specialization_info(&specialization);
    let create_info = vk::ComputePipelineCreateInfo::default()
        .stage(stage)
        .layout(layout);
    // SAFETY: módulo, layout e especialização ficam vivos durante a criação.
    let pipelines = unsafe {
        gpu.device
            .create_compute_pipelines(gpu.pipeline_cache.handle, &[create_info], None)
            .map_err(|(_, error)| error)?
    };
    Ok(pipelines[0])
}

#[cfg(test)]
mod tests {
    use vox_framegraph::reflect_spirv;

    use super::*;
    use crate::voxel_types::{
        FLUID_DROPLET_DRAW_WORD, PARTICLE_DRAW_WORD, SUBVOXEL_DRAW_WORD,
        SUBVOXEL_INDIRECT_COMMAND_WORDS,
    };

    #[test]
    fn geometry_list_layout_matches_the_shader() {
        let constants = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../src/assets/shaders/lib/constants.slang"),
        )
        .expect("constants.slang deve existir");
        for (name, value) in [
            ("GEOMETRY_LIST_DISPATCH_WORD", GEOMETRY_LIST_DISPATCH_WORD),
            (
                "GEOMETRY_LIST_DRAW_COUNT_WORD",
                GEOMETRY_LIST_DRAW_COUNT_WORD,
            ),
            ("GEOMETRY_LIST_STATE_WORDS", GEOMETRY_LIST_STATE_WORDS),
            ("GEOMETRY_LIST_PHASES", GEOMETRY_LIST_PHASES),
            ("GEOMETRY_LIST_DRAW_MAXIMUM", GEOMETRY_LIST_DRAW_MAXIMUM),
            ("GEOMETRY_LIST_COMMAND_WORDS", GEOMETRY_LIST_COMMAND_WORDS),
            ("GEOMETRY_LIST_QUADS_PER_DRAW", GEOMETRY_LIST_QUADS_PER_DRAW),
            ("TERRAIN_FACE_CAPACITY", TERRAIN_FACE_CAPACITY),
            ("COARSE_FACE_CAPACITY", COARSE_FACE_CAPACITY),
            ("HEAVY_TRIANGLE_CAPACITY", HEAVY_TRIANGLE_CAPACITY),
            ("MOB_TRIANGLE_CAPACITY", MOB_TRIANGLE_CAPACITY),
            ("FLUID_FACE_CAPACITY", FLUID_FACE_CAPACITY),
            ("MACRO_WATER_QUAD_CAPACITY", MACRO_WATER_QUAD_CAPACITY),
            ("RIVER_FALL_QUAD_CAPACITY", RIVER_FALL_QUAD_CAPACITY),
            ("SUBVOXEL_DRAW_WORD", SUBVOXEL_DRAW_WORD),
            ("PARTICLE_DRAW_WORD", PARTICLE_DRAW_WORD),
            ("FLUID_DROPLET_DRAW_WORD", FLUID_DROPLET_DRAW_WORD),
        ] {
            let declared = constants
                .lines()
                .filter_map(|line| line.strip_prefix("static const uint "))
                .filter_map(|line| line.split_once('='))
                .find(|(declared_name, _)| declared_name.trim() == name)
                .map(|(_, text)| text.trim().trim_end_matches([';', 'u']).to_string());
            assert_eq!(declared, Some(value.to_string()), "{name}");
        }
        assert_eq!(SUBVOXEL_DRAW_WORD + 3 * 4, SUBVOXEL_INDIRECT_COMMAND_WORDS);
    }

    #[test]
    fn quad_indices_fit_in_sixteen_bits() {
        let indices = quad_indices();
        assert_eq!(indices.len(), GEOMETRY_LIST_QUADS_PER_DRAW * 6);
        assert_eq!(indices[6..12], [4, 5, 6, 4, 6, 7]);
        assert_eq!(indices.last(), Some(&u16::MAX));
    }

    #[test]
    fn every_family_finds_its_entries_in_modules_without_mesh_shader() {
        let shader_directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin");
        for family in GeometryFamily::ALL {
            let (mut modules, vertex) = match geometry_program(family) {
                GeometryProgram::Expansion(program) => (
                    vec![(
                        program.module.to_string(),
                        vec![program.prepare, program.expand, program.finalize],
                    )],
                    program.vertex,
                ),
                GeometryProgram::Shape(program) => (Vec::new(), program.vertex),
                GeometryProgram::NeverDrawn => {
                    assert_eq!(family, GeometryFamily::DistantFluid);
                    continue;
                }
            };
            modules.push((vertex_module_name(vertex), vec![vertex]));
            for (module, entries) in modules {
                let path = shader_directory.join(module);
                let bytes = std::fs::read(&path)
                    .unwrap_or_else(|error| panic!("{} deve existir: {error}", path.display()));
                let summary = reflect_spirv(&bytes).expect("reflexao do modulo");
                assert!(!summary.requires_mesh_shader, "{family:?}");
                for entry in entries {
                    let name = entry.to_string_lossy();
                    assert!(
                        summary.entry_point_names.iter().any(|found| *found == name),
                        "{family:?} sem {name}"
                    );
                }
            }
        }
    }

    #[test]
    fn lists_hold_whole_records_and_fit_their_draws() {
        for family in GeometryFamily::ALL {
            let program = match geometry_program(family) {
                GeometryProgram::Expansion(program) => program,
                _ => {
                    assert_eq!(list_queue((family, GeometryVariant::FirstPhase)), None);
                    continue;
                }
            };
            assert!(
                list_queue((family, GeometryVariant::FirstPhase)).is_some(),
                "{family:?}"
            );
            assert!(RECORDS_OFFSET.is_multiple_of(program.record_bytes));
            if program.primitive == ListPrimitive::Quads {
                assert!(
                    program.capacity <= GEOMETRY_LIST_DRAW_MAXIMUM * GEOMETRY_LIST_QUADS_PER_DRAW,
                    "{family:?}"
                );
            }
        }
    }

    #[test]
    fn opaque_lists_stay_under_the_memory_ceiling() {
        let first_phase: usize = [
            GeometryFamily::Terrain,
            GeometryFamily::DistantTerrain,
            GeometryFamily::HeavyMeshlets,
        ]
        .into_iter()
        .filter_map(|family| match geometry_program(family) {
            GeometryProgram::Expansion(program) => Some(list_bytes(&program)),
            _ => None,
        })
        .sum();
        assert!(first_phase < 64 * 1024 * 1024);
    }
}
