use super::*;
use crate::voxel_types::MobPushConstants;

pub(super) type GeometryQueues = (Vec<ResourceHandle>, ResourceHandle);

#[derive(Clone, Copy)]
pub(super) struct AssemblyContext {
    pub(super) gpu: usize,
    pub(super) voxel_gpu: usize,
    pub(super) voxel_hiz: usize,
    pub(super) dynamic_offsets: [u32; 2],
    pub(super) rt_globals_offset: vk::DeviceSize,
    pub(super) hiz_globals_offset: vk::DeviceSize,
    pub(super) frame_slot: u32,
}

#[derive(Clone, Copy)]
pub(super) struct OpaqueDraws {
    pub(super) full: Option<(GeometryDraw, GeometryDraw)>,
    pub(super) coarse: Option<GeometryDraw>,
}

#[derive(Clone, Copy)]
pub(super) struct FluidDraws {
    pub(super) macro_water: GeometryDraw,
    pub(super) river_falls: Option<GeometryDraw>,
    pub(super) surface: Option<GeometryDraw>,
}

#[derive(Clone, Default)]
pub(super) struct OpaqueSources {
    full: Option<(GeometrySources, GeometrySources)>,
    coarse: Option<GeometrySources>,
}

pub(super) struct OpaqueRequest<'a> {
    pub(super) variant: GeometryVariant,
    pub(super) pass_name: &'static str,
    pub(super) telemetry_tag: u32,
    pub(super) terrain: Option<GeometryQueues>,
    pub(super) heavy: Option<GeometryQueues>,
    pub(super) coarse: Option<GeometryQueues>,
    pub(super) previous: Option<&'a OpaqueSources>,
    pub(super) world: Vec<ResourceHandle>,
    pub(super) push_constants: VoxelPushConstants,
    pub(super) coarse_push_constants: VoxelPushConstants,
    pub(super) context: AssemblyContext,
    pub(super) records_usage: bool,
}

#[derive(Clone)]
pub(super) struct FluidSources {
    macro_water: GeometrySources,
    river_falls: Option<GeometrySources>,
    surface: Option<GeometrySources>,
}

pub(super) struct FluidRequest {
    pub(super) surface_queue: Option<ResourceHandle>,
    pub(super) has_river_falls: bool,
    pub(super) world: Vec<ResourceHandle>,
    pub(super) push_constants: VoxelPushConstants,
    pub(super) context: AssemblyContext,
}

impl AssemblyContext {
    pub(super) fn bind_world(self, push_constants: VoxelPushConstants) -> AssemblyBinder {
        Box::new(move |device, command_buffer, address| {
            // SAFETY: os ponteiros vêm das referências do quadro, vivas até o grafo terminar de gravar.
            let (gpu, voxel_gpu, voxel_hiz) = unsafe {
                (
                    &*(self.gpu as *const GpuContext),
                    &*(self.voxel_gpu as *const VoxelGpu),
                    &*(self.voxel_hiz as *const VoxelHiZ),
                )
            };
            bind_compute_and_push_rt_globals(
                device,
                command_buffer,
                gpu,
                voxel_gpu,
                self.dynamic_offsets,
                self.rt_globals_offset,
                &push_constants.with_geometry_address(address),
            );
            push_hiz_descriptors(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                gpu.compute_pipeline_layout,
                gpu,
                voxel_gpu,
                voxel_hiz,
                self.hiz_globals_offset,
            );
        })
    }

    pub(super) fn bind_mobs(self, mob_push: MobPushConstants) -> AssemblyBinder {
        Box::new(move |device, command_buffer, address| {
            // SAFETY: os ponteiros vêm das referências do quadro, vivas até o grafo terminar de gravar.
            let (gpu, voxel_gpu) = unsafe {
                (
                    &*(self.gpu as *const GpuContext),
                    &*(self.voxel_gpu as *const VoxelGpu),
                )
            };
            let mob_push = MobPushConstants {
                geometry_address: address,
                ..mob_push
            };
            // SAFETY: o layout dos mobs declara as constantes para compute e para o desenho.
            unsafe {
                device.cmd_push_constants(
                    command_buffer,
                    voxel_gpu.mob_pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE | gpu.geometry.kind().draw_shader_stages(),
                    0,
                    bytemuck::bytes_of(&mob_push),
                );
            }
        })
    }

    pub(super) fn usage_recorder(self) -> UsageRecorder {
        Box::new(move |device, command_buffer, lists| {
            // SAFETY: o ponteiro vem da referência do quadro, viva até o grafo terminar de gravar.
            let voxel_gpu = unsafe { &*(self.voxel_gpu as *const VoxelGpu) };
            voxel_gpu.queue_usage.record_geometry_lists(
                device,
                command_buffer,
                self.frame_slot,
                lists,
            );
        })
    }
}

