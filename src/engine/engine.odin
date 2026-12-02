package engine

import "base:runtime"
import "core:c"
import "core:log"
import "core:os"
import glm "core:math/linalg/glsl"
import vma "shared:vma"
import "vendor:glfw"
import vk "vendor:vulkan"

MAX_FRAMES_IN_FLIGHT :: 4
ACQUIRE_TIMEOUT_NANOSECONDS :: 100_000_000

VoxEngine :: struct {
	runtimeContext:           runtime.Context,
	glfwWindow:               glfw.WindowHandle,
	windowWidth:              u32,
	windowHeight:             u32,
	vkInstance:               vk.Instance,
	vkDebugMessenger:         vk.DebugUtilsMessengerEXT,
	vkSurface:                vk.SurfaceKHR,
	vkPhysicalDevice:                       vk.PhysicalDevice,
	vkDevice:                               vk.Device,
	device_sampler_anisotropy_supported:    bool,
	device_sampler_filter_minmax_supported: bool,
	device_buffer_device_address_supported: bool,
	device_push_descriptor_supported:       bool,
	device_max_sampler_anisotropy:          f32,
	device_max_sampler_lod_bias:         f32,
	queues:                              [QueueType]QueueTuple,
	presentation:             PresentationInfo,
	vmaAllocator:             vma.Allocator,
	depthBuffer:              DepthBuffer,
	frameData:                [MAX_FRAMES_IN_FLIGHT]FrameResource,
	timelineSemaphore:           vk.Semaphore,
	computeTimelineSemaphore:    vk.Semaphore,
	asyncFrameTimelineSemaphore: vk.Semaphore,
	currentTimelineValue:        u64,
	nextTimelineValue:           u64,
	nextAsyncTimelineValue:      u64,
	async_frame_graph_enabled:   bool,
	descriptorSetLayout:            vk.DescriptorSetLayout,
	rtDescriptorSetLayout:          vk.DescriptorSetLayout,
	hizDescriptorSetLayout:         vk.DescriptorSetLayout,
	entityLightDescriptorSetLayout: vk.DescriptorSetLayout,
	graphicsPipelineLayout:         vk.PipelineLayout,
	computePipelineLayout:          vk.PipelineLayout,
	validationLayersEnabled:  bool,
	swapchainNeedsRecreate:   bool,
	deltaTime:                f64,
	lastFrameTime:            f64,
	currentTime:              f64,
	tick:                     u64,
	frameIndex:               u32,
}

app: VoxEngine

CreateEngine :: proc(width: u32 = 800, height: u32 = 600) {
	app = {
		windowWidth       = width,
		windowHeight      = height,
		runtimeContext    = context,
		deltaTime              = 0.0,
		lastFrameTime          = glfw.GetTime(),
		currentTime            = 0.0,
		tick                   = 0,
		nextTimelineValue      = u64(config.frames_in_flight) + 1,
		nextAsyncTimelineValue = 1,
	}

	init_glfw()
	create_vulkan_instance()
	create_vulkan_surface()
	create_vulkan_device()
	gpu_queues_init()
	app.async_frame_graph_enabled =
		!disable_async_compute_flag &&
		!gpu_queue_manager.same_queue_handle &&
		app.queues[.Graphics].familyIndex != app.queues[.Compute].familyIndex
	log.infof(
		"Frame Graph Async Compute: {} (graphics_family={}, compute_family={})",
		app.async_frame_graph_enabled,
		app.queues[.Graphics].familyIndex,
		app.queues[.Compute].familyIndex,
	)
	create_vma_allocator()
	config_validate_machine()
	create_swap_chain()
	app.depthBuffer.format = .D32_SFLOAT
	create_sync_objects()
	create_frame_data()
	create_descriptor_layouts()
	telemetry_init()
	render_graph_init()
	log.info("Engine created successfully")
}

DestroyEngine :: proc() {
	gpu_device_wait_idle()
	render_graph_destroy()
	telemetry_destroy()
	destroy_descriptor_layouts()
	destroy_frame_data()
	destroy_sync_objects()
	destroy_swap_chain()
	destroy_vma_allocator()
	gpu_queues_destroy()
	destroy_vulkan_device()
	destroy_vulkan_surface()
	destroy_vulkan_instance()
	glfw.DestroyWindow(app.glfwWindow)
	glfw.Terminate()
}

Update :: proc() {
	current_time_value := glfw.GetTime()
	app.deltaTime = current_time_value - app.lastFrameTime
	app.lastFrameTime = app.currentTime
	app.currentTime = current_time_value
	app.tick += 1
	app.frameIndex = (app.frameIndex + 1) % config.frames_in_flight
	app.currentTimelineValue = app.nextTimelineValue
	app.nextTimelineValue += 1
}

