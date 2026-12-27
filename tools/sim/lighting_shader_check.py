import argparse
import math
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

import slangpy as spy

ROOT = Path(__file__).resolve().parents[2]
SHADER_DIRECTORY = ROOT / "src" / "assets" / "shaders"

BRICKS = 1024
COARSE_BASE = 1024
OPAQUE_BASE = 2114
CANDIDATE_BASE = 3138
OCCUPANCY_WORDS = 3170
MATERIAL_WORDS = 8192
GRID_AXIS = 4
GRID_MINIMUM = (-2, -1, -2)
WIDTH, HEIGHT = 256, 144
FRAME_SLOT_WORDS = 16
ID_TABLE_CAPACITY = 65536
LIGHT_GRID_AXES = (64, 32, 64)
LIGHT_CELL = 8

BLOCK_STONE, BLOCK_GRASS, BLOCK_GLASS, BLOCK_LEAVES, BLOCK_WEDGE = 1, 2, 3, 4, 5
FLAG_TRANSPARENT, FLAG_NON_SOLID, FLAG_CAST_SHADOWS = 1, 2, 4
TEMPLATE_CUBE, TEMPLATE_CROSS, TEMPLATE_WEDGE = 0, 1, 2

TRACE_SOURCE = """
import rt;
import lib.ray_intersection;
StructuredBuffer<float4> ray_origins;
StructuredBuffer<float4> ray_directions;
RWStructuredBuffer<float4> ray_results;

[shader("compute")]
[numthreads(64, 1, 1)]
void check_rays(uint3 thread : SV_DispatchThreadID) {
    float4 origin = ray_origins[thread.x];
    float4 direction = ray_directions[thread.x];
    int3 ignored = int3(floor(origin.xyz));
    RayHit hit = trace_ray(origin.xyz, direction.xyz, direction.w, ignored);
    bool occluded = trace_occluded(origin.xyz, direction.xyz, direction.w, ignored);
    ray_results[thread.x * 2u] = float4(hit.hit ? hit.t : -1.0, float(hit.block_id), occluded ? 1.0 : 0.0, 0.0);
    ray_results[thread.x * 2u + 1u] = float4(hit.hit ? hit.face_normal : float3(0.0), 0.0);
}
"""


PROCEDURAL_ALBEDO = """
float4 procedural_albedo(float3 coordinate, float mip_level) {
    return float4(0.35 + 0.25 * sin(coordinate.x * 3.0), 0.5, 0.35 + 0.25 * cos(coordinate.y * 2.0), 1.0);
}
"""


def look_at(eye, target):
    forward = np.array(target, float) - np.array(eye, float)
    forward /= np.linalg.norm(forward)
    side = np.cross(forward, [0.0, 1.0, 0.0])
    side /= np.linalg.norm(side)
    up = np.cross(side, forward)
    view = np.eye(4)
    view[0, :3], view[1, :3], view[2, :3] = side, up, -forward
    view[:3, 3] = -view[:3, :3] @ np.array(eye, float)
    return view


def reverse_z_projection(field_of_view, aspect, near):
    focal = 1.0 / math.tan(math.radians(field_of_view) * 0.5)
    projection = np.zeros((4, 4))
    projection[0, 0], projection[1, 1] = focal / aspect, -focal
    projection[2, 3], projection[3, 2] = near, -1.0
    return projection


class World:
    def __init__(self, seed=11):
        generator = np.random.default_rng(seed)
        size = GRID_AXIS * 32
        self.blocks = np.zeros((size, size, size), np.uint32)
        height = 30 + (4 * np.sin(np.arange(size) / 9.0)[:, None] + 3 * np.cos(np.arange(size) / 7.0)[None, :])
        height = np.round(height).astype(int)
        for x in range(size):
            for z in range(size):
                self.blocks[x, : height[x, z], z] = BLOCK_STONE
        for block, count in ((BLOCK_GRASS, 2500), (BLOCK_WEDGE, 500), (BLOCK_GLASS, 300), (BLOCK_STONE, 500)):
            for x, z in generator.integers(0, size, (count, 2)):
                self.blocks[x, height[x, z], z] = block
        for x, z in generator.integers(4, size - 4, (30, 2)):
            top = height[x, z]
            self.blocks[x, top : top + 7, z] = BLOCK_STONE
            region = self.blocks[x - 2 : x + 3, top + 5 : top + 9, z - 2 : z + 3]
            region[region == 0] = BLOCK_LEAVES
        self.blocks[70:80, 26:36, 70:80] = 0
        self.blocks[70:80, 36, 70:80] = BLOCK_STONE
        self.blocks[70, 26:36, 70:80] = self.blocks[79, 26:36, 70:80] = BLOCK_STONE
        self.size = size
        self.height = height