impl OpaqueSources {
    pub(super) fn declare(
        geometry: &dyn GeometryPipeline,
        graph: &mut FrameGraph,
        request: OpaqueRequest,
    ) -> Self {
        let previous = request.previous.cloned().unwrap_or_default();
        let (previous_terrain, previous_heavy) = previous.full.unzip();
        let has_full = request.terrain.is_some() && request.heavy.is_some();
        let has_coarse = request.coarse.is_some();
        let expansions = [
            (
                GeometryFamily::Terrain,
                request.terrain,
                previous_terrain,
                request.push_constants,
            ),
            (
                GeometryFamily::HeavyMeshlets,
                request.heavy,
                previous_heavy,
                request.push_constants,
            ),
            (
                GeometryFamily::DistantTerrain,
                request.coarse,
                previous.coarse,
                request.coarse_push_constants,
            ),
        ]
        .into_iter()
        .filter_map(|(family, queues, previous, push_constants)| {
            let (storage, indirect) = queues?;
            Some(GeometryExpansion {
                family,
                variant: request.variant,
                sources: GeometrySources {
                    storage,
                    indirect: vec![indirect],
                    expanded: previous.and_then(|sources| sources.expanded),
                },
                bind: request.context.bind_world(push_constants),
            })
        })
        .collect();
        let mut sources = geometry
            .declare_assembly(
                graph,
                GeometryAssembly {
                    pass_name: request.pass_name,
                    telemetry_tag: request.telemetry_tag,
                    expansions,
                    world: request.world,
                    record_usage: request
                        .records_usage
                        .then(|| request.context.usage_recorder()),
                },
            )
            .into_iter();
        Self {
            full: has_full.then(|| {
                (
                    sources.next().unwrap_or_default(),
                    sources.next().unwrap_or_default(),
                )
            }),
            coarse: has_coarse.then(|| sources.next().unwrap_or_default()),
        }
    }

    pub(super) fn read_by(&self, graph: &mut FrameGraph, draw_pass: PassHandle) {
        for sources in self
            .full
            .iter()
            .flat_map(|(terrain, heavy)| [terrain, heavy])
            .chain(&self.coarse)
        {
            sources.read_by(graph, draw_pass);
        }
    }

    pub(super) fn draws(
        &self,
        device: &ash::Device,
        graph: &FrameGraph,
        variant: GeometryVariant,
        direct: [GeometryDraw; 3],
    ) -> OpaqueDraws {
        let [terrain_draw, heavy_draw, coarse_draw] = direct;
        OpaqueDraws {
            full: self.full.as_ref().map(|(terrain, heavy)| {
                (
                    terrain.draw(device, graph, variant, terrain_draw),
                    heavy.draw(device, graph, variant, heavy_draw),
                )
            }),
            coarse: self
                .coarse
                .as_ref()
                .map(|coarse| coarse.draw(device, graph, variant, coarse_draw)),
        }
    }
}

impl FluidSources {
    pub(super) fn declare(
        geometry: &dyn GeometryPipeline,
        graph: &mut FrameGraph,
        request: FluidRequest,
    ) -> Self {
        let has_surface = request.surface_queue.is_some();
        let expansion = |family, queue: Option<ResourceHandle>| GeometryExpansion {
            family,
            variant: GeometryVariant::FirstPhase,
            sources: GeometrySources {
                storage: queue.into_iter().collect(),
                indirect: queue.into_iter().collect(),
                expanded: None,
            },
            bind: request.context.bind_world(request.push_constants),
        };
        let expansions = [
            Some(expansion(GeometryFamily::FluidMacro, None)),
            request
                .has_river_falls
                .then(|| expansion(GeometryFamily::RiverFalls, None)),
            request
                .surface_queue
                .map(|queue| expansion(GeometryFamily::FluidSurface, Some(queue))),
        ]
        .into_iter()
        .flatten()
        .collect();
        let mut sources = geometry
            .declare_assembly(
                graph,
                GeometryAssembly {
                    pass_name: "expand_fluid",
                    telemetry_tag: TELEMETRY_TAG_EXPAND_FLUID,
                    expansions,
                    world: request.world,
                    record_usage: Some(request.context.usage_recorder()),
                },
            )
            .into_iter();
        Self {
            macro_water: sources.next().unwrap_or_default(),
            river_falls: request
                .has_river_falls
                .then(|| sources.next().unwrap_or_default()),
            surface: has_surface.then(|| sources.next().unwrap_or_default()),
        }
    }

    pub(super) fn read_by(&self, graph: &mut FrameGraph, draw_pass: PassHandle) {
        for sources in std::iter::once(&self.macro_water)
            .chain(&self.river_falls)
            .chain(&self.surface)
        {
            sources.read_by(graph, draw_pass);
        }
    }

    pub(super) fn draws(
        &self,
        device: &ash::Device,
        graph: &FrameGraph,
        macro_water: GeometryDraw,
        river_falls: GeometryDraw,
        surface: GeometryDraw,
    ) -> FluidDraws {
        let draw = |sources: &GeometrySources, direct| {
            sources.draw(device, graph, GeometryVariant::FirstPhase, direct)
        };
        FluidDraws {
            macro_water: draw(&self.macro_water, macro_water),
            river_falls: self
                .river_falls
                .as_ref()
                .map(|sources| draw(sources, river_falls)),
            surface: self.surface.as_ref().map(|sources| draw(sources, surface)),
        }
    }
}

pub(super) fn opaque_queue_draws(
    voxel_gpu: &VoxelGpu,
    state_offsets: [vk::DeviceSize; 3],
    indirect_word: usize,
) -> [GeometryDraw; 3] {
    let [full_offset, heavy_offset, coarse_offset] =
        state_offsets.map(|offset| offset + (indirect_word * size_of::<u32>()) as vk::DeviceSize);
    [
        queue_draw(voxel_gpu.work_queue.handle, full_offset),
        queue_draw(voxel_gpu.heavy_queue_state.handle, heavy_offset),
        queue_draw(voxel_gpu.coarse_work_queue.handle, coarse_offset),
    ]
}

pub(super) fn subvoxel_draw_offset(mode: usize) -> vk::DeviceSize {
    let words = size_of::<vk::DrawIndirectCommand>() / size_of::<u32>();
    ((SUBVOXEL_DRAW_WORD + mode * words) * size_of::<u32>()) as vk::DeviceSize
}

pub(super) fn queue_draw(buffer: vk::Buffer, groups_offset: vk::DeviceSize) -> GeometryDraw {
    GeometryDraw::Indirect {
        buffer,
        groups_offset,
        vertices_offset: groups_offset,
    }
}
