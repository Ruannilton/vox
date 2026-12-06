package engine

import vma "shared:vma"
import vk "vendor:vulkan"

QueueType :: enum {
	Graphics,
	Compute,
	Transfer,
}

QueueTuple :: struct {
	queue:       vk.Queue,
	familyIndex: u32,
}

FrameResource :: struct {
	vkCommandPool:           vk.CommandPool,
	vkCommandBuffer:         vk.CommandBuffer,
	vkPostJoinCommandBuffer: vk.CommandBuffer,
	vkAsyncCommandPool:      vk.CommandPool,
	vkAsyncCommandBuffer:    vk.CommandBuffer,
	vkAcquireSemaphore:      vk.Semaphore,
}

SwapChainFrameData :: struct {
	vkPresentSemaphore: vk.Semaphore,
	image:              vk.Image,
	image_view:         vk.ImageView,
}

PresentationInfo :: struct {
	vkSwapChain:         vk.SwapchainKHR,
	swapChainImageCount: u32,
	width:               u32,
	height:              u32,
	frames:              []SwapChainFrameData,
	format:              vk.Format,
	imageIndex:          u32,
}

DepthBuffer :: struct {
	vkImage:       vk.Image,
	vkImageView:   vk.ImageView,
	vmaAllocation: vma.Allocation,
	format:        vk.Format,
}

FramePlan :: struct {
	signal_value:              u64,
	skip_frame:                bool,
	visible_count:             u32,
	coarse_visible_count:      u32,
	edit_job_count:            u32,
	light_job_count:           u32,
	compute_wait_value:        u64,
	coarse_compute_wait_value: u64,
	frame_resource:            ^FrameResource,
	swapchain_frame:           SwapChainFrameData,
}