def block_definitions(dtype):
    blocks = np.zeros(8, dtype)
    values = {
        BLOCK_STONE: (TEMPLATE_CUBE, 0),
        BLOCK_GRASS: (TEMPLATE_CROSS, FLAG_TRANSPARENT | FLAG_NON_SOLID),
        BLOCK_GLASS: (TEMPLATE_CUBE, FLAG_TRANSPARENT),
        BLOCK_LEAVES: (TEMPLATE_CUBE, FLAG_TRANSPARENT | FLAG_CAST_SHADOWS),
        BLOCK_WEDGE: (TEMPLATE_WEDGE, FLAG_TRANSPARENT | FLAG_CAST_SHADOWS),
    }
    for block, (template, flags) in values.items():
        blocks[block]["mesh_template_index"] = template
        blocks[block]["flags"] = flags
    return blocks


def pack_world(world):
    axis = GRID_AXIS
    slots = axis**3
    occupancy = np.zeros((slots, OCCUPANCY_WORDS), np.uint32)
    materials = np.zeros((slots, MATERIAL_WORDS), np.uint32)
    headers = np.zeros((slots, 4 + 512), np.uint32)
    opaque_blocks = np.isin(world.blocks, [BLOCK_STONE, BLOCK_LEAVES, BLOCK_WEDGE])
    opaque_blocks &= world.blocks != BLOCK_WEDGE
    for chunk_y in range(axis):
        for chunk_z in range(axis):
            for chunk_x in range(axis):
                slot = chunk_x + axis * (chunk_z + axis * chunk_y)
                window = np.s_[chunk_x * 32 : chunk_x * 32 + 32, chunk_y * 32 : chunk_y * 32 + 32, chunk_z * 32 : chunk_z * 32 + 32]
                chunk = world.blocks[window]
                headers[slot, 0], headers[slot, 1] = 8, 3
                headers[slot, 3] = 0 if chunk.any() else 1
                headers[slot, 4:12] = np.arange(8)
                bricks = chunk.reshape(8, 4, 16, 2, 8, 4).transpose(2, 4, 0, 3, 5, 1).reshape(BRICKS, 32)
                opaque = opaque_blocks[window].reshape(8, 4, 16, 2, 8, 4).transpose(2, 4, 0, 3, 5, 1).reshape(BRICKS, 32)
                bits = np.uint32(1) << np.arange(32, dtype=np.uint32)
                occupancy[slot, :BRICKS] = ((bricks != 0) * bits).sum(1)
                occupancy[slot, OPAQUE_BASE : OPAQUE_BASE + BRICKS] = (opaque * bits).sum(1)
                for index in np.nonzero((bricks == BLOCK_WEDGE).any(1))[0]:
                    occupancy[slot, CANDIDATE_BASE + (index >> 5)] |= np.uint32(1 << (index & 31))
                for plane in range(3):
                    materials[slot, plane * BRICKS : (plane + 1) * BRICKS] = (((bricks >> plane) & 1) * bits).sum(1)
                cells = chunk.reshape(4, 8, 4, 8, 4, 8).any(axis=(1, 3, 5)).transpose(1, 2, 0).reshape(64)
                for index in np.nonzero(cells)[0]:
                    occupancy[slot, COARSE_BASE + (index >> 5)] |= np.uint32(1 << (index & 31))
    return occupancy, materials, headers


