use std::hint::black_box;

use ash::vk;
use gungraun::{library_benchmark, library_benchmark_group, main};
use vox_framegraph::{
    BufferDesc, FrameGraph, ImageDesc, QueueType, ResourceUsage, build_transient_memory_report,
    plan_aliasing_cpu,
};

fn build_sample_frame_graph() -> FrameGraph {
    let mut graph = FrameGraph::begin_frame(true);
    let image_desc = ImageDesc {
        extent: vk::Extent3D {
            width: 1280,
            height: 720,
            depth: 1,
        },
        format: vk::Format::R16G16B16A16_SFLOAT,
        usage: vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
        aspect: vk::ImageAspectFlags::COLOR,
        mip_levels: 1,
        array_layers: 1,
    };
    let depth_desc = ImageDesc {
        format: vk::Format::D32_SFLOAT,
        usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
        aspect: vk::ImageAspectFlags::DEPTH,
        ..image_desc
    };
    let buffer_desc = BufferDesc {
        size: 1024 * 1024,
        usage: vk::BufferUsageFlags::STORAGE_BUFFER,
    };

    let depth = graph.create_image("depth", depth_desc, 0, 1);
    let gbuffer = graph.create_image("gbuffer", image_desc, 0, 1);
    let scratch_a = graph.create_buffer("scratch_a", buffer_desc, 1);
    let scratch_b = graph.create_buffer("scratch_b", buffer_desc, 1);
    let light_out = graph.create_image("light_out", image_desc, 0, 1);
    let rt_out = graph.create_image("rt_out", image_desc, 0, 1);
    let final_img = graph.create_image("final_img", image_desc, 0, 1);

    let p0 = graph.add_pass("BuildWorkQueue", QueueType::Graphics, None, false, 0);
    let a1 = graph.write(p0, scratch_a, ResourceUsage::ComputeWrite);

    let p1 = graph.add_pass("DrawMeshP1", QueueType::Graphics, None, false, 0);
    let _ = graph.read(p1, a1, ResourceUsage::MeshShaderRead);
    let d1 = graph.write(p1, depth, ResourceUsage::DepthAttachmentWrite);
    let g1 = graph.write(p1, gbuffer, ResourceUsage::ColorAttachmentWrite);

    let p2 = graph.add_pass("LightGrid", QueueType::AsyncCompute, None, false, 0);
    let b1 = graph.write(p2, scratch_b, ResourceUsage::ComputeWrite);

    let p3 = graph.add_pass("DirectLighting", QueueType::Graphics, None, false, 0);
    let _ = graph.read(p3, d1, ResourceUsage::DepthSampledRead);
    let _ = graph.read(p3, g1, ResourceUsage::SampledRead);
    let _ = graph.read(p3, b1, ResourceUsage::ComputeRead);
    let l1 = graph.write(p3, light_out, ResourceUsage::ComputeWrite);

    let p4 = graph.add_pass("RtTrace", QueueType::Graphics, None, false, 0);
    let _ = graph.read(p4, d1, ResourceUsage::DepthSampledRead);
    let r1 = graph.write(p4, rt_out, ResourceUsage::ComputeWrite);

    let p5 = graph.add_pass("Composite", QueueType::Graphics, None, true, 0);
    let _ = graph.read(p5, l1, ResourceUsage::SampledRead);
    let _ = graph.read(p5, r1, ResourceUsage::SampledRead);
    let f1 = graph.write(p5, final_img, ResourceUsage::ColorAttachmentWrite);

    graph.set_backbuffer_target(f1);
    graph
}

#[library_benchmark]
fn bench_framegraph_compile_and_alias() -> u64 {
    let mut graph = build_sample_frame_graph();
    let _ = graph.compile(None);
    let (blocks, _unaliased, aliased) = plan_aliasing_cpu(&mut graph);
    let report = build_transient_memory_report(&graph, aliased, blocks.len());
    black_box(report.total_logical_bytes + report.peak_live_bytes)
}

library_benchmark_group!(
    name = framegraph_group;
    benchmarks = bench_framegraph_compile_and_alias
);

main!(library_benchmark_groups = framegraph_group);
