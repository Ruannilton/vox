use std::ffi::CStr;
use std::path::Path;

use ash::vk;
use parking_lot::Mutex;
use vox_framegraph::{
    BufferDesc, FrameGraph, GeometryPipelineKind, QueueType, ResourceUsage, buffer_address,
};

use super::{
    AssemblyDispatch, AssemblyGroups, GeometryDraw, GeometryFamily, GeometryPhase,
    GeometryPipeline, GeometryPipelineDescription, GeometrySources, GeometryTarget,
    MeshShaderGeometry, PhasedAssembly, TerrainFaceDraw, create_geometry_pipeline,
};
use crate::voxel_gpu_pipelines::load_shader_module;
use crate::voxel_types::{
    TERRAIN_FACE_CAPACITY, TERRAIN_FACE_COMMAND_WORDS, TERRAIN_FACE_DISPATCH_WORD,
    TERRAIN_FACE_DRAW_COUNT_WORD, TERRAIN_FACE_DRAW_MAXIMUM, TERRAIN_FACE_STATE_WORDS,
    TERRAIN_FACES_PER_DRAW, VoxelPushConstants,
};
use crate::vulkan::{GpuBuffer, GpuContext, upload_bytes_to_device_buffer_graphics};

const TERRAIN_MODULE: &str = "terrain_faces.spv";
const PHASE_CONSTANT: u32 = 0;
const INDEXED_CONSTANT: u32 = 3;
const WORD_BYTES: usize = size_of::<u32>();
const RECORD_BYTES: usize = 2 * WORD_BYTES;
const COMMAND_BYTES: usize = TERRAIN_FACE_COMMAND_WORDS * WORD_BYTES;
const RECORDS_OFFSET: usize =
    TERRAIN_FACE_STATE_WORDS * WORD_BYTES + 2 * TERRAIN_FACE_DRAW_MAXIMUM * COMMAND_BYTES;
const BUFFER_BYTES: usize = RECORDS_OFFSET + TERRAIN_FACE_CAPACITY * RECORD_BYTES;
const QUAD_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];
const VERTICES_PER_QUAD: usize = 4;

pub(crate) struct ComputeTerrainGeometry {
    device: ash::Device,
    graphics_layout: vk::PipelineLayout,
    mesh_shader: MeshShaderGeometry,
    face_draw: TerrainFaceDraw,
    resources: Mutex<Option<TerrainResources>>,
}

struct TerrainResources {
    phases: [PhasePipelines; 2],
    indices: GpuBuffer,
}

#[derive(Clone, Copy)]
struct PhasePipelines {
    prepare: vk::Pipeline,
    expand: vk::Pipeline,
    finalize: vk::Pipeline,
}

// SAFETY: o buffer de índices só existe na placa (`mapped_ptr` nulo) e é destruído uma vez, com a GPU parada.
unsafe impl Send for TerrainResources {}

impl ComputeTerrainGeometry {
    pub(crate) fn new(
        device: ash::Device,
        graphics_layout: vk::PipelineLayout,
        mesh_shader: MeshShaderGeometry,
        face_draw: TerrainFaceDraw,
    ) -> Self {
        Self {
            device,
            graphics_layout,
            mesh_shader,
            face_draw,
            resources: Mutex::new(None),
        }
    }

    fn indexed_constant(&self) -> (u32, u32) {
        (
            INDEXED_CONSTANT,
            u32::from(self.face_draw == TerrainFaceDraw::Indexed),
        )
    }

    fn ensure_resources(
        &self,
        gpu: &GpuContext,
        module: vk::ShaderModule,
    ) -> ash::prelude::VkResult<()> {
        let mut resources = self.resources.lock();
        if resources.is_some() {
            return Ok(());
        }
        let create_phase = |phase: GeometryPhase| -> ash::prelude::VkResult<PhasePipelines> {
            let specialization = [
                (PHASE_CONSTANT, phase_index(phase) as u32),
                self.indexed_constant(),
            ];
            let create = |entry| create_specialized_compute(gpu, module, entry, &specialization);
            Ok(PhasePipelines {
                prepare: create(c"prepare_terrain_faces")?,
                expand: create(c"expand_terrain_faces")?,
                finalize: create(c"finalize_terrain_faces")?,
            })
        };
        let phases = [
            create_phase(GeometryPhase::First)?,
            create_phase(GeometryPhase::Second)?,
        ];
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
        *resources = Some(TerrainResources { phases, indices });
        Ok(())
    }