class Harness:
    def __init__(self, shader_directory, world, packed, trace_source=TRACE_SOURCE):
        self.device = spy.create_device(
            type=spy.DeviceType.vulkan,
            include_paths=[str(shader_directory)],
            enable_debug_layers=False,
        )
        self.shader_directory = shader_directory
        self.trace_source = trace_source
        self.kernels = {}
        self.keep = []
        text = (shader_directory / "lib" / "gpu_types.slang").read_text(encoding="utf-8")
        self.has_spatial_queue = "gi_spatial_visibility" in (shader_directory / "wavefront_pt.slang").read_text(encoding="utf-8")
        self.fields = set(re.findall(r"\b\w+_address\b", text))
        occupancy, materials, headers = packed
        self.world = world
        self.buffers = {
            "occupancy_pool": self.buffer(occupancy, 4),
            "material_plane_pool": self.buffer(materials, 4),
            "chunk_headers": self.buffer(headers, (4 + 512) * 4),
            "chunk_grid": self.buffer(np.arange(GRID_AXIS**3, dtype=np.uint32) | 0xFFFF0000, 4),
        }
        block_type = np.dtype({
            "names": ["mesh_template_index", "flags"],
            "formats": [np.uint32, np.uint32],
            "offsets": [0, 8],
            "itemsize": 80,
        })
        self.buffers["global_block_registry"] = self.buffer(block_definitions(block_type), 80)
        templates = np.zeros((4, 8), np.uint32)
        templates[TEMPLATE_CUBE] = [0, 0, 0, 12, 12, 4, 0, 0]
        templates[TEMPLATE_CROSS] = [0, 0, 0, 4, 4, 0, 0, 0]
        templates[TEMPLATE_WEDGE] = [0, 4, 0, 2, 2, 8, 0, 0]
        self.buffers["mesh_templates"] = self.buffer(templates, 32)
        vertices = np.array([[0, 0, 0, 0], [1, 0, 0, 0], [1, 1, 1, 0], [0, 1, 1, 0]], np.float32)
        self.buffers["template_vertices"] = self.buffer(vertices, 16)
        triangles = np.array([0 | 1 << 8 | 2 << 16 | 7 << 24, 0 | 2 << 8 | 3 << 16 | 7 << 24], np.uint32)
        self.buffers["template_triangles"] = self.buffer(triangles, 4)

    def buffer(self, data, stride):
        created = self.device.create_buffer(
            size=max(data.nbytes, 64),
            struct_size=stride,
            usage=spy.BufferUsage.shader_resource | spy.BufferUsage.unordered_access | spy.BufferUsage.copy_source | spy.BufferUsage.copy_destination,
            data=np.ascontiguousarray(data).view(np.uint8).reshape(-1) if data.nbytes >= 64
            else np.concatenate([np.ascontiguousarray(data).view(np.uint8).reshape(-1), np.zeros(64 - data.nbytes, np.uint8)]),
        )
        self.keep.append(created)
        return created

    def clear(self, target):
        encoder = self.device.create_command_encoder()
        encoder.clear_buffer(target)
        self.device.submit_command_buffer(encoder.finish())

    def texture(self, data, image_format):
        channels = {spy.Format.r32_uint: 1, spy.Format.r32_float: 1}.get(image_format, 4)
        created = self.device.create_texture(
            type=spy.TextureType.texture_2d,
            format=image_format,
            width=data.shape[1],
            height=data.shape[0],
            usage=spy.TextureUsage.shader_resource | spy.TextureUsage.unordered_access | spy.TextureUsage.copy_source | spy.TextureUsage.copy_destination,
            data=np.ascontiguousarray(data.reshape(data.shape[0], data.shape[1], channels) if channels > 1 else data),
        )
        self.keep.append(created)
        return created

    def kernel(self, module, entry):
        key = (module, entry)
        if key not in self.kernels:
            if module == "check":
                loaded = self.device.load_module_from_source("lighting_shader_check", self.trace_source)
                program = self.device.link_program([loaded], [loaded.entry_point(entry)])
            else:
                program = self.device.load_program(str(self.shader_directory / f"{module}.slang"), [entry])
            self.kernels[key] = self.device.create_compute_kernel(program)
        return self.kernels[key]

    def global_fields(self):
        return self.fields

    def light_globals(self, frame_index, flags):
        return {
            "sun_direction": spy.float4(0.424, 0.848, 0.318, 1.0),
            "sun_color": spy.float4(3.0, 2.8, 2.5, 0.848),
            "sky_zenith": spy.float4(0.2, 0.4, 0.9, 0.0),
            "sky_horizon": spy.float4(0.6, 0.7, 0.8, 0.0),
            "grid_min_chunk": spy.int4(*GRID_MINIMUM, 0),
            "grid_dim_chunks": spy.int4(GRID_AXIS, GRID_AXIS, GRID_AXIS, 0),
            "params": spy.float4(96.0, 1.0, 1.0, 0.0),
            "counts": spy.uint4(0, 0, flags, 16384),
            "entity_grid_origin_cell": spy.int4(-32, -16, -32, LIGHT_CELL),
            "entity_grid_dims": spy.uint4(*LIGHT_GRID_AXES, 0),
            "viewport_and_frame": spy.uint4(WIDTH, HEIGHT, frame_index, 0),
            "distance_fog": spy.float4(457.6, 704.0, 0.0, 0.0),
            "celestial_sun_direction": spy.float4(0.424, 0.848, 0.318, 0.5),
            "celestial_moon_direction": spy.float4(-0.424, -0.848, -0.318, 1.0),
            "sky_glow_color": spy.float4(1.0, 0.46, 0.18, 0.0),
            "ambient_ground": spy.float4(0.18, 0.22, 0.24, 0.0),
        }

    def run(self, module, entry, threads, extra, frame_index=1, flags=0x1FFB, camera=(0.0, 0.0, 0.0), rt=None):
        kernel = self.kernel(module, entry)
        variables = dict(self.buffers)
        variables["push_constants"] = {"camera_position": spy.float3(*camera)}
        variables["light_globals"] = self.light_globals(frame_index, flags)
        if rt is not None:
            variables["rt_globals"] = rt
        variables.update(extra)
        encoder = self.device.create_command_encoder()
        names = {parameter.name for parameter in kernel.program.layout.parameters}
        kernel.dispatch(
            thread_count=list(threads),
            vars={name: value for name, value in variables.items() if name in names},
            command_encoder=encoder,
        )
        self.device.submit_command_buffer(encoder.finish())
        self.device.wait_for_idle()

    def trace(self, origins, directions, camera=(0.0, 0.0, 0.0)):
        results = self.buffer(np.zeros((len(origins) * 2, 4), np.float32), 16)
        self.run("check", "check_rays", (len(origins), 1, 1), {
            "ray_origins": self.buffer(origins, 16),
            "ray_directions": self.buffer(directions, 16),
            "ray_results": results,
        }, camera=camera)
        return results.to_numpy().view(np.float32).reshape(-1, 2, 4)


