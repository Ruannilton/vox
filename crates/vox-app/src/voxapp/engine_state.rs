use std::path::{Path, PathBuf};
use std::sync::Arc;

use ash::vk::{self, Format};
use tracing::{error, info, warn};
use vox_engine::atmosphere::WorldAtmosphere;
use vox_engine::cli::CliOptions;
use vox_engine::config::Config;
#[cfg(debug_assertions)]
use vox_engine::debug::journal::vram_capture::VramCapture;
use vox_engine::gpu_crash_dump::GpuCrashDump;
use vox_engine::render_graph_bridge::RenderTargets;
use vox_engine::telemetry::Telemetry;
use vox_engine::voxel_assets::VoxelAssets;
use vox_engine::voxel_engine::VoxelEngine;
use vox_engine::voxel_entity_light::VoxelEntityLight;
use vox_engine::voxel_gpu::VoxelGpu;
use vox_engine::voxel_hiz::VoxelHiZ;
use vox_engine::voxel_rt::VoxelRt;
use vox_engine::voxel_sky_exposure::VoxelSkyExposure;
use vox_engine::voxel_surface_cache::VoxelSurfaceCache;
use vox_engine::vulkan::{GpuContext, SwapchainState};
use vox_framegraph::{FrameGraph, TransientPoolConfig, TransientResourcePool};
use vox_ui::{DEFAULT_MAX_ELEMENTS, UiSetup, UiSystem};
use winit::dpi::LogicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::ENGINE_VERSION;
use crate::voxapp::VoxApp;
use crate::voxapp::utils::effective_pack_path;

pub(crate) struct EngineState {
    pub(crate) window: Window,
    pub(crate) gpu: Arc<GpuContext>,
    pub(crate) swapchain: SwapchainState,
    pub(crate) voxel_assets: VoxelAssets,
    pub(crate) voxel_gpu: VoxelGpu,
    pub(crate) voxel_hiz: VoxelHiZ,
    pub(crate) voxel_entity_light: VoxelEntityLight,
    pub(crate) voxel_rt: VoxelRt,
    pub(crate) voxel_surface_cache: VoxelSurfaceCache,
    pub(crate) voxel_sky_exposure: VoxelSkyExposure,
    pub(crate) atmosphere: WorldAtmosphere,
    pub(crate) telemetry: Telemetry,
    pub(crate) gpu_crash_dump: GpuCrashDump,
    pub(crate) voxel_engine: VoxelEngine,
    pub(crate) render_targets: RenderTargets,
    pub(crate) transient_pool: TransientResourcePool,
    pub(crate) frame_graph: FrameGraph,
    pub(crate) ui_system: UiSystem,
    #[cfg(debug_assertions)]
    pub(crate) vram_capture: Option<VramCapture>,
}

