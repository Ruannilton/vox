pub mod barriers;
pub mod builder;
pub mod compiler;
pub mod executor;
pub mod reflect;
pub mod transient_pool;
pub mod types;
pub mod vulkan14;

pub use barriers::usage_to_sync_state;
pub use reflect::{ReflectedBinding, ReflectionError, SpirvReflectionSummary, reflect_spirv};
pub use transient_pool::{
    build_transient_memory_report, find_compatible_block, plan_aliasing_cpu,
};
pub use types::*;
pub use vulkan14::{buffer_address, push_descriptors};

#[cfg(test)]
mod tests {
    use std::path::Path;

    use ash::vk;

    use crate::{
        AliasedMemoryBlock, BufferDesc, CompileError, ExecutorHooks, FrameGraph,
        GeometryPipelineKind, INVALID_BLOCK,
        ImageDesc, QueueType, ResourceKind, ResourceUsage, TransientPoolConfig,
        TransientResourcePool, find_compatible_block, reflect_spirv,
    };

    fn test_image_desc(format: vk::Format, aspect: vk::ImageAspectFlags) -> ImageDesc {
        ImageDesc {
            extent: vk::Extent3D {
                width: 1280,
                height: 720,
                depth: 1,
            },
            format,
            usage: vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            aspect,
            mip_levels: 1,
            array_layers: 1,
        }
    }