class Scene:
    def __init__(self, world, frame_count):
        self.world = world
        origin = np.array(GRID_MINIMUM) * 32
        self.origin = origin
        self.cameras = []
        for frame in range(frame_count):
            eye = np.array([44.3 + 0.07 * frame, 0.0, 58.7]) + np.array([origin[0], 0, origin[2]])
            column = world.height[int(eye[0] - origin[0]), int(eye[2] - origin[2])]
            eye[1] = column + origin[1] + 2.9
            target = eye + np.array([math.cos(0.4 + 0.004 * frame), -0.18, math.sin(0.4 + 0.004 * frame)])
            projection = reverse_z_projection(60.0, WIDTH / HEIGHT, 0.1) @ look_at(eye, target)
            self.cameras.append((eye, projection))
        self.placed_lights = []
        generator = np.random.default_rng(5)
        for index in range(12):
            x, z = generator.integers(40, 95, 2)
            position = np.array([x + 0.5, world.height[x, z] + 1.6, z + 0.5]) + origin
            aura = index % 4 == 3
            self.placed_lights.append({
                "position": position, "range": 6.0 + index % 3, "color": generator.uniform(1, 6, 3),
                "meta": (3 if aura else 0) | 16 | (2048 + index * 7) << 12,
                "vector": (1.0, 0.6, 1.0) if aura else (0.0, 1.0, 0.0), "scalar": 0.35,
                "voxel": np.floor(position).astype(int),
            })

    def lights(self, frame, torch, placed_count):
        lights = list(self.placed_lights[:placed_count])
        if torch:
            lights.insert(0, {
                "position": self.cameras[frame][0] - np.array([0, 0.25, 0]), "range": 14.0, "color": (4.5, 3.0, 1.5),
                "meta": 16 | 1 << 12, "vector": (0.0, 1.0, 0.0), "scalar": 0.35, "voxel": [-(2**31)] * 3,
            })
        return lights