    fn record_expanded_draw(
        &self,
        command_buffer: vk::CommandBuffer,
        buffer: vk::Buffer,
        address: vk::DeviceAddress,
        phase: GeometryPhase,
    ) {
        let resources = self.resources.lock();
        let Some(resources) = resources.as_ref() else {
            return;
        };
        let commands_offset = commands_offset(phase);
        // SAFETY: o chamador grava dentro do passe que declarou `buffer` como leitura indireta e de vértice.
        unsafe {
            self.device.cmd_push_constants(
                command_buffer,
                self.graphics_layout,
                self.kind().draw_shader_stages(),
                VoxelPushConstants::GEOMETRY_ADDRESS_OFFSET,
                bytemuck::bytes_of(&address),
            );
            match self.face_draw {
                TerrainFaceDraw::Indexed => {
                    self.device.cmd_bind_index_buffer(
                        command_buffer,
                        resources.indices.handle,
                        0,
                        vk::IndexType::UINT16,
                    );
                    self.device.cmd_draw_indexed_indirect_count(
                        command_buffer,
                        buffer,
                        commands_offset,
                        buffer,
                        draw_count_offset(phase),
                        TERRAIN_FACE_DRAW_MAXIMUM as u32,
                        COMMAND_BYTES as u32,
                    );
                }
                TerrainFaceDraw::Unindexed => self.device.cmd_draw_indirect(
                    command_buffer,
                    buffer,
                    commands_offset,
                    1,
                    COMMAND_BYTES as u32,
                ),
            }
        }
    }
}

impl GeometryPipeline for ComputeTerrainGeometry {
    fn kind(&self) -> GeometryPipelineKind {
        GeometryPipelineKind::ComputeTerrain
    }

    fn create_pipeline(
        &self,
        gpu: &GpuContext,
        shader_directory: &Path,
        description: &GeometryPipelineDescription,
    ) -> ash::prelude::VkResult<vk::Pipeline> {
        let is_opaque_terrain = description.family == GeometryFamily::Terrain
            && description.target == GeometryTarget::GBuffer;
        if !is_opaque_terrain {
            return self
                .mesh_shader
                .create_pipeline(gpu, shader_directory, description);
        }
        let module = load_shader_module(&gpu.device, &shader_directory.join(TERRAIN_MODULE))?;
        let pipeline = self.ensure_resources(gpu, module).and_then(|()| {
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(module)
                .name(c"terrain_face_vertex");
            let specialization = [self.indexed_constant()];
            let description = GeometryPipelineDescription {
                specialization: &specialization,
                ..*description
            };
            create_geometry_pipeline(gpu, &description, stage)
        });
        // SAFETY: a criação dos pipelines já terminou e nada mais usa `module`.
        unsafe { gpu.device.destroy_shader_module(module, None) };
        pipeline
    }

    fn declare_assembly(
        &self,
        graph: &mut FrameGraph,
        family: GeometryFamily,
        sources: GeometrySources,
    ) -> GeometrySources {
        self.mesh_shader.declare_assembly(graph, family, sources)
    }

    fn declare_phased_assembly(
        &self,
        graph: &mut FrameGraph,
        assembly: PhasedAssembly,
    ) -> GeometrySources {
        let PhasedAssembly {
            phase,
            sources,
            world,
            telemetry_tag,
            record,
            ..
        } = assembly;
        let Some(pipelines) = self
            .resources
            .lock()
            .as_ref()
            .map(|resources| resources.phases[phase_index(phase)])
        else {
            return sources;
        };
        let faces = sources.expanded.unwrap_or_else(|| {
            graph.create_buffer(
                "terrain_faces",
                BufferDesc {
                    size: BUFFER_BYTES as vk::DeviceSize,
                    usage: vk::BufferUsageFlags::STORAGE_BUFFER
                        | vk::BufferUsageFlags::INDIRECT_BUFFER
                        | vk::BufferUsageFlags::TRANSFER_SRC,
                },
                u32::MAX,
            )
        });
        let pass = graph.add_pass(
            match phase {
                GeometryPhase::First => "expand_geometry_p1",
                GeometryPhase::Second => "expand_geometry_p2",
            },
            QueueType::Graphics,
            Some(Box::new(move |device, command_buffer, frame_graph| {
                let address = buffer_address(device, frame_graph, faces);
                let dispatch = |pipeline, groups| {
                    record(
                        device,
                        command_buffer,
                        AssemblyDispatch {
                            pipeline,
                            address,
                            groups,
                        },
                    );
                };
                dispatch(pipelines.prepare, AssemblyGroups::Direct(1));
                record_state_barrier(device, command_buffer);
                dispatch(
                    pipelines.expand,
                    AssemblyGroups::Indirect {
                        buffer: frame_graph.vk_buffer(faces),
                        offset: (TERRAIN_FACE_DISPATCH_WORD * WORD_BYTES) as vk::DeviceSize,
                    },
                );
                record_state_barrier(device, command_buffer);
                dispatch(pipelines.finalize, AssemblyGroups::Direct(1));
            })),
            false,
            telemetry_tag,
        );
        for handle in sources.storage.into_iter().chain(world) {
            let _ = graph.read(pass, handle, ResourceUsage::ComputeRead);
        }
        let faces = match phase {
            GeometryPhase::First => graph.write(pass, faces, ResourceUsage::ComputeReadWrite),
            GeometryPhase::Second => graph.read_write(pass, faces, ResourceUsage::ComputeReadWrite),
        };
        GeometrySources {
            storage: vec![faces],
            indirect: vec![faces],
            expanded: Some(faces),
        }
    }