    #[test]
    fn test_topological_order_and_versioning() {
        let mut graph = FrameGraph::begin_frame(false);
        let buffer_v0 = graph.create_buffer(
            "work_queue",
            BufferDesc {
                size: 4096,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let pass_a = graph.add_pass("producer", QueueType::Graphics, None, false, 0);
        let buffer_v1 = graph.write(pass_a, buffer_v0, ResourceUsage::ComputeWrite);

        let pass_b = graph.add_pass("consumer", QueueType::Graphics, None, false, 0);
        let _ = graph.read(pass_b, buffer_v1, ResourceUsage::ComputeRead);
        let buffer_v2 = graph.write(pass_b, buffer_v1, ResourceUsage::ComputeWrite);

        graph.set_backbuffer_target(buffer_v2);
        assert_eq!(graph.compile(None), CompileError::None);
        assert_eq!(graph.execution_order, vec![pass_a, pass_b]);
        assert_eq!(graph.virtual_resources[buffer_v1.0 as usize].version, 1);
        assert_eq!(graph.virtual_resources[buffer_v2.0 as usize].version, 2);
    }

    #[test]
    fn test_cycle_detection() {
        let mut graph = FrameGraph::begin_frame(false);
        let resource_a = graph.create_buffer(
            "a",
            BufferDesc {
                size: 64,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let pass_0 = graph.add_pass("p0", QueueType::Graphics, None, true, 0);
        let pass_1 = graph.add_pass("p1", QueueType::Graphics, None, false, 0);
        let a_v1 = graph.write(pass_0, resource_a, ResourceUsage::ComputeWrite);
        let _ = graph.read(pass_1, a_v1, ResourceUsage::ComputeRead);
        let a_v2 = graph.write(pass_1, a_v1, ResourceUsage::ComputeWrite);
        let _ = graph.read(pass_0, a_v2, ResourceUsage::ComputeRead);

        assert_eq!(graph.compile(None), CompileError::CycleDetected);
    }

    #[test]
    fn test_pass_culling_and_side_effects() {
        let mut graph = FrameGraph::begin_frame(false);
        let backbuffer = graph.import_image(
            "backbuffer",
            vk::Image::null(),
            vk::ImageView::null(),
            vk::Format::B8G8R8A8_SRGB,
            vk::Extent3D {
                width: 1280,
                height: 720,
                depth: 1,
            },
            vk::ImageAspectFlags::COLOR,
            vk::ImageLayout::UNDEFINED,
            1,
            1,
            vk::PipelineStageFlags2::TOP_OF_PIPE,
        );
        let unused = graph.create_buffer(
            "unused",
            BufferDesc {
                size: 128,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let dead_pass = graph.add_pass("dead", QueueType::Graphics, None, false, 0);
        let _ = graph.write(dead_pass, unused, ResourceUsage::ComputeWrite);

        let side_effect_pass = graph.add_pass("telemetry", QueueType::Graphics, None, true, 0);
        let render_pass = graph.add_graphics_pass(
            "render",
            vk::Extent2D {
                width: 1280,
                height: 720,
            },
            None,
            false,
            0,
        );
        let written_bb = graph.attach_color(
            render_pass,
            backbuffer,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue::default(),
            false,
        );
        graph.set_backbuffer_target(written_bb);

        assert_eq!(graph.compile(None), CompileError::None);
        assert!(graph.passes[dead_pass.0 as usize].culled);
        assert!(!graph.passes[side_effect_pass.0 as usize].culled);
        assert!(!graph.passes[render_pass.0 as usize].culled);
        assert_eq!(graph.culled_pass_count, 1);
    }

    #[test]
    fn test_ui_load_op_inference_clear_vs_load() {
        let mut graph_clear = FrameGraph::begin_frame(false);
        let bb_clear = graph_clear.import_image(
            "backbuffer",
            vk::Image::null(),
            vk::ImageView::null(),
            vk::Format::B8G8R8A8_SRGB,
            vk::Extent3D {
                width: 1280,
                height: 720,
                depth: 1,
            },
            vk::ImageAspectFlags::COLOR,
            vk::ImageLayout::UNDEFINED,
            1,
            1,
            vk::PipelineStageFlags2::TOP_OF_PIPE,
        );
        let ui_only = graph_clear.add_graphics_pass(
            "ui",
            vk::Extent2D {
                width: 1280,
                height: 720,
            },
            None,
            false,
            0,
        );
        let bb_out = graph_clear.attach_color(
            ui_only,
            bb_clear,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue::default(),
            true,
        );
        graph_clear.set_backbuffer_target(bb_out);
        assert_eq!(graph_clear.compile(None), CompileError::None);
        assert_eq!(
            graph_clear.passes[ui_only.0 as usize].color_attachments[0].load_op,
            vk::AttachmentLoadOp::CLEAR
        );

        let mut graph_load = FrameGraph::begin_frame(false);
        let bb_load = graph_load.import_image(
            "backbuffer",
            vk::Image::null(),
            vk::ImageView::null(),
            vk::Format::B8G8R8A8_SRGB,
            vk::Extent3D {
                width: 1280,
                height: 720,
                depth: 1,
            },
            vk::ImageAspectFlags::COLOR,
            vk::ImageLayout::UNDEFINED,
            1,
            1,
            vk::PipelineStageFlags2::TOP_OF_PIPE,
        );
        let world_pass = graph_load.add_graphics_pass(
            "world",
            vk::Extent2D {
                width: 1280,
                height: 720,
            },
            None,
            false,
            0,
        );
        let bb_world = graph_load.attach_color(
            world_pass,
            bb_load,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue::default(),
            false,
        );
        let ui_pass = graph_load.add_graphics_pass(
            "ui",
            vk::Extent2D {
                width: 1280,
                height: 720,
            },
            None,
            false,
            0,
        );
        let bb_final = graph_load.attach_color(
            ui_pass,
            bb_world,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue::default(),
            true,
        );
        graph_load.set_backbuffer_target(bb_final);
        assert_eq!(graph_load.compile(None), CompileError::None);
        assert_eq!(
            graph_load.passes[ui_pass.0 as usize].color_attachments[0].load_op,
            vk::AttachmentLoadOp::LOAD
        );
    }

    #[test]
    fn test_barrier_inference_rar_elision_and_layout_transitions() {
        let mut graph = FrameGraph::begin_frame(false);
        let buffer = graph.create_buffer(
            "shared",
            BufferDesc {
                size: 1024,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let writer = graph.add_pass("writer", QueueType::Graphics, None, false, 0);
        let v1 = graph.write(writer, buffer, ResourceUsage::ComputeWrite);

        let reader_1 = graph.add_pass("reader_1", QueueType::Graphics, None, true, 0);
        let _ = graph.read(reader_1, v1, ResourceUsage::ComputeRead);

        let reader_2 = graph.add_pass("reader_2", QueueType::Graphics, None, true, 0);
        let _ = graph.read(reader_2, v1, ResourceUsage::ComputeRead);

        assert_eq!(graph.compile(None), CompileError::None);
        assert_eq!(graph.passes[reader_1.0 as usize].buffer_barriers.len(), 1);
        assert_eq!(graph.passes[reader_2.0 as usize].buffer_barriers.len(), 0);
    }

    #[test]
    fn test_aliasing_cpu_packing_savings_and_undefined_layout() {
        let mut graph = FrameGraph::begin_frame(false);
        let img_a = graph.create_image(
            "img_a",
            test_image_desc(vk::Format::R16G16B16A16_SFLOAT, vk::ImageAspectFlags::COLOR),
            0,
            2,
        );
        let img_b = graph.create_image(
            "img_b",
            test_image_desc(vk::Format::R16G16B16A16_SFLOAT, vk::ImageAspectFlags::COLOR),
            0,
            2,
        );

        let p0 = graph.add_pass("p0", QueueType::Graphics, None, false, 0);
        let a1 = graph.write(p0, img_a, ResourceUsage::ComputeWrite);

        let p1 = graph.add_pass("p1", QueueType::Graphics, None, false, 0);
        let _ = graph.read(p1, a1, ResourceUsage::ComputeRead);
        let b1 = graph.write(p1, img_b, ResourceUsage::ComputeWrite);

        let p2 = graph.add_pass("p2", QueueType::Graphics, None, false, 0);
        let _ = graph.read(p2, b1, ResourceUsage::ComputeRead);
        let b2 = graph.write(p2, b1, ResourceUsage::ComputeWrite);

        let p3 = graph.add_pass("p3", QueueType::Graphics, None, false, 0);
        let _ = graph.read(p3, b2, ResourceUsage::ComputeRead);
        let img_c = graph.create_image(
            "img_c",
            test_image_desc(vk::Format::R16G16B16A16_SFLOAT, vk::ImageAspectFlags::COLOR),
            0,
            2,
        );
        let c1 = graph.write(p3, img_c, ResourceUsage::ComputeWrite);
        graph.set_backbuffer_target(c1);

        let (error, blocks, unaliased, aliased) = graph.compile_with_cpu_aliasing(None);
        assert_eq!(error, CompileError::None);
        assert!(aliased < unaliased);
        assert!(blocks.len() < 3);
        assert!(graph.passes[p3.0 as usize].aliased_image_transitions >= 1);
    }

    #[test]
    fn test_multi_queue_async_compute_and_fallback() {
        let mut graph_async = FrameGraph::begin_frame(true);
        let buf = graph_async.create_buffer(
            "buf",
            BufferDesc {
                size: 256,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let compute_pass =
            graph_async.add_pass("async_cull", QueueType::AsyncCompute, None, false, 0);
        let v1 = graph_async.write(compute_pass, buf, ResourceUsage::ComputeWrite);
        let gfx_pass = graph_async.add_pass("draw", QueueType::Graphics, None, false, 0);
        let _ = graph_async.read(gfx_pass, v1, ResourceUsage::IndirectRead);
        let v2 = graph_async.write(gfx_pass, v1, ResourceUsage::ComputeWrite);
        graph_async.set_backbuffer_target(v2);

        assert_eq!(graph_async.compile(None), CompileError::None);
        assert_eq!(graph_async.async_compute_order, vec![compute_pass]);
        assert_eq!(graph_async.graphics_order, vec![gfx_pass]);
        assert_eq!(graph_async.cross_queue_dependencies.len(), 1);

        let mut graph_fallback = FrameGraph::begin_frame(false);
        let buf_fb = graph_fallback.create_buffer(
            "buf",
            BufferDesc {
                size: 256,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let p_c = graph_fallback.add_pass("async_cull", QueueType::AsyncCompute, None, false, 0);
        let v1_fb = graph_fallback.write(p_c, buf_fb, ResourceUsage::ComputeWrite);
        let p_g = graph_fallback.add_pass("draw", QueueType::Graphics, None, false, 0);
        let _ = graph_fallback.read(p_g, v1_fb, ResourceUsage::IndirectRead);
        let v2_fb = graph_fallback.write(p_g, v1_fb, ResourceUsage::ComputeWrite);
        graph_fallback.set_backbuffer_target(v2_fb);

        assert_eq!(graph_fallback.compile(None), CompileError::None);
        assert!(graph_fallback.async_compute_order.is_empty());
        assert_eq!(graph_fallback.graphics_order, vec![p_c, p_g]);
    }

    #[test]
    fn test_executor_dry_run_order_and_hooks() {
        let mut graph = FrameGraph::begin_frame(false);
        let buf = graph.create_buffer(
            "buf",
            BufferDesc {
                size: 64,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let p0 = graph.add_pass("first", QueueType::Graphics, None, false, 1);
        let v1 = graph.write(p0, buf, ResourceUsage::ComputeWrite);
        let p1 = graph.add_pass("second", QueueType::Graphics, None, false, 2);
        let _ = graph.read(p1, v1, ResourceUsage::ComputeRead);
        let v2 = graph.write(p1, v1, ResourceUsage::ComputeWrite);
        graph.set_backbuffer_target(v2);

        assert_eq!(graph.compile(None), CompileError::None);

        let mut visited: Vec<String> = Vec::new();
        let mut ended: Vec<u64> = Vec::new();
        let mut on_begin = |_cmd: vk::CommandBuffer, pass: &crate::RenderPassNode| -> u64 {
            visited.push(pass.name.to_string());
            pass.telemetry_tag as u64
        };
        let mut on_end = |_cmd: vk::CommandBuffer, _pass: &crate::RenderPassNode, token: u64| {
            ended.push(token);
        };
        let mut hooks = ExecutorHooks {
            on_pass_begin: Some(&mut on_begin),
            on_pass_end: Some(&mut on_end),
        };
        graph.execute(None, vk::CommandBuffer::null(), &mut hooks);
        assert_eq!(visited, vec!["first", "second"]);
        assert_eq!(ended, vec![1, 2]);
    }

    #[test]
    fn test_inter_frame_aliased_block_sync() {
        let mut pool = TransientResourcePool::new(TransientPoolConfig {
            graphics_family: 0,
            compute_family: 2,
            has_async_compute: false,
            memory_priority: None,
            enable_buffer_device_address: true,
            on_vram_alloc: None,
            on_vram_free: None,
        });
        let mut block = AliasedMemoryBlock::new_cpu_block(ResourceKind::Buffer, false, 1024, 1, 1);
        block.last_frame_stage = vk::PipelineStageFlags2::COMPUTE_SHADER;
        block.last_frame_access = vk::AccessFlags2::SHADER_STORAGE_WRITE;
        block.last_frame_owner_name = std::borrow::Cow::Borrowed("prev_owner");
        pool.memory_blocks.push(block);

        let mut graph = FrameGraph::begin_frame(false);
        let buf = graph.create_buffer(
            "curr_owner",
            BufferDesc {
                size: 512,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let p0 = graph.add_pass("p0", QueueType::Graphics, None, true, 0);
        let _ = graph.write(p0, buf, ResourceUsage::ComputeWrite);
        let (error, _, _, _) = graph.compile_with_cpu_aliasing(Some(&mut pool));
        assert_eq!(error, CompileError::None);
        assert_eq!(graph.passes[p0.0 as usize].buffer_barriers.len(), 1);
        assert_eq!(pool.memory_blocks[0].last_frame_owner_name, "curr_owner");
    }

    #[test]
    fn test_find_compatible_block_alignment_and_memory_type() {
        let mut block =
            AliasedMemoryBlock::new_cpu_block(ResourceKind::Buffer, false, 4096, 16, 0b0101);
        block.occupied_ranges.push([0, 2]);
        let blocks = vec![block];

        assert_eq!(
            find_compatible_block(
                &blocks,
                ResourceKind::Buffer,
                false,
                2048,
                16,
                0b0001,
                [3, 5]
            ),
            0
        );
        assert_eq!(
            find_compatible_block(
                &blocks,
                ResourceKind::Buffer,
                false,
                2048,
                64,
                0b0001,
                [3, 5]
            ),
            INVALID_BLOCK
        );
        assert_eq!(
            find_compatible_block(
                &blocks,
                ResourceKind::Buffer,
                false,
                2048,
                16,
                0b1000,
                [3, 5]
            ),
            INVALID_BLOCK
        );
        assert_eq!(
            find_compatible_block(
                &blocks,
                ResourceKind::Buffer,
                false,
                2048,
                16,
                0b0001,
                [2, 4]
            ),
            INVALID_BLOCK
        );
    }

    #[test]
    fn test_cross_queue_split_execution() {
        let mut graph = FrameGraph::begin_frame(true);
        let buf = graph.create_buffer(
            "async_out",
            BufferDesc {
                size: 128,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let pre_gfx = graph.add_pass("pre_gfx", QueueType::Graphics, None, true, 0);
        let async_pass = graph.add_pass("async_work", QueueType::AsyncCompute, None, false, 0);
        let v1 = graph.write(async_pass, buf, ResourceUsage::ComputeWrite);
        let post_gfx = graph.add_pass("post_gfx", QueueType::Graphics, None, false, 0);
        let _ = graph.read(post_gfx, v1, ResourceUsage::IndirectRead);
        let v2 = graph.write(post_gfx, v1, ResourceUsage::ComputeWrite);
        graph.set_backbuffer_target(v2);

        assert_eq!(graph.compile(None), CompileError::None);
        assert_eq!(graph.graphics_order, vec![pre_gfx, post_gfx]);
        assert_eq!(graph.find_first_cross_queue_consumer_index(), 1);
    }

    #[test]
    fn geometry_reads_wait_in_the_stage_of_the_active_pipeline() {
        for (kind, stage) in [
            (
                GeometryPipelineKind::MeshShader,
                vk::PipelineStageFlags2::MESH_SHADER_EXT,
            ),
            (
                GeometryPipelineKind::ComputeExpansion,
                vk::PipelineStageFlags2::VERTEX_SHADER,
            ),
        ] {
            let mut graph = FrameGraph::begin_frame(false);
            graph.set_geometry_pipeline(kind);
            graph.reset_for_frame(false);
            assert_eq!(graph.geometry_pipeline, kind);
            let queue = graph.import_buffer(
                "queue",
                vk::Buffer::null(),
                4096,
                vk::PipelineStageFlags2::TOP_OF_PIPE,
            );
            let build = graph.add_pass("build", QueueType::Graphics, None, true, 0);
            let queue = graph.write(build, queue, ResourceUsage::ComputeWrite);
            let draw = graph.add_pass("draw", QueueType::Graphics, None, true, 0);
            let _ = graph.read(draw, queue, ResourceUsage::IndirectRead);
            let _ = graph.read(draw, queue, ResourceUsage::GeometryRead);
            assert_eq!(graph.compile(None), CompileError::None);

            let destination_stages = graph.passes[draw.0 as usize]
                .buffer_barriers
                .iter()
                .fold(vk::PipelineStageFlags2::empty(), |stages, barrier| {
                    stages | barrier.dst_stage_mask
                });
            assert_eq!(
                destination_stages,
                stage | vk::PipelineStageFlags2::DRAW_INDIRECT
            );
        }
    }

    #[test]
    fn geometry_stages_never_include_the_task_shader() {
        for kind in GeometryPipelineKind::ALL {
            assert!(
                !kind
                    .world_read_stages()
                    .contains(vk::PipelineStageFlags2::TASK_SHADER_EXT)
            );
            assert!(
                !kind
                    .draw_shader_stages()
                    .contains(vk::ShaderStageFlags::TASK_EXT)
            );
        }
    }

    const SPIRV_HEADER_WORDS: usize = 5;
    const CAPABILITY_INSTRUCTION: u32 = (2 << 16) | 17;
    const GUARANTEED_CAPABILITIES: [(u32, &str); 15] = [
        (1, "Shader"),
        (11, "Int64"),
        (22, "Int16"),
        (55, "StorageImageReadWithoutFormat"),
        (56, "StorageImageWriteWithoutFormat"),
        (61, "GroupNonUniform"),
        (62, "GroupNonUniformVote"),
        (63, "GroupNonUniformArithmetic"),
        (64, "GroupNonUniformBallot"),
        (4427, "DrawParameters"),
        (4433, "StorageBuffer16BitAccess"),
        (4434, "UniformAndStorageBuffer16BitAccess"),
        (5283, "MeshShadingEXT"),
        (5347, "PhysicalStorageBufferAddresses"),
        (5379, "DemoteToHelperInvocation"),
    ];

    fn declared_capabilities(spirv_bytes: &[u8]) -> Vec<u32> {
        let words: Vec<u32> = spirv_bytes
            .chunks_exact(4)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .collect();
        words[SPIRV_HEADER_WORDS..]
            .chunks_exact(2)
            .take_while(|instruction| instruction[0] == CAPABILITY_INSTRUCTION)
            .map(|instruction| instruction[1])
            .collect()
    }

    #[test]
    fn modules_only_require_the_features_of_their_pipeline() {
        let shader_directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin");
        let mut mesh_module_count = 0;
        for entry in std::fs::read_dir(&shader_directory).expect("bin/ deve existir") {
            let path = entry.expect("entrada de bin/").path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if !name.ends_with(".spv") {
                continue;
            }
            let bytes = std::fs::read(&path).expect("modulo legivel");
            let summary =
                reflect_spirv(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
            for capability in declared_capabilities(&bytes) {
                assert!(
                    GUARANTEED_CAPABILITIES
                        .iter()
                        .any(|(code, _)| *code == capability),
                    "{name}: capability {capability} nao e exigida da placa"
                );
            }
            let is_mesh_module = name.ends_with(".mesh.spv");
            assert_eq!(summary.requires_mesh_shader, is_mesh_module, "{name}");
            assert!(
                summary.writable_vertex_buffers.is_empty(),
                "{name}: {:?}",
                summary.writable_vertex_buffers
            );
            mesh_module_count += usize::from(is_mesh_module);
        }
        assert!(mesh_module_count > 0);
    }

    #[test]
    fn test_rspirv_reflect_ui_and_voxel_spv() {
        let ui_spv_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/ui.spv");
        let ui_bytes = std::fs::read(&ui_spv_path).expect("bin/ui.spv deve existir");
        let ui_summary = reflect_spirv(&ui_bytes).expect("reflexao de ui.spv deve suceder");
        assert!(ui_summary.bindings.len() >= 2);
        assert_eq!(ui_summary.push_constant_size, 16);

        let voxel_spv_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/voxel.spv");
        let voxel_bytes = std::fs::read(&voxel_spv_path).expect("bin/voxel.spv deve existir");
        let voxel_summary =
            reflect_spirv(&voxel_bytes).expect("reflexao de voxel.spv deve suceder");
        assert!(!voxel_summary.bindings.is_empty());
    }

    #[test]
    fn test_hdr_intermediates_alias_three_disjoint_into_one_block() {
        let mut graph = FrameGraph::begin_frame(false);
        let full_desc = ImageDesc {
            extent: vk::Extent3D {
                width: 1920,
                height: 1080,
                depth: 1,
            },
            format: vk::Format::B10G11R11_UFLOAT_PACK32,
            usage: vk::ImageUsageFlags::STORAGE,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
            array_layers: 1,
        };
        let half_desc = ImageDesc {
            extent: vk::Extent3D {
                width: 960,
                height: 1080,
                depth: 1,
            },
            ..full_desc
        };
        let eight_mib = 8 * 1024 * 1024;
        let four_mib = 4 * 1024 * 1024;

        let direct_radiance = graph.create_image("direct_radiance", full_desc, eight_mib, 1);
        let direct_filtered = graph.create_image("direct_filtered", full_desc, eight_mib, 1);
        let rt_radiance = graph.create_image("rt_radiance", half_desc, four_mib, 1);
        let rt_filtered = graph.create_image("rt_filtered_output", full_desc, eight_mib, 1);

        let p_di_init = graph.add_pass("di_init", QueueType::Graphics, None, false, 0);
        let dr_v1 = graph.write(p_di_init, direct_radiance, ResourceUsage::ComputeWrite);
        let df_v1 = graph.write(p_di_init, direct_filtered, ResourceUsage::ComputeWrite);

        let p_di_atrous = graph.add_pass("di_atrous", QueueType::Graphics, None, false, 0);
        let _ = graph.read(p_di_atrous, dr_v1, ResourceUsage::ComputeRead);
        let df_v2 = graph.write(p_di_atrous, df_v1, ResourceUsage::ComputeWrite);

        let p_rt_trace = graph.add_pass("rt_trace", QueueType::Graphics, None, false, 0);
        let rr_v1 = graph.write(p_rt_trace, rt_radiance, ResourceUsage::ComputeWrite);

        let p_rt_accum = graph.add_pass("rt_accum", QueueType::Graphics, None, true, 0);
        let _ = graph.read(p_rt_accum, rr_v1, ResourceUsage::ComputeRead);

        let p_rt_denoise = graph.add_pass("rt_denoise", QueueType::Graphics, None, false, 0);
        let rf_v1 = graph.write(p_rt_denoise, rt_filtered, ResourceUsage::ComputeWrite);

        let p_composite = graph.add_pass("composite", QueueType::Graphics, None, true, 0);
        let _ = graph.read(p_composite, df_v2, ResourceUsage::FragmentRead);
        let _ = graph.read(p_composite, rf_v1, ResourceUsage::FragmentRead);

        let (err, blocks, unaliased, aliased) = graph.compile_with_cpu_aliasing(None);
        assert_eq!(err, CompileError::None);
        assert_eq!(blocks.len(), 2);
        assert_eq!(unaliased, 28 * 1024 * 1024);
        assert_eq!(aliased, 16 * 1024 * 1024);
    }

    #[test]
    fn test_wavefront_queues_alias_into_two_blocks() {
        let mut graph = FrameGraph::begin_frame(false);
        let ray_bytes = 24 * 1024 * 1024;
        let hit_bytes = 24 * 1024 * 1024;
        let shadow_bytes = 28 * 1024 * 1024;
        let gi_temp_bytes = 24 * 1024 * 1024;

        let wf_ray = graph.create_buffer(
            "wf_ray_queue",
            BufferDesc {
                size: ray_bytes,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let wf_hit = graph.create_buffer(
            "wf_hit_queue",
            BufferDesc {
                size: hit_bytes,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let wf_shadow = graph.create_buffer(
            "wf_shadow_queue",
            BufferDesc {
                size: shadow_bytes,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );
        let gi_temp = graph.create_buffer(
            "gi_reservoirs_temp",
            BufferDesc {
                size: gi_temp_bytes,
                usage: vk::BufferUsageFlags::STORAGE_BUFFER,
            },
            1,
        );

        let p_raygen = graph.add_pass("wf_raygen", QueueType::Graphics, None, false, 0);
        let ray_v1 = graph.write(p_raygen, wf_ray, ResourceUsage::ComputeWrite);

        let p_intersect = graph.add_pass("wf_intersect", QueueType::Graphics, None, false, 0);
        let _ = graph.read(p_intersect, ray_v1, ResourceUsage::ComputeRead);
        let hit_v1 = graph.write(p_intersect, wf_hit, ResourceUsage::ComputeWrite);

        let p_hit_shade = graph.add_pass("wf_hit_shade", QueueType::Graphics, None, false, 0);
        let _ = graph.read(p_hit_shade, hit_v1, ResourceUsage::ComputeRead);
        let shadow_v1 = graph.write(p_hit_shade, wf_shadow, ResourceUsage::ComputeWrite);

        let p_shadow = graph.add_pass("wf_shadow_traverse", QueueType::Graphics, None, true, 0);
        let _ = graph.read(p_shadow, shadow_v1, ResourceUsage::ComputeRead);

        let p_temporal = graph.add_pass("gi_restir_temporal", QueueType::Graphics, None, false, 0);
        let temp_v1 = graph.write(p_temporal, gi_temp, ResourceUsage::ComputeWrite);

        let p_spatial = graph.add_pass("gi_restir_spatial", QueueType::Graphics, None, true, 0);
        let _ = graph.read(p_spatial, temp_v1, ResourceUsage::ComputeRead);

        let (err, blocks, unaliased, aliased) = graph.compile_with_cpu_aliasing(None);
        assert_eq!(err, CompileError::None);
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            unaliased,
            ray_bytes + hit_bytes + shadow_bytes + gi_temp_bytes
        );
        assert_eq!(aliased, shadow_bytes + hit_bytes);
    }

    #[test]
    fn test_scaled_scene_blit_barriers() {
        let mut graph = FrameGraph::begin_frame(false);
        let mut scene_description =
            test_image_desc(vk::Format::B8G8R8A8_SRGB, vk::ImageAspectFlags::COLOR);
        scene_description.usage =
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
        let scene = graph.create_image("scene_color", scene_description, 0, 0);
        let swapchain = graph.import_image(
            "swapchain",
            vk::Image::null(),
            vk::ImageView::null(),
            vk::Format::B8G8R8A8_SRGB,
            scene_description.extent,
            vk::ImageAspectFlags::COLOR,
            vk::ImageLayout::UNDEFINED,
            1,
            1,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
        );

        let composite =
            graph.add_graphics_pass("composite", vk::Extent2D::default(), None, false, 0);
        let scene = graph.attach_color(
            composite,
            scene,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue::default(),
            false,
        );
        let upscale = graph.add_pass("upscale_scene", QueueType::Graphics, None, false, 0);
        let _ = graph.read(upscale, scene, ResourceUsage::TransferSrc);
        let swapchain = graph.write(upscale, swapchain, ResourceUsage::TransferDst);
        let ui = graph.add_graphics_pass("ui_overlay", vk::Extent2D::default(), None, true, 0);
        let swapchain = graph.attach_color(
            ui,
            swapchain,
            vk::AttachmentLoadOp::LOAD,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue::default(),
            false,
        );
        let present = graph.add_pass("present_transition", QueueType::Graphics, None, true, 0);
        let _ = graph.read(present, swapchain, ResourceUsage::Present);

        assert_eq!(graph.compile_with_cpu_aliasing(None).0, CompileError::None);
        assert_eq!(graph.execution_order, vec![composite, upscale, ui, present]);

        let upscale_barriers = &graph.passes[upscale.0 as usize].image_barriers;
        assert_eq!(upscale_barriers.len(), 2);
        let source = upscale_barriers
            .iter()
            .find(|barrier| barrier.new_layout == vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .unwrap();
        assert_eq!(source.old_layout, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
        assert_eq!(
            source.src_access_mask,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
        );
        assert_eq!(source.dst_stage_mask, vk::PipelineStageFlags2::TRANSFER);
        assert_eq!(source.dst_access_mask, vk::AccessFlags2::TRANSFER_READ);
        let destination = upscale_barriers
            .iter()
            .find(|barrier| barrier.new_layout == vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .unwrap();
        assert_eq!(destination.old_layout, vk::ImageLayout::UNDEFINED);
        assert_eq!(
            destination.src_stage_mask,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
        );
        assert_eq!(
            destination.dst_access_mask,
            vk::AccessFlags2::TRANSFER_WRITE
        );

        let ui_barrier = graph.passes[ui.0 as usize].image_barriers[0];
        assert_eq!(ui_barrier.old_layout, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
        assert_eq!(
            ui_barrier.new_layout,
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
        );
        assert_eq!(ui_barrier.src_stage_mask, vk::PipelineStageFlags2::TRANSFER);
        assert_eq!(ui_barrier.src_access_mask, vk::AccessFlags2::TRANSFER_WRITE);
        assert!(
            ui_barrier
                .dst_access_mask
                .contains(vk::AccessFlags2::COLOR_ATTACHMENT_READ)
        );
    }
}