AcquireNextImage :: proc() -> (frame: SwapChainFrameData, ok: bool) {
	if app.swapchainNeedsRecreate {
		if !recreate_swapchain() {
			return {}, false
		}
	}

	acquired_image_index: u32
	acquire_result := vk.AcquireNextImageKHR(
		app.vkDevice,
		app.presentation.vkSwapChain,
		ACQUIRE_TIMEOUT_NANOSECONDS,
		app.frameData[app.frameIndex].vkAcquireSemaphore,
		0,
		&acquired_image_index,
	)
	if acquire_result == .TIMEOUT || acquire_result == .NOT_READY {
		return {}, false
	}
	if acquire_result == .ERROR_OUT_OF_DATE_KHR || acquire_result == .SUBOPTIMAL_KHR {
		app.swapchainNeedsRecreate = true
		return {}, false
	}
	vk_check(acquire_result)
	app.presentation.imageIndex = acquired_image_index
	return app.presentation.frames[acquired_image_index], true
}

AcquireFrameResource :: proc() -> ^FrameResource {
	return &app.frameData[app.frameIndex]
}

Present :: proc() {
	current_image_index := app.presentation.imageIndex
	swapchain_frame := &app.presentation.frames[current_image_index]
	present_info := vk.PresentInfoKHR {
		sType              = .PRESENT_INFO_KHR,
		waitSemaphoreCount = 1,
		pWaitSemaphores    = &swapchain_frame.vkPresentSemaphore,
		pSwapchains        = &app.presentation.vkSwapChain,
		pImageIndices      = &current_image_index,
		swapchainCount     = 1,
	}
	present_result := gpu_queue_present(&present_info)
	if present_result == .ERROR_OUT_OF_DATE_KHR || present_result == .SUBOPTIMAL_KHR {
		app.swapchainNeedsRecreate = true
	} else {
		vk_check(present_result)
	}
}

CancelFrameReservation :: proc() {
	app.frameIndex = (app.frameIndex + config.frames_in_flight - 1) % config.frames_in_flight
	app.currentTimelineValue -= 1
	app.nextTimelineValue -= 1
}

WaitTimelineSemaphore :: proc() -> u64 {
	signal_value := app.currentTimelineValue
	wait_value := signal_value - u64(config.frames_in_flight)

	if TracingIsConnected() {
		completed_before: u64
		vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_before))
		pending_delta := i64(wait_value) - i64(completed_before)
		if pending_delta < 0 do pending_delta = 0
		PlotInt("wait_timeline_delta", pending_delta)
	}

	wait_info := vk.SemaphoreWaitInfo {
		sType          = .SEMAPHORE_WAIT_INFO,
		semaphoreCount = 1,
		pSemaphores    = &app.timelineSemaphore,
		pValues        = &wait_value,
	}
	vk_check(vk.WaitSemaphores(app.vkDevice, &wait_info, max(u64)))
	return signal_value
}

@(private)
init_glfw :: proc() {
	glfw.SetErrorCallback(proc "c" (error_code: i32, description: cstring) {
		context = app.runtimeContext
		log.errorf("GLFW Error {}: {}", error_code, description)
	})

	if !glfw.Init() do log.panic("Failed to initialize GLFW")
	glfw.WindowHint(glfw.CLIENT_API, glfw.NO_API)

	app.glfwWindow = glfw.CreateWindow(
		c.int(app.windowWidth),
		c.int(app.windowHeight),
		"Vox Engine",
		nil,
		nil,
	)

	if app.glfwWindow == nil {
		log.panic("Failed to create GLFW window")
	}

	glfw.SetFramebufferSizeCallback(
		app.glfwWindow,
		proc "c" (window: glfw.WindowHandle, new_width: i32, new_height: i32) {
			context = app.runtimeContext
			app.windowWidth = u32(new_width)
			app.windowHeight = u32(new_height)
			app.swapchainNeedsRecreate = true
		},
	)
	glfw.SetInputMode(app.glfwWindow, glfw.CURSOR, glfw.CURSOR_DISABLED)
	log.info("GLFW initialized created successfully")
}

@(private)
recreate_swapchain :: proc() -> bool {
	width, height := glfw.GetFramebufferSize(app.glfwWindow)
	if width == 0 || height == 0 {
		return false
	}
	app.swapchainNeedsRecreate = false
	gpu_device_wait_idle()
	render_graph_invalidate(vk.Extent2D{app.presentation.width, app.presentation.height})
	destroy_swap_chain()
	create_swap_chain()
	voxel_rt_resize()
	voxel_hiz_resize()
	voxel_entity_light_resize()
	return true
}

@(private)
vk_check :: proc(result: vk.Result, caller_expression := #caller_expression, caller_location := #caller_location) {
	if result != .SUCCESS {
		log.panicf("Vulkan failure: {} ({})", result, caller_expression, location = caller_location)
	}
}

@(private)
load_file :: proc(
	file_path: string,
	allocator: runtime.Allocator,
	caller_location := #caller_location,
) -> []byte {
	file_data, read_error := os.read_entire_file_from_path(file_path, allocator, caller_location)
	if read_error != nil do log.panicf("Failed to load file: {}", file_path, location = caller_location)
	return file_data
}
