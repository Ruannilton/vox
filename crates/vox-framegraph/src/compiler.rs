use crate::barriers::infer_barriers;
use crate::transient_pool::plan_aliasing_cpu;
use crate::types::{
    AliasedMemoryBlock, CompileError, FrameGraph, INVALID_BLOCK, INVALID_PASS, INVALID_RESOURCE,
    PassHandle, QueueType, ResourceHandle, TransientResourcePool,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Unvisited,
    Visiting,
    Visited,
}

impl FrameGraph {
    pub fn compile(
        &mut self,
        mut transient_pool: Option<&mut TransientResourcePool>,
    ) -> CompileError {
        let error = compile_topology_and_lifetimes(self);
        if error != CompileError::None {
            return error;
        }
        infer_barriers(self, transient_pool.as_deref_mut());
        CompileError::None
    }

    pub fn compile_with_cpu_aliasing(
        &mut self,
        mut transient_pool: Option<&mut TransientResourcePool>,
    ) -> (CompileError, Vec<AliasedMemoryBlock>, u64, u64) {
        let error = compile_topology_and_lifetimes(self);
        if error != CompileError::None {
            return (error, Vec::new(), 0, 0);
        }
        let (blocks, unaliased_bytes, aliased_bytes) = plan_aliasing_cpu(self);
        infer_barriers(self, transient_pool.as_deref_mut());
        (CompileError::None, blocks, unaliased_bytes, aliased_bytes)
    }

    pub fn compile_vulkan(
        &mut self,
        device: &ash::Device,
        allocator: &vk_mem::Allocator,
        transient_pool: &mut TransientResourcePool,
    ) -> Result<(), CompileError> {
        let error = compile_topology_and_lifetimes(self);
        if error != CompileError::None {
            return Err(error);
        }
        if transient_pool
            .materialize_vulkan(device, allocator, self)
            .is_err()
        {
            return Err(CompileError::InvalidHandle);
        }
        infer_barriers(self, Some(transient_pool));
        Ok(())
    }
}

