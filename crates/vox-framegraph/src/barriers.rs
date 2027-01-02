use ash::vk;

use crate::types::{
    CrossQueueDependency, FrameGraph, GeometryPipelineKind, INVALID_PASS, INVALID_RESOURCE,
    PassHandle, QueueType, ResourceKind, ResourceUsage, SyncState, TransientResourcePool,
};

pub fn usage_to_sync_state(
    usage: ResourceUsage,
    geometry_pipeline: GeometryPipelineKind,
) -> SyncState {
    match usage {
        ResourceUsage::ComputeRead => SyncState {
            stage: vk::PipelineStageFlags2::COMPUTE_SHADER,
            access: vk::AccessFlags2::SHADER_STORAGE_READ,
            layout: vk::ImageLayout::GENERAL,
            is_write: false,
        },
        ResourceUsage::ComputeWrite => SyncState {
            stage: vk::PipelineStageFlags2::COMPUTE_SHADER,
            access: vk::AccessFlags2::SHADER_STORAGE_WRITE,
            layout: vk::ImageLayout::GENERAL,
            is_write: true,
        },
        ResourceUsage::ComputeReadWrite => SyncState {
            stage: vk::PipelineStageFlags2::COMPUTE_SHADER,
            access: vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE,
            layout: vk::ImageLayout::GENERAL,
            is_write: true,
        },
        ResourceUsage::IndirectRead => SyncState {
            stage: vk::PipelineStageFlags2::DRAW_INDIRECT,
            access: vk::AccessFlags2::INDIRECT_COMMAND_READ,
            layout: vk::ImageLayout::UNDEFINED,
            is_write: false,
        },
        ResourceUsage::GeometryRead => SyncState {
            stage: geometry_pipeline.geometry_pipeline_stage(),
            access: vk::AccessFlags2::SHADER_STORAGE_READ,
            layout: vk::ImageLayout::UNDEFINED,
            is_write: false,
        },
        ResourceUsage::FragmentRead => SyncState {
            stage: vk::PipelineStageFlags2::FRAGMENT_SHADER,
            access: vk::AccessFlags2::SHADER_STORAGE_READ,
            layout: vk::ImageLayout::GENERAL,
            is_write: false,
        },
        ResourceUsage::SampledRead | ResourceUsage::DepthSampledRead => SyncState {
            stage: vk::PipelineStageFlags2::FRAGMENT_SHADER
                | vk::PipelineStageFlags2::COMPUTE_SHADER,
            access: vk::AccessFlags2::SHADER_SAMPLED_READ,
            layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            is_write: false,
        },
        ResourceUsage::ColorAttachmentWrite => SyncState {
            stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
            access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            is_write: true,
        },
        ResourceUsage::ColorAttachmentReadWrite => SyncState {
            stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
            access: vk::AccessFlags2::COLOR_ATTACHMENT_READ
                | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            is_write: true,
        },
        ResourceUsage::DepthAttachmentWrite => SyncState {
            stage: vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
            access: vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
            layout: vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
            is_write: true,
        },
        ResourceUsage::DepthAttachmentReadOnly => SyncState {
            stage: vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS
                | vk::PipelineStageFlags2::FRAGMENT_SHADER,
            access: vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                | vk::AccessFlags2::SHADER_SAMPLED_READ,
            layout: vk::ImageLayout::DEPTH_READ_ONLY_OPTIMAL,
            is_write: false,
        },
        ResourceUsage::TransferSrc => SyncState {
            stage: vk::PipelineStageFlags2::TRANSFER,
            access: vk::AccessFlags2::TRANSFER_READ,
            layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            is_write: false,
        },
        ResourceUsage::TransferDst => SyncState {
            stage: vk::PipelineStageFlags2::TRANSFER,
            access: vk::AccessFlags2::TRANSFER_WRITE,
            layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            is_write: true,
        },
        ResourceUsage::Present => SyncState {
            stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
            access: vk::AccessFlags2::NONE,
            layout: vk::ImageLayout::PRESENT_SRC_KHR,
            is_write: false,
        },
    }
}