    fn destroy(&self, gpu: &GpuContext) {
        let Some(mut resources) = self.resources.lock().take() else {
            return;
        };
        for phase in resources.phases {
            for pipeline in [phase.prepare, phase.expand, phase.finalize] {
                // SAFETY: o chamador já esperou a GPU terminar e os pipelines pertencem a este módulo.
                unsafe { gpu.device.destroy_pipeline(pipeline, None) };
            }
        }
        resources.indices.destroy(gpu);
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
                phase,
            } => self.record_expanded_draw(command_buffer, buffer, address, phase),
            _ => self.mesh_shader.record_draw(command_buffer, family, draw),
        }
    }
}

fn phase_index(phase: GeometryPhase) -> usize {
    match phase {
        GeometryPhase::First => 0,
        GeometryPhase::Second => 1,
    }
}

fn commands_offset(phase: GeometryPhase) -> vk::DeviceSize {
    (TERRAIN_FACE_STATE_WORDS * WORD_BYTES
        + phase_index(phase) * TERRAIN_FACE_DRAW_MAXIMUM * COMMAND_BYTES) as vk::DeviceSize
}

fn draw_count_offset(phase: GeometryPhase) -> vk::DeviceSize {
    ((TERRAIN_FACE_DRAW_COUNT_WORD + phase_index(phase)) * WORD_BYTES) as vk::DeviceSize
}

fn quad_indices() -> Vec<u16> {
    (0..TERRAIN_FACES_PER_DRAW)
        .flat_map(|quad| QUAD_INDICES.map(|index| (quad * VERTICES_PER_QUAD) as u16 + index))
        .collect()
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

fn create_specialized_compute(
    gpu: &GpuContext,
    module: vk::ShaderModule,
    entry_point: &CStr,
    specialization: &[(u32, u32); 2],
) -> ash::prelude::VkResult<vk::Pipeline> {
    let map_entries = [0usize, 1].map(|index| {
        vk::SpecializationMapEntry::default()
            .constant_id(specialization[index].0)
            .offset((index * WORD_BYTES) as u32)
            .size(WORD_BYTES)
    });
    let values = specialization.map(|(_, value)| value);
    let specialization_info = vk::SpecializationInfo::default()
        .map_entries(&map_entries)
        .data(bytemuck::cast_slice(&values));
    let stage = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::COMPUTE)
        .module(module)
        .name(entry_point)
        .specialization_info(&specialization_info);
    let create_info = vk::ComputePipelineCreateInfo::default()
        .stage(stage)
        .layout(gpu.compute_pipeline_layout);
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
    use super::*;

    #[test]
    fn terrain_face_layout_matches_the_shader() {
        let constants = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../src/assets/shaders/lib/constants.slang"),
        )
        .expect("constants.slang deve existir");
        for (name, value) in [
            ("TERRAIN_FACE_CAPACITY", TERRAIN_FACE_CAPACITY),
            ("TERRAIN_FACES_PER_DRAW", TERRAIN_FACES_PER_DRAW),
            ("TERRAIN_FACE_COMMAND_WORDS", TERRAIN_FACE_COMMAND_WORDS),
            ("TERRAIN_FACE_DISPATCH_WORD", TERRAIN_FACE_DISPATCH_WORD),
            ("TERRAIN_FACE_DRAW_COUNT_WORD", TERRAIN_FACE_DRAW_COUNT_WORD),
            ("TERRAIN_FACE_STATE_WORDS", TERRAIN_FACE_STATE_WORDS),
        ] {
            let declared = constants
                .lines()
                .filter_map(|line| line.strip_prefix("static const uint "))
                .filter_map(|line| line.split_once('='))
                .find(|(declared_name, _)| declared_name.trim() == name)
                .map(|(_, text)| text.trim().trim_end_matches([';', 'u']).to_string());
            assert_eq!(declared, Some(value.to_string()), "{name}");
        }
        assert!(RECORDS_OFFSET.is_multiple_of(RECORD_BYTES));
        assert!(BUFFER_BYTES < 64 * 1024 * 1024);
    }

    #[test]
    fn quad_indices_fit_in_sixteen_bits() {
        let indices = quad_indices();
        assert_eq!(indices.len(), TERRAIN_FACES_PER_DRAW * 6);
        assert_eq!(indices[6..12], [4, 5, 6, 4, 6, 7]);
        assert_eq!(indices.last(), Some(&u16::MAX));
    }
}