fn compile_topology_and_lifetimes(frame_graph: &mut FrameGraph) -> CompileError {
    frame_graph.execution_order.clear();
    frame_graph.graphics_order.clear();
    frame_graph.async_compute_order.clear();
    frame_graph.cross_queue_dependencies.clear();
    frame_graph.total_barriers = 0;
    frame_graph.culled_pass_count = 0;
    frame_graph.inter_frame_async_wait_required = false;

    for pass_node in &mut frame_graph.passes {
        pass_node.culled = true;
        pass_node.buffer_barriers.clear();
        pass_node.image_barriers.clear();
        pass_node.aliased_image_transitions = 0;
    }

    for physical_resource in &mut frame_graph.physical_resources {
        physical_resource.first_pass = isize::MAX;
        physical_resource.last_pass = -1;
        physical_resource.backing_block_index = INVALID_BLOCK;
    }

    for virtual_resource in &mut frame_graph.virtual_resources {
        virtual_resource.ref_count = 0;
    }

    let virtual_count = frame_graph.virtual_resources.len() as u64;
    for pass_node in &frame_graph.passes {
        for access in &pass_node.reads {
            if access.handle.0 as u64 >= virtual_count {
                return CompileError::InvalidHandle;
            }
        }
        for access in &pass_node.writes {
            if access.handle.0 as u64 >= virtual_count {
                return CompileError::InvalidHandle;
            }
        }
    }

    if frame_graph.backbuffer_target != INVALID_RESOURCE
        && frame_graph.backbuffer_target.0 as u64 >= virtual_count
    {
        return CompileError::InvalidHandle;
    }

    let mut visit_states = vec![VisitState::Unvisited; frame_graph.passes.len()];

    for pass_index in 0..frame_graph.passes.len() {
        if frame_graph.passes[pass_index].has_side_effects
            && visit_states[pass_index] == VisitState::Unvisited
        {
            let error = visit_pass_dfs(
                frame_graph,
                PassHandle(pass_index as u32),
                &mut visit_states,
            );
            if error != CompileError::None {
                return error;
            }
        }
    }

    if frame_graph.backbuffer_target != INVALID_RESOURCE {
        let backbuffer_index = frame_graph.backbuffer_target.0 as usize;
        frame_graph.virtual_resources[backbuffer_index].ref_count += 1;
        let producer = frame_graph.virtual_resources[backbuffer_index].producer;
        if producer != INVALID_PASS {
            let error = visit_pass_dfs(frame_graph, producer, &mut visit_states);
            if error != CompileError::None {
                return error;
            }
        }
    }

    for pass_node in &frame_graph.passes {
        if pass_node.culled {
            frame_graph.culled_pass_count += 1;
        }
    }

    for &pass_handle in &frame_graph.execution_order {
        let queue = frame_graph.passes[pass_handle.0 as usize].queue;
        if !frame_graph.has_async_compute || queue == QueueType::Graphics {
            frame_graph.graphics_order.push(pass_handle);
        } else {
            frame_graph.async_compute_order.push(pass_handle);
        }
    }

    let physical_count = frame_graph.physical_resources.len();
    for execution_index in 0..frame_graph.execution_order.len() {
        let pass_handle = frame_graph.execution_order[execution_index];
        let queue = frame_graph.passes[pass_handle.0 as usize].queue;
        let effective_index = if frame_graph.has_async_compute && queue == QueueType::AsyncCompute {
            0isize
        } else {
            execution_index as isize
        };
        let reads: Vec<ResourceHandle> = frame_graph.passes[pass_handle.0 as usize]
            .reads
            .iter()
            .map(|access| access.handle)
            .collect();
        let writes: Vec<ResourceHandle> = frame_graph.passes[pass_handle.0 as usize]
            .writes
            .iter()
            .map(|access| access.handle)
            .collect();
        for handle in reads {
            update_physical_resource_lifetime(frame_graph, handle, effective_index, physical_count);
        }
        for handle in writes {
            update_physical_resource_lifetime(frame_graph, handle, effective_index, physical_count);
        }
    }

    CompileError::None
}

fn visit_pass_dfs(
    frame_graph: &mut FrameGraph,
    pass_handle: PassHandle,
    visit_states: &mut [VisitState],
) -> CompileError {
    if pass_handle == INVALID_PASS || (pass_handle.0 as usize) >= frame_graph.passes.len() {
        return CompileError::InvalidHandle;
    }

    let pass_index = pass_handle.0 as usize;
    match visit_states[pass_index] {
        VisitState::Visited => return CompileError::None,
        VisitState::Visiting => return CompileError::CycleDetected,
        VisitState::Unvisited => {}
    }

    visit_states[pass_index] = VisitState::Visiting;

    let read_handles: Vec<ResourceHandle> = frame_graph.passes[pass_index]
        .reads
        .iter()
        .map(|access| access.handle)
        .collect();
    for handle in read_handles {
        let virtual_index = handle.0 as usize;
        frame_graph.virtual_resources[virtual_index].ref_count += 1;
        let producer = frame_graph.virtual_resources[virtual_index].producer;
        if producer != INVALID_PASS {
            let error = visit_pass_dfs(frame_graph, producer, visit_states);
            if error != CompileError::None {
                return error;
            }
        }
    }

    visit_states[pass_index] = VisitState::Visited;
    frame_graph.passes[pass_index].culled = false;
    frame_graph.execution_order.push(pass_handle);
    CompileError::None
}

fn update_physical_resource_lifetime(
    frame_graph: &mut FrameGraph,
    resource_handle: ResourceHandle,
    execution_index: isize,
    physical_count: usize,
) {
    let physical_id =
        frame_graph.virtual_resources[resource_handle.0 as usize].physical_id as usize;
    if physical_id >= physical_count {
        return;
    }
    let physical = &mut frame_graph.physical_resources[physical_id];
    if execution_index < physical.first_pass {
        physical.first_pass = execution_index;
    }
    if execution_index > physical.last_pass {
        physical.last_pass = execution_index;
    }
}