pub(crate) fn infer_barriers(
    frame_graph: &mut FrameGraph,
    mut transient_pool: Option<&mut TransientResourcePool>,
) {
    let physical_count = frame_graph.physical_resources.len();
    if physical_count == 0 {
        return;
    }

    let mut last_sync = vec![SyncState::default(); physical_count];
    let mut last_queue = vec![QueueType::Graphics; physical_count];
    let mut last_pass = vec![INVALID_PASS; physical_count];
    let mut has_last_pass = vec![false; physical_count];
    let mut written_this_frame = vec![false; physical_count];
    let mut has_pending_write = vec![false; physical_count];
    let mut pending_write_sync = vec![SyncState::default(); physical_count];
    let mut synced_readers_stage = vec![vk::PipelineStageFlags2::empty(); physical_count];
    let mut synced_readers_access = vec![vk::AccessFlags2::empty(); physical_count];

    let mut max_block_index: isize = -1;
    for (physical_index, physical_resource) in frame_graph.physical_resources.iter().enumerate() {
        let initial_stage = if physical_resource.initial_stage.is_empty() {
            vk::PipelineStageFlags2::TOP_OF_PIPE
        } else {
            physical_resource.initial_stage
        };
        last_sync[physical_index] = SyncState {
            stage: initial_stage,
            access: vk::AccessFlags2::empty(),
            layout: physical_resource.initial_layout,
            is_write: false,
        };
        if physical_resource.backing_block_index > max_block_index {
            max_block_index = physical_resource.backing_block_index;
        }
    }

    let block_count = if max_block_index >= 0 {
        (max_block_index + 1) as usize
    } else {
        0
    };
    let mut block_has_owner = vec![false; block_count];
    let mut block_last_owner = vec![0usize; block_count];
    let mut block_last_sync = vec![SyncState::default(); block_count];
    let mut block_last_queue = vec![QueueType::Graphics; block_count];

    let mut touched = vec![false; physical_count];
    let mut merged_sync = vec![SyncState::default(); physical_count];
    let mut touched_order: Vec<usize> = Vec::with_capacity(physical_count);

    let execution_order: Vec<PassHandle> = frame_graph.execution_order.clone();
    for pass_handle in execution_order {
        if pass_handle == INVALID_PASS || (pass_handle.0 as usize) >= frame_graph.passes.len() {
            continue;
        }
        let pass_index = pass_handle.0 as usize;
        let effective_queue = if frame_graph.has_async_compute {
            frame_graph.passes[pass_index].queue
        } else {
            QueueType::Graphics
        };

        let color_count = frame_graph.passes[pass_index].color_attachment_count as usize;
        for attachment_index in 0..color_count {
            let color_attachment =
                &mut frame_graph.passes[pass_index].color_attachments[attachment_index];
            if !color_attachment.infer_load_op {
                continue;
            }
            if color_attachment.handle == INVALID_RESOURCE
                || (color_attachment.handle.0 as usize) >= frame_graph.virtual_resources.len()
            {
                continue;
            }
            let physical_id = frame_graph.virtual_resources[color_attachment.handle.0 as usize]
                .physical_id as usize;
            if physical_id >= physical_count {
                continue;
            }
            color_attachment.load_op = if written_this_frame[physical_id] {
                vk::AttachmentLoadOp::LOAD
            } else {
                vk::AttachmentLoadOp::CLEAR
            };
        }

        let reads = frame_graph.passes[pass_index].reads.clone();
        for access in reads {
            if access.handle == INVALID_RESOURCE
                || (access.handle.0 as usize) >= frame_graph.virtual_resources.len()
            {
                continue;
            }
            let physical_id =
                frame_graph.virtual_resources[access.handle.0 as usize].physical_id as usize;
            if physical_id >= physical_count {
                continue;
            }
            let access_sync = usage_to_sync_state(access.usage, frame_graph.geometry_pipeline);
            if !touched[physical_id] {
                touched[physical_id] = true;
                merged_sync[physical_id] = access_sync;
                touched_order.push(physical_id);
            } else {
                merged_sync[physical_id].stage |= access_sync.stage;
                merged_sync[physical_id].access |= access_sync.access;
                if merged_sync[physical_id].layout == vk::ImageLayout::UNDEFINED
                    && access_sync.layout != vk::ImageLayout::UNDEFINED
                {
                    merged_sync[physical_id].layout = access_sync.layout;
                }
            }
        }

        let writes = frame_graph.passes[pass_index].writes.clone();
        for access in writes {
            if access.handle == INVALID_RESOURCE
                || (access.handle.0 as usize) >= frame_graph.virtual_resources.len()
            {
                continue;
            }
            let physical_id =
                frame_graph.virtual_resources[access.handle.0 as usize].physical_id as usize;
            if physical_id >= physical_count {
                continue;
            }
            let access_sync = usage_to_sync_state(access.usage, frame_graph.geometry_pipeline);
            if !touched[physical_id] {
                touched[physical_id] = true;
                merged_sync[physical_id] = access_sync;
                touched_order.push(physical_id);
            } else {
                merged_sync[physical_id].stage |= access_sync.stage;
                merged_sync[physical_id].access |= access_sync.access;
                merged_sync[physical_id].is_write =
                    merged_sync[physical_id].is_write || access_sync.is_write;
                if access_sync.layout != vk::ImageLayout::UNDEFINED {
                    merged_sync[physical_id].layout = access_sync.layout;
                }
            }
        }

        for &physical_id in &touched_order {
            touched[physical_id] = false;
            let physical_kind = frame_graph.physical_resources[physical_id].kind;
            let physical_name = frame_graph.physical_resources[physical_id].name.clone();
            let physical_vk_buffer = frame_graph.physical_resources[physical_id].vk_buffer;
            let physical_vk_image = frame_graph.physical_resources[physical_id].vk_image;
            let physical_image_desc = frame_graph.physical_resources[physical_id].image_desc;
            let block_index = frame_graph.physical_resources[physical_id].backing_block_index;

            let destination_sync = merged_sync[physical_id];
            let mut previous_sync = last_sync[physical_id];

            let mut cross_queue_handoff = false;
            if frame_graph.has_async_compute
                && has_last_pass[physical_id]
                && last_queue[physical_id] != effective_queue
            {
                cross_queue_handoff = true;
                frame_graph
                    .cross_queue_dependencies
                    .push(CrossQueueDependency {
                        source_queue: last_queue[physical_id],
                        destination_queue: effective_queue,
                        source_pass: last_pass[physical_id],
                        destination_pass: pass_handle,
                        physical_id: physical_id as u32,
                    });
            }

            let mut aliased_owner_changed = false;
            let mut inter_frame_block_sync = false;
            let mut preserved_single_owner_layout = vk::ImageLayout::UNDEFINED;

            if block_index >= 0 {
                let block_idx = block_index as usize;
                if block_has_owner[block_idx] {
                    if block_last_owner[block_idx] != physical_id {
                        aliased_owner_changed = true;
                        let old_owner = block_last_owner[block_idx];
                        previous_sync = block_last_sync[block_idx];
                        previous_sync.stage = pending_write_sync[old_owner].stage
                            | synced_readers_stage[old_owner]
                            | block_last_sync[block_idx].stage;
                        previous_sync.access = if has_pending_write[old_owner] {
                            pending_write_sync[old_owner].access
                        } else {
                            vk::AccessFlags2::empty()
                        };
                        if frame_graph.has_async_compute
                            && block_last_queue[block_idx] == QueueType::Graphics
                            && effective_queue == QueueType::AsyncCompute
                        {
                            frame_graph.inter_frame_async_wait_required = true;
                        }
                    }
                } else {
                    if let Some(pool) = transient_pool.as_deref() {
                        if block_idx < pool.memory_blocks.len() {
                            let pool_block = &pool.memory_blocks[block_idx];
                            if !pool_block.last_frame_stage.is_empty() {
                                inter_frame_block_sync = true;
                                previous_sync.stage = pool_block.last_frame_stage;
                                previous_sync.access = pool_block.last_frame_access;
                                if pool_block.last_frame_owner_name == physical_name
                                    && pool_block.last_frame_layout != vk::ImageLayout::UNDEFINED
                                {
                                    preserved_single_owner_layout = pool_block.last_frame_layout;
                                }
                            }
                        }
                    }
                    if frame_graph.has_async_compute && effective_queue == QueueType::AsyncCompute {
                        frame_graph.inter_frame_async_wait_required = true;
                    }
                }
            }

            let old_layout = if inter_frame_block_sync {
                preserved_single_owner_layout
            } else if aliased_owner_changed {
                vk::ImageLayout::UNDEFINED
            } else {
                previous_sync.layout
            };
            let layout_changed =
                physical_kind == ResourceKind::Image && old_layout != destination_sync.layout;
            let mut emit_barrier = false;

            if cross_queue_handoff {
                if physical_kind == ResourceKind::Image && layout_changed {
                    previous_sync.stage = vk::PipelineStageFlags2::TOP_OF_PIPE;
                    previous_sync.access = vk::AccessFlags2::empty();
                    emit_barrier = true;
                }
            } else if aliased_owner_changed || inter_frame_block_sync {
                emit_barrier = true;
            } else if destination_sync.is_write {
                if has_pending_write[physical_id] {
                    previous_sync = pending_write_sync[physical_id];
                    previous_sync.stage |= synced_readers_stage[physical_id];
                    previous_sync.access |= synced_readers_access[physical_id];
                    emit_barrier = true;
                } else if layout_changed || has_last_pass[physical_id] {
                    if !synced_readers_stage[physical_id].is_empty() {
                        previous_sync.stage = synced_readers_stage[physical_id];
                    }
                    previous_sync.access = vk::AccessFlags2::empty();
                    emit_barrier = true;
                }
            } else {
                let needs_write_sync = has_pending_write[physical_id]
                    && (((destination_sync.stage & synced_readers_stage[physical_id])
                        != destination_sync.stage)
                        || ((destination_sync.access & synced_readers_access[physical_id])
                            != destination_sync.access));
                if layout_changed || needs_write_sync {
                    if has_pending_write[physical_id] {
                        previous_sync.stage = pending_write_sync[physical_id].stage;
                        previous_sync.access = pending_write_sync[physical_id].access;
                    }
                    emit_barrier = true;
                }
            }

            if emit_barrier {
                if physical_kind == ResourceKind::Buffer {
                    frame_graph.passes[pass_index].buffer_barriers.push(
                        vk::BufferMemoryBarrier2::default()
                            .src_stage_mask(previous_sync.stage)
                            .src_access_mask(previous_sync.access)
                            .dst_stage_mask(destination_sync.stage)
                            .dst_access_mask(destination_sync.access)
                            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                            .buffer(physical_vk_buffer)
                            .offset(0)
                            .size(vk::WHOLE_SIZE),
                    );
                } else if physical_kind == ResourceKind::Image {
                    frame_graph.passes[pass_index].image_barriers.push(
                        vk::ImageMemoryBarrier2::default()
                            .src_stage_mask(previous_sync.stage)
                            .src_access_mask(previous_sync.access)
                            .dst_stage_mask(destination_sync.stage)
                            .dst_access_mask(destination_sync.access)
                            .old_layout(old_layout)
                            .new_layout(destination_sync.layout)
                            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                            .image(physical_vk_image)
                            .subresource_range(vk::ImageSubresourceRange {
                                aspect_mask: physical_image_desc.aspect,
                                base_mip_level: 0,
                                level_count: physical_image_desc.mip_levels.max(1),
                                base_array_layer: 0,
                                layer_count: physical_image_desc.array_layers.max(1),
                            }),
                    );
                    if aliased_owner_changed {
                        frame_graph.passes[pass_index].aliased_image_transitions += 1;
                    }
                }
                frame_graph.total_barriers += 1;
            }

            last_sync[physical_id] = destination_sync;
            last_queue[physical_id] = effective_queue;
            last_pass[physical_id] = pass_handle;
            has_last_pass[physical_id] = true;
            if destination_sync.is_write {
                written_this_frame[physical_id] = true;
                has_pending_write[physical_id] = true;
                pending_write_sync[physical_id] = destination_sync;
                synced_readers_stage[physical_id] = vk::PipelineStageFlags2::empty();
                synced_readers_access[physical_id] = vk::AccessFlags2::empty();
            } else {
                synced_readers_stage[physical_id] |= destination_sync.stage;
                synced_readers_access[physical_id] |= destination_sync.access;
            }
            if block_index >= 0 {
                let block_idx = block_index as usize;
                block_has_owner[block_idx] = true;
                block_last_owner[block_idx] = physical_id;
                block_last_sync[block_idx] = destination_sync;
                block_last_queue[block_idx] = effective_queue;
            }
        }

        touched_order.clear();
    }

    if let Some(pool) = transient_pool.as_deref_mut() {
        let limit = block_count.min(pool.memory_blocks.len());
        for block_idx in 0..limit {
            if !block_has_owner[block_idx] {
                continue;
            }
            let owner = block_last_owner[block_idx];
            pool.memory_blocks[block_idx].last_frame_stage = pending_write_sync[owner].stage
                | synced_readers_stage[owner]
                | block_last_sync[block_idx].stage;
            pool.memory_blocks[block_idx].last_frame_access = if has_pending_write[owner] {
                pending_write_sync[owner].access
            } else {
                vk::AccessFlags2::empty()
            };
            pool.memory_blocks[block_idx].last_frame_owner_name =
                frame_graph.physical_resources[owner].name.clone();
            pool.memory_blocks[block_idx].last_frame_layout = block_last_sync[block_idx].layout;
        }
    }
}