impl EngineState {
    pub fn new(
        vox_app: &mut VoxApp,
        event_loop: &ActiveEventLoop,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let window = Self::init_window(event_loop)?;

        let gpu = Self::init_gpu(&window, &vox_app.config, &vox_app.cli, event_loop)?;

        vox_app.config = Self::choose_first_launch_quality(
            &gpu,
            &vox_app.config,
            &vox_app.config_path,
            vox_app.cli.replay_path.is_some(),
        );
        vox_app.active_feature_signature = vox_app.config.render_features.topology_signature();

        vox_app.config = Self::fit_config_to_memory(&gpu, &vox_app.config, event_loop)?;
        vox_app.active_streaming_signature = vox_app.config.streaming_pool_signature();

        let gpu_crash_dump = Self::init_gpu_crash_dump(&gpu)?;

        let swapchain = Self::init_swapchain(&window, &gpu, event_loop)?;

        let mut voxel_assets = Self::init_voxel_assets(&vox_app.config, &vox_app.cli, event_loop)?;
        #[cfg(debug_assertions)]
        vox_engine::debug::journal::record_loaded_content(&vox_app.config, &voxel_assets);

        if let Some(loaded_world) = vox_app.loaded_world.as_ref() {
            loaded_world.apply_seed(&mut voxel_assets.biomes.globals);
        }

        let voxel_gpu = Self::init_voxel_gpu(
            &gpu,
            &vox_app.config,
            &vox_app.shader_dir,
            swapchain.format,
            event_loop,
            &voxel_assets,
        )?;

        voxel_assets.release_upload_staging();

        let render_extent = resolve_render_extent(&swapchain, vox_app.config.render_scale_percent);

        let voxel_hiz = Self::init_voxel_hiz(
            &gpu,
            &vox_app.config,
            &vox_app.shader_dir,
            render_extent,
            event_loop,
        )?;

        let voxel_entity_light = Self::init_voxel_entity_light(
            &gpu,
            &vox_app.config,
            &vox_app.shader_dir,
            render_extent,
            event_loop,
        )?;

        let voxel_rt = Self::init_voxel_rt(
            &gpu,
            &vox_app.shader_dir,
            render_extent,
            vox_app.config.render_features.gi_wavefront_restir_active(),
            event_loop,
        )?;

        let voxel_surface_cache = Self::init_voxel_surface_cache(
            &gpu,
            &vox_app.shader_dir,
            vox_app.config.frames_in_flight,
            vox_app.config.render_features.gi_surface_cache_active(),
            event_loop,
        )?;

        let voxel_sky_exposure = Self::init_voxel_sky_exposure(
            &gpu,
            &vox_app.shader_dir,
            vox_app.config.render_features.sky_exposure_active(),
            event_loop,
        )?;

        let atmosphere = Self::init_atmosphere(
            &gpu,
            &vox_app.shader_dir,
            &vox_app.config,
            &voxel_assets,
            event_loop,
        )?;

        let telemetry = Self::init_telemetry(
            &gpu,
            &vox_app.config,
            vox_app.telemetry_dir.clone(),
            event_loop,
        )?;

        let render_targets = Self::init_render_targets(&gpu, render_extent, event_loop)?;

        let transient_pool = TransientResourcePool::new(TransientPoolConfig {
            graphics_family: gpu.queues.graphics.family_index,
            compute_family: gpu.queues.compute.family_index,
            has_async_compute: gpu.queues.async_frame_graph_enabled,
            enable_buffer_device_address: gpu.device_buffer_device_address_supported,
            memory_priority: gpu.screen_memory_priority(),
            on_vram_alloc: Some(|ptr, size| vox_tracy::vram_alloc(ptr, size as usize)),
            on_vram_free: Some(vox_tracy::vram_free),
        });

        let mut ui_system = Self::init_ui_system(
            &gpu,
            swapchain.format,
            &window,
            event_loop,
            &vox_app.config,
            &vox_app.ui_spirv,
            voxel_gpu.albedo_palette.view,
        )?;
        match ui_system.load_ui_bundle(&voxel_assets.ui_bundle) {
            Ok(warnings) => {
                for warning in warnings {
                    tracing::warn!("UI patch aviso: {}", warning);
                }
            }
            Err(err) => {
                error!("Falha ao carregar bundle de UI: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        }

        let has_saved_world = Self::init_world_session(vox_app, &voxel_assets, event_loop)?;

        let voxel_engine = Self::init_voxel_engine(
            &gpu,
            &voxel_gpu,
            &vox_app.config,
            &voxel_assets,
            has_saved_world,
        )?;

        #[cfg(debug_assertions)]
        let vram_capture = VramCapture::create(&gpu, gpu.frames.len() as u32)?;

        Ok(Self {
            window,
            gpu,
            swapchain,
            voxel_assets,
            voxel_gpu,
            voxel_hiz,
            voxel_entity_light,
            voxel_rt,
            voxel_surface_cache,
            voxel_sky_exposure,
            atmosphere,
            telemetry,
            gpu_crash_dump,
            voxel_engine,
            render_targets,
            transient_pool,
            frame_graph: FrameGraph::begin_frame(false),
            ui_system,
            #[cfg(debug_assertions)]
            vram_capture,
        })
    }

    fn init_window(event_loop: &ActiveEventLoop) -> Result<Window, Box<dyn std::error::Error>> {
        let attributes = Window::default_attributes()
            .with_title(format!("Vox Engine {}", ENGINE_VERSION))
            .with_inner_size(LogicalSize::new(1280u32, 720u32));

        let window = match event_loop.create_window(attributes) {
            Ok(window) => window,
            Err(err) => {
                error!("Falha ao criar janela winit: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        };
        Ok(window)
    }

    fn init_gpu(
        window: &Window,
        config: &Config,
        cli: &CliOptions,
        event_loop: &ActiveEventLoop,
    ) -> Result<Arc<GpuContext>, Box<dyn std::error::Error>> {
        let gpu = match GpuContext::create(
            window,
            config.frames_in_flight,
            cli.disable_async_compute,
            cli.validation,
        ) {
            Ok(context) => Arc::new(context),
            Err(err) => {
                error!("Falha ao inicializar Vulkan 1.4: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        };

        if cli.tracy {
            #[cfg(feature = "tracy")]
            vox_tracy::tracing_startup();
            #[cfg(not(feature = "tracy"))]
            warn!("Flag --tracy ignorada: executavel compilado sem a feature tracy");
        }

        Ok(gpu)
    }

    fn choose_first_launch_quality(
        gpu: &GpuContext,
        config: &Config,
        config_path: &Path,
        replaying: bool,
    ) -> Config {
        let device_kind = gpu.device_kind();
        let budget_bytes = gpu.device_local_budget_bytes();
        match config.choose_first_launch_quality(device_kind, budget_bytes, replaying) {
            Ok(Some((chosen, preset))) => {
                info!(
                    "Nivel grafico escolhido na primeira abertura: {:?} (placa {:?}, {} bytes device-local)",
                    preset, device_kind, budget_bytes
                );
                if let Err(err) = chosen.save_render_features(config_path) {
                    warn!(
                        "Falha ao gravar o nivel grafico em {}: {}",
                        config_path.display(),
                        err
                    );
                }
                chosen
            }
            Ok(None) => config.clone(),
            Err(err) => {
                warn!("Falha ao aplicar o nivel grafico recomendado: {}", err);
                config.clone()
            }
        }
    }

    fn fit_config_to_memory(
        gpu: &GpuContext,
        config: &Config,
        event_loop: &ActiveEventLoop,
    ) -> Result<Config, Box<dyn std::error::Error>> {
        match config.fit_to_memory_budget(gpu.device_local_budget_bytes()) {
            Ok(fitted) => Ok(fitted),
            Err(err) => {
                error!("Configuracao excede orcamento da maquina: {}", err);
                event_loop.exit();
                Err(err.into())
            }
        }
    }

    fn init_swapchain(
        window: &Window,
        gpu: &Arc<GpuContext>,
        event_loop: &ActiveEventLoop,
    ) -> Result<SwapchainState, Box<dyn std::error::Error>> {
        let size = window.inner_size();

        let swapchain = match SwapchainState::create(gpu, size.width.max(1), size.height.max(1)) {
            Ok(swapchain) => swapchain,
            Err(err) => {
                error!("Falha ao criar swapchain: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        };
        Ok(swapchain)
    }

    fn init_voxel_gpu(
        gpu: &Arc<GpuContext>,
        config: &Config,
        shader_dir: &Path,
        swapchain_format: Format,
        event_loop: &ActiveEventLoop,
        assets: &VoxelAssets,
    ) -> Result<VoxelGpu, Box<dyn std::error::Error>> {
        let voxel_gpu = match VoxelGpu::create(gpu, config, assets, swapchain_format, shader_dir) {
            Ok(voxel_gpu) => voxel_gpu,
            Err(err) => {
                error!("Falha ao inicializar VoxelGpu: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        };

        Ok(voxel_gpu)
    }

    fn init_voxel_hiz(
        gpu: &GpuContext,
        config: &Config,
        shader_dir: &PathBuf,
        extent: vk::Extent2D,
        event_loop: &ActiveEventLoop,
    ) -> Result<VoxelHiZ, Box<dyn std::error::Error>> {
        let voxel_hiz = match VoxelHiZ::create(
            gpu,
            config,
            shader_dir,
            gpu.frames[0].command_buffer,
            extent,
        ) {
            Ok(hiz) => hiz,
            Err(err) => {
                error!("Falha ao inicializar VoxelHiZ: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        };
        Ok(voxel_hiz)
    }

    fn init_voxel_entity_light(
        gpu: &GpuContext,
        config: &Config,
        shader_dir: &PathBuf,
        extent: vk::Extent2D,
        event_loop: &ActiveEventLoop,
    ) -> Result<VoxelEntityLight, Box<dyn std::error::Error>> {
        let entity_light = match VoxelEntityLight::create(
            gpu,
            config,
            shader_dir,
            gpu.frames[0].command_buffer,
            extent,
        ) {
            Ok(light) => light,
            Err(err) => {
                error!("Falha ao inicializar VoxelEntityLight: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        };
        Ok(entity_light)
    }

    fn init_voxel_rt(
        gpu: &GpuContext,
        shader_dir: &PathBuf,
        extent: vk::Extent2D,
        allocate_gi_buffers: bool,
        event_loop: &ActiveEventLoop,
    ) -> Result<VoxelRt, Box<dyn std::error::Error>> {
        let voxel_rt = match VoxelRt::create(
            gpu,
            shader_dir,
            gpu.frames[0].command_buffer,
            extent,
            allocate_gi_buffers,
        ) {
            Ok(rt) => rt,
            Err(err) => {
                error!("Falha ao inicializar VoxelRt: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        };
        Ok(voxel_rt)
    }

    fn init_voxel_surface_cache(
        gpu: &GpuContext,
        shader_dir: &PathBuf,
        frames_in_flight: u32,
        allocate_buffers: bool,
        event_loop: &ActiveEventLoop,
    ) -> Result<VoxelSurfaceCache, Box<dyn std::error::Error>> {
        let surface_cache = match VoxelSurfaceCache::create(
            gpu,
            shader_dir,
            gpu.frames[0].command_buffer,
            frames_in_flight,
            allocate_buffers,
        ) {
            Ok(cache) => cache,
            Err(err) => {
                error!("Falha ao inicializar VoxelSurfaceCache: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        };
        Ok(surface_cache)
    }

    fn init_voxel_sky_exposure(
        gpu: &GpuContext,
        shader_dir: &PathBuf,
        allocate_volume: bool,
        event_loop: &ActiveEventLoop,
    ) -> Result<VoxelSkyExposure, Box<dyn std::error::Error>> {
        match VoxelSkyExposure::create(
            gpu,
            shader_dir,
            gpu.frames[0].command_buffer,
            allocate_volume,
        ) {
            Ok(sky_exposure) => Ok(sky_exposure),
            Err(err) => {
                error!("Falha ao inicializar VoxelSkyExposure: {}", err);
                event_loop.exit();
                Err(err.into())
            }
        }
    }

    fn init_atmosphere(
        gpu: &GpuContext,
        shader_dir: &Path,
        config: &Config,
        assets: &VoxelAssets,
        event_loop: &ActiveEventLoop,
    ) -> Result<WorldAtmosphere, Box<dyn std::error::Error>> {
        match WorldAtmosphere::create(gpu, shader_dir, config, assets) {
            Ok(atmosphere) => Ok(atmosphere),
            Err(err) => {
                error!("Falha ao inicializar WorldAtmosphere: {}", err);
                event_loop.exit();
                Err(err.into())
            }
        }
    }

    fn init_telemetry(
        gpu: &GpuContext,
        config: &Config,
        telemetry_dir: PathBuf,
        event_loop: &ActiveEventLoop,
    ) -> Result<Telemetry, Box<dyn std::error::Error>> {
        let telemetry = match Telemetry::create(
            gpu,
            config.frames_in_flight,
            telemetry_dir,
            config.telemetry_hardware_counters,
        ) {
            Ok(telemetry) => telemetry,
            Err(err) => {
                error!("Falha ao inicializar Telemetry: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        };
        Ok(telemetry)
    }

    fn init_gpu_crash_dump(gpu: &GpuContext) -> Result<GpuCrashDump, Box<dyn std::error::Error>> {
        let gpu_crash_dump = GpuCrashDump::new(gpu);
        Ok(gpu_crash_dump)
    }

    fn init_render_targets(
        gpu: &GpuContext,
        extent: vk::Extent2D,
        event_loop: &ActiveEventLoop,
    ) -> Result<RenderTargets, Box<dyn std::error::Error>> {
        match RenderTargets::create(gpu, gpu.frames[0].command_buffer, extent) {
            Ok(targets) => Ok(targets),
            Err(err) => {
                error!("Falha ao criar RenderTargets: {}", err);
                event_loop.exit();
                Err(err.into())
            }
        }
    }

    fn init_ui_system(
        gpu: &GpuContext,
        swapchain_format: Format,
        window: &Window,
        event_loop: &ActiveEventLoop,
        config: &Config,
        ui_spirv: &Vec<u8>,
        icon_array_view: vk::ImageView,
    ) -> Result<UiSystem, Box<dyn std::error::Error>> {
        let ui_system = {
            let allocator_guard = gpu.allocator.lock();
            let allocator = allocator_guard.as_ref().expect("allocator ativo");
            let setup = UiSetup {
                instance: gpu.instance.clone(),
                device: gpu.device.clone(),
                physical_device: gpu.physical_device,
                mesh_shader_loader: gpu.mesh_shader_loader.clone(),
                queue: *gpu.queues.graphics.queue.lock(),
                queue_family: gpu.queues.graphics.family_index,
                color_format: swapchain_format,
                frames_in_flight: config.frames_in_flight,
                max_elements: DEFAULT_MAX_ELEMENTS,
                spirv: ui_spirv.clone(),
                icon_array_view,
                on_vram_alloc: Some(vox_tracy::vram_alloc),
                on_vram_free: Some(vox_tracy::vram_free),
            };
            match UiSystem::new(window, setup, allocator) {
                Ok(system) => system,
                Err(err) => {
                    error!("Falha ao inicializar vox-ui: {}", err);
                    event_loop.exit();
                    return Err(err.into());
                }
            }
        };
        Ok(ui_system)
    }

    fn init_voxel_engine(
        gpu: &Arc<GpuContext>,
        voxel_gpu: &VoxelGpu,
        config: &Config,
        assets: &VoxelAssets,
        has_saved_world: bool,
    ) -> Result<VoxelEngine, Box<dyn std::error::Error>> {
        let voxel_engine =
            VoxelEngine::start(Arc::clone(gpu), voxel_gpu, config, assets, has_saved_world);
        Ok(voxel_engine)
    }

    fn init_world_session(
        vox_app: &mut VoxApp,
        assets: &VoxelAssets,
        event_loop: &ActiveEventLoop,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let Some(loaded_world) = vox_app.loaded_world.take() else {
            return Ok(false);
        };
        match loaded_world.into_session(assets) {
            Ok(session) => {
                vox_app.restored_world = Some(session.restored);
                vox_app.world_save = Some(session.controller);
                Ok(true)
            }
            Err(err) => {
                error!("Falha ao carregar o mundo: {}", err);
                eprintln!("[ERROR] Falha ao carregar o mundo: {}", err);
                event_loop.exit();
                Err(err.into())
            }
        }
    }

    fn init_voxel_assets(
        config: &Config,
        cli: &CliOptions,
        event_loop: &ActiveEventLoop,
    ) -> Result<VoxelAssets, Box<dyn std::error::Error>> {
        let pack_path = effective_pack_path(config, cli);

        let assets = match VoxelAssets::load(&pack_path) {
            Ok(assets) => assets,
            Err(err) => {
                error!("Falha ao carregar .vpack: {}", err);
                eprintln!("[ERROR] arquivo .vpack não encontrado ou inválido: {}", err);
                event_loop.exit();
                return Err(err.into());
            }
        };
        Ok(assets)
    }
}

pub(crate) fn resolve_render_extent(
    swapchain: &SwapchainState,
    render_scale_percent: u32,
) -> vk::Extent2D {
    if render_scale_percent < 100 && !swapchain.scaled_output_supported {
        warn!(
            "Superficie sem suporte a blit linear; render_scale={}% ignorado, usando 100%",
            render_scale_percent
        );
    }
    swapchain.render_extent(render_scale_percent)
}

pub(crate) fn recreate_render_resources(
    gpu: &GpuContext,
    render_extent: vk::Extent2D,
    render_targets: &mut RenderTargets,
    voxel_hiz: &mut VoxelHiZ,
    entity_light: &mut VoxelEntityLight,
    voxel_rt: &mut VoxelRt,
) {
    let command_buffer = gpu.frames[0].command_buffer;
    if let Err(err) = render_targets.recreate(gpu, command_buffer, render_extent) {
        error!("Falha ao recriar RenderTargets: {}", err);
    }
    if let Err(err) = voxel_hiz.recreate_pyramid(gpu, command_buffer, render_extent) {
        error!("Falha ao recriar Hi-Z: {}", err);
    }
    if let Err(err) = entity_light.recreate_screen_buffers(gpu, command_buffer, render_extent) {
        error!("Falha ao recriar buffers de luz: {}", err);
    }
    if let Err(err) = voxel_rt.recreate_history(gpu, command_buffer, render_extent) {
        error!("Falha ao recriar historico de ray tracing: {}", err);
    }
}