def pcg_hash(value):
    state = (value * 747796405 + 2891336453) & 0xFFFFFFFF
    word = (((state >> ((state >> 28) + 4)) ^ state) * 277803737) & 0xFFFFFFFF
    return (word >> 22) ^ word


def light_buffers(lights):
    floats = np.zeros((max(len(lights), 1), 16), np.float32)
    integers = floats.view(np.uint32)
    table = np.zeros((ID_TABLE_CAPACITY, 2), np.uint32)
    cells = {}
    for index, light in enumerate(lights):
        floats[index, 0:3], floats[index, 3] = light["position"], light["range"]
        floats[index, 4:7], integers[index, 7] = light["color"], light["meta"]
        floats[index, 8:11], floats[index, 11] = light["vector"], light["scalar"]
        integers[index, 12:15] = np.array(light["voxel"], np.int64).astype(np.int32).view(np.uint32)
        stable_id = light["meta"] >> 12
        slot = pcg_hash(stable_id) & (ID_TABLE_CAPACITY - 1)
        while table[slot, 0]:
            slot = (slot + 1) & (ID_TABLE_CAPACITY - 1)
        table[slot] = stable_id, index + 1
        low = np.floor((np.array(light["position"]) - light["range"]) / LIGHT_CELL).astype(int) + (32, 16, 32)
        high = np.floor((np.array(light["position"]) + light["range"]) / LIGHT_CELL).astype(int) + (32, 16, 32)
        for x in range(low[0], high[0] + 1):
            for y in range(low[1], high[1] + 1):
                for z in range(low[2], high[2] + 1):
                    cells.setdefault(x + 64 * (z + 64 * y), []).append(index)
    headers = np.zeros((131072, 2), np.uint32)
    indices = []
    for cell, members in cells.items():
        headers[cell] = len(indices) | len(members) << 20, len(members)
        indices += members
    state = np.zeros(FRAME_SLOT_WORDS * 4, np.uint32)
    state[0] = len(lights)
    return floats, table, headers, np.array(indices + [0], np.uint32), state


def trace_guides(harness, scene, frame):
    eye, projection = scene.cameras[frame]
    inverse = np.linalg.inv(projection)
    x, y = np.meshgrid((np.arange(WIDTH) + 0.5) / WIDTH * 2 - 1, (np.arange(HEIGHT) + 0.5) / HEIGHT * 2 - 1)
    far = np.stack([x, y, np.full_like(x, 1e-4), np.ones_like(x)], -1).reshape(-1, 4) @ inverse.T
    directions = far[:, :3] / far[:, 3:] - eye
    directions /= np.linalg.norm(directions, axis=1, keepdims=True)
    origins = np.concatenate([np.repeat(eye[None], len(directions), 0), np.zeros((len(directions), 1))], 1)
    packed = np.concatenate([directions, np.full((len(directions), 1), 90.0)], 1)
    result = harness.trace(origins.astype(np.float32), packed.astype(np.float32), tuple(eye))
    distance, block, normal = result[:, 0, 0], result[:, 0, 1].astype(np.uint32), result[:, 1, :3]
    hit = distance >= 0
    position = eye + directions * np.where(hit, distance, 1.0)[:, None]
    clip = np.concatenate([position, np.ones((len(position), 1))], 1) @ projection.T
    depth = np.where(hit, clip[:, 2] / clip[:, 3], 0.0).astype(np.float32)
    length = np.maximum(np.abs(normal).sum(1, keepdims=True), 1e-6)
    octahedral = normal / length
    sign = np.where(octahedral[:, :2] >= 0, 1.0, -1.0)
    folded = (1 - np.abs(octahedral[:, 1::-1])) * sign
    planar = np.where(octahedral[:, 2:3] >= 0, octahedral[:, :2], folded)
    quantized = np.round(np.clip(planar * 0.5 + 0.5, 0, 1) * 1022).astype(np.uint32)
    guide = np.where(hit, quantized[:, 0] | quantized[:, 1] << 10 | block << 20, 0).astype(np.uint32)
    return depth.reshape(HEIGHT, WIDTH), guide.reshape(HEIGHT, WIDTH)


class Renderer:
    def __init__(self, harness, scene, guides, torch, reduced=False, placed_count=12):
        self.harness, self.scene, self.torch, self.reduced = harness, scene, torch, reduced
        self.placed_count = placed_count
        self.guides = [
            (harness.texture(depth, spy.Format.r32_float), harness.texture(guide, spy.Format.r32_uint))
            for depth, guide in guides
        ]
        pixels, half_pixels = WIDTH * HEIGHT, WIDTH // 2 * HEIGHT
        def empty(words):
            return harness.buffer(np.zeros(words, np.uint32), 4)
        self.reservoirs = [empty(pixels * 4), empty(pixels * 4)]
        self.gi_reservoirs = [empty(half_pixels * 6), empty(half_pixels * 6)]
        self.gi_temporary = empty(half_pixels * 6)
        self.ray_queue, self.hit_queue = empty(half_pixels * 8), empty(half_pixels * 16)
        self.shadow_queue, self.counters = empty(half_pixels * 7), empty(64)
        self.tile_activity = empty(pixels)
        noise = np.random.default_rng(1).uniform(0, 8, (HEIGHT, WIDTH, 4)).astype(np.float32)
        self.images = {
            name: harness.texture(noise, spy.Format.rgba32_float)
            for name in ("direct_radiance_image", "direct_filtered_image", "radiance_image", "history_a_image",
                         "filtered_output_image")
        }

    def frame(self, frame):
        previous = max(frame - 1, 0)
        eye, projection = self.scene.cameras[frame]
        previous_eye, previous_projection = self.scene.cameras[previous]
        instances, table, headers, indices, state = light_buffers(self.scene.lights(frame, self.torch(frame), self.placed_count))
        create = self.harness.buffer
        flags = 1 | (8 if frame else 0) | (16 if frame & 1 else 0) | (32 if self.reduced else 0)
        self.light_state = create(state, 4)
        rt = {
            "previous_view_projection_matrix": spy.float4x4(previous_projection.T.astype(np.float32)),
            "viewport_and_flags": spy.float4(WIDTH, HEIGHT, frame, flags),
            "gi_parameters": spy.float4(0.05, 64.0, 0.0, 60.0),
            "previous_camera_position": spy.float4(*previous_eye, 0.0),
            "inv_view_projection_matrix": spy.float4x4(np.linalg.inv(projection).T.astype(np.float32)),
            "prev_inv_view_projection_matrix": spy.float4x4(np.linalg.inv(previous_projection).T.astype(np.float32)),
            "light_state_address": self.light_state.device_address,
            "light_instances_address": create(instances, 64).device_address,
            "light_id_table_address": create(table, 8).device_address,
            "light_grid_headers_address": create(headers, 8).device_address,
            "light_grid_indices_address": create(indices, 4).device_address,
            "di_reservoirs_a_address": self.reservoirs[0].device_address,
            "di_reservoirs_b_address": self.reservoirs[1].device_address,
            "gi_reservoirs_a_address": self.gi_reservoirs[0].device_address,
            "gi_reservoirs_b_address": self.gi_reservoirs[1].device_address,
            "gi_reservoirs_temp_address": self.gi_temporary.device_address,
            "wf_ray_queue_address": self.ray_queue.device_address,
            "wf_hit_queue_address": self.hit_queue.device_address,
            "wf_shadow_queue_address": self.shadow_queue.device_address,
            "wf_counters_address": self.counters.device_address,
        }
        if "di_tile_activity_address" in self.harness.global_fields():
            rt["di_tile_activity_address"] = self.tile_activity.device_address
        self.inputs = dict(self.images)
        self.inputs["depth_image"], self.inputs["guide_normal_block_image"] = self.guides[frame]
        self.inputs["prev_depth_image"], self.inputs["prev_guide_normal_block_image"] = self.guides[previous]
        self.arguments = {
            "frame_index": frame, "camera": tuple(eye), "rt": rt,
            "flags": 1 | 2 | (8 if frame else 0) | (16 if frame & 1 else 0) | 32 | 64 | 128 | 1024,
        }

    def screen(self, module, entry, half=False):
        self.harness.run(module, entry, (WIDTH // 2 if half else WIDTH, HEIGHT, 1), self.inputs, **self.arguments)

    def queue(self, module, entry, item_count):
        self.harness.run(module, entry, (item_count, 1, 1), self.inputs, **self.arguments)

    def direct(self):
        for entry in ("light_direct_initial_temporal", "light_direct_spatial", "light_direct_atrous_1",
                      "light_direct_atrous_2", "light_direct_atrous_3"):
            self.screen("entity_light", entry)
        return self.images["direct_filtered_image"].to_numpy()[..., :3]


    def direct_savings(self, frame):
        if "di_tile_activity_address" not in self.harness.global_fields():
            return ""
        tiles = self.tile_activity.to_numpy().view(np.uint32)[: WIDTH // 8 * (HEIGHT // 8)]
        current = self.reservoirs[0 if frame & 1 else 1].to_numpy().view(np.uint32).reshape(-1, 4)
        known = (current[:, 0] != 0) & (current[:, 3] >> 30 != 0)
        return (f", blocos com reservatorio {float((tiles & 1).mean()):.1%}, com luz {float((tiles >> 1 & 1).mean()):.1%}, "
                f"raio ja testado em {known.sum() / max((current[:, 0] != 0).sum(), 1):.1%} das amostras")

    def indirect(self, spatial_queue):
        half_pixels = WIDTH // 2 * HEIGHT
        self.harness.clear(self.counters)
        self.screen("wavefront_pt", "wf_raygen", half=True)
        self.queue("wavefront_pt", "wf_finalize_ray_queue", 1)
        self.queue("wavefront_pt", "wf_intersect", half_pixels)
        self.queue("wavefront_pt", "wf_finalize_hit_queue", 1)
        self.queue("wavefront_pt", "wf_hit_shade", half_pixels)
        self.queue("wavefront_pt", "wf_finalize_shadow_queue", 1)
        self.queue("wavefront_pt", "wf_shadow_traverse", half_pixels)
        self.screen("wavefront_pt", "gi_restir_temporal", half=True)
        self.screen("wavefront_pt", "gi_restir_spatial", half=True)
        if spatial_queue:
            self.queue("wavefront_pt", "wf_finalize_spatial_queue", 1)
            self.queue("wavefront_pt", "gi_spatial_visibility", half_pixels)
        self.neighbor_rays = int(self.counters.to_numpy().view(np.uint32)[3])
        for entry in ("rt_denoise_0", "rt_denoise_1", "rt_denoise_2"):
            self.screen("rt", entry)
        return self.images["filtered_output_image"].to_numpy()[..., :3]


def check_indirect(baseline, candidate, scene, guides, reduced, tolerance):
    renderers = [Renderer(harness, scene, guides, lambda frame: True, reduced) for harness in (baseline, candidate)]
    worst = 0.0
    for frame in range(len(guides)):
        images = []
        for renderer in renderers:
            renderer.frame(frame)
            images.append(renderer.indirect(renderer.harness.has_spatial_queue))
        difference = np.abs(images[0] - images[1])
        worst = max(worst, float(difference.mean() / max(images[0].mean(), 1e-6)))
        print(f"luz global {'reduzida' if reduced else 'completa'} quadro {frame}: media {images[0].mean():.4f}, "
              f"diferenca maxima {difference.max():.2e}, relativa {difference.mean() / images[0].mean():.2e}, "
              f"raios de vizinhos {renderers[1].neighbor_rays}")
    assert worst <= tolerance, worst


def check_direct(baseline, candidate, scene, guides, torch, placed_count, tolerance):
    renderers = [Renderer(harness, scene, guides, torch, placed_count=placed_count) for harness in (baseline, candidate)]
    worst = 0.0
    for frame in range(len(guides)):
        images = []
        for renderer in renderers:
            renderer.frame(frame)
            images.append(renderer.direct())
        difference = np.abs(images[0] - images[1])
        worst = max(worst, float(difference.max()))
        print(f"luz direta quadro {frame}: iluminados {float((images[0].sum(-1) > 0).mean()):.1%}, "
              f"media {images[0].mean():.4f}, diferenca maxima {difference.max():.2e}, media {difference.mean():.2e}"
              f"{renderers[1].direct_savings(frame)}")
    assert worst <= tolerance, worst


def make_rays(world, count, seed=3):
    generator = np.random.default_rng(seed)
    origin_offset = np.array(GRID_MINIMUM) * 32
    origins = np.zeros((count, 4), np.float32)
    origins[:, 0] = generator.uniform(2, world.size - 2, count)
    origins[:, 2] = generator.uniform(2, world.size - 2, count)
    ground = world.height[origins[:, 0].astype(int), origins[:, 2].astype(int)]
    origins[:, 1] = ground + generator.uniform(0.01, 12, count)
    origins[:, :3] += origin_offset
    directions = generator.normal(size=(count, 4)).astype(np.float32)
    directions[:, :3] /= np.linalg.norm(directions[:, :3], axis=1, keepdims=True)
    directions[:, 3] = generator.choice([8.0, 32.0, 64.0], count)
    return origins, directions


def check_rays(baseline, candidate, world, count):
    origins, directions = make_rays(world, count)
    before = baseline.trace(origins, directions)
    after = candidate.trace(origins, directions)
    hits = before[:, 0, 0] >= 0
    wedges = int((before[:, 0, 1] == BLOCK_WEDGE).sum())
    assert hits.sum() > count // 10 and wedges > 20, (hits.sum(), wedges)
    differing = int((before != after).any(axis=(1, 2)).sum())
    print(f"raios: {count}, acertos {int(hits.sum())}, em malha {wedges}, "
          f"ocluidos {int(before[:, 0, 2].sum())}, diferentes {differing}")
    assert differing == 0


def without_explicit_bindings(source, destination):
    shutil.copytree(source, destination)
    bindings = destination / "lib" / "bindings.slang"
    text = re.sub(r"\[\[vk::(binding\(\d+, \d+\)|push_constant)\]\]", "", bindings.read_text(encoding="utf-8"))
    bindings.write_text(text + PROCEDURAL_ALBEDO, encoding="utf-8")
    tracing = destination / "rt.slang"
    text = tracing.read_text(encoding="utf-8").replace("block_albedo_textures.SampleLevel(", "procedural_albedo(")
    tracing.write_text(text, encoding="utf-8")
    return destination


def export_baseline(revision, destination):
    archive = subprocess.run(
        ["git", "archive", revision, "src/assets/shaders"], cwd=ROOT, check=True, capture_output=True
    ).stdout
    subprocess.run(["tar", "-x", "-C", str(destination)], input=archive, check=True)
    return Path(destination) / "src" / "assets" / "shaders"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", default="origin/main")
    parser.add_argument("--rays", type=int, default=200000)
    parser.add_argument("--frames", type=int, default=6)
    parser.add_argument("--tolerance", type=float, default=1e-4)
    arguments = parser.parse_args()
    world = World()
    packed = pack_world(world)
    with tempfile.TemporaryDirectory() as directory:
        directory = Path(directory)
        baseline_source = export_baseline(arguments.baseline, directory)
        baseline = Harness(without_explicit_bindings(baseline_source, directory / "baseline"), world, packed)
        candidate = Harness(without_explicit_bindings(SHADER_DIRECTORY, directory / "candidate"), world, packed)
        check_rays(baseline, candidate, world, arguments.rays)
        scene = Scene(world, arguments.frames)
        guides = [trace_guides(baseline, scene, frame) for frame in range(arguments.frames)]
        half = arguments.frames // 2
        for torch, placed_count in ((lambda frame: True, 12), (lambda frame: True, 0), (lambda frame: False, 2),
                                    (lambda frame: frame < half, 1)):
            check_direct(baseline, candidate, scene, guides, torch, placed_count, arguments.tolerance)
        for reduced in (False, True):
            check_indirect(baseline, candidate, scene, guides, reduced, arguments.tolerance)
    print("OK")


if __name__ == "__main__":
    sys.exit(main())
