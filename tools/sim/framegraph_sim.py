#!/usr/bin/env python3
"""RG-03 / VS-32 — Simulacao executavel do Frame Graph (Render Graph) da Vox Engine.

Valida antes da implementacao em Odin:
  - versionamento de recursos Read-Modify-Write (mesmo physical_id, version + 1);
  - ordenacao topologica por DFS pos-ordem reverso + Pass Culling + has_side_effects;
  - deteccao deterministica de ciclos no DAG;
  - inferencia Synchronization2 (RAW/WAR/WAW, transicoes de layout e elisao de RAR);
  - inferencia automatica LOAD vs CLEAR no ui_overlay (add_graphics_pass);
  - pool unico compartilhado entre frames (Frostbite/Granite) com Memory Aliasing VMA;
  - troca de dono em bloco aliased forcando old_layout = UNDEFINED;
  - particionamento multi-fila (.Graphics vs .Async_Compute) + wait inter-frame N-1 + fallback.
"""

from dataclasses import dataclass, field
from enum import Enum, auto
import sys


class ResourceKind(Enum):
    BUFFER = auto()
    IMAGE = auto()


class QueueType(Enum):
    GRAPHICS = auto()
    ASYNC_COMPUTE = auto()


class LoadOp(Enum):
    LOAD = auto()
    CLEAR = auto()
    DONT_CARE = auto()


class StoreOp(Enum):
    STORE = auto()
    DONT_CARE = auto()


class ResourceUsage(Enum):
    COMPUTE_READ = auto()
    COMPUTE_WRITE = auto()
    COMPUTE_READ_WRITE = auto()
    INDIRECT_READ = auto()
    MESH_SHADER_READ = auto()
    FRAGMENT_READ = auto()
    SAMPLED_READ = auto()
    DEPTH_SAMPLED_READ = auto()
    COLOR_ATTACHMENT_WRITE = auto()
    COLOR_ATTACHMENT_READ_WRITE = auto()
    DEPTH_ATTACHMENT_WRITE = auto()
    DEPTH_ATTACHMENT_READ_ONLY = auto()
    TRANSFER_SRC = auto()
    TRANSFER_DST = auto()
    PRESENT = auto()


class ImageLayout(Enum):
    UNDEFINED = "UNDEFINED"
    GENERAL = "GENERAL"
    COLOR_ATTACHMENT_OPTIMAL = "COLOR_ATTACHMENT_OPTIMAL"
    DEPTH_ATTACHMENT_OPTIMAL = "DEPTH_ATTACHMENT_OPTIMAL"
    DEPTH_READ_ONLY_OPTIMAL = "DEPTH_READ_ONLY_OPTIMAL"
    SHADER_READ_ONLY_OPTIMAL = "SHADER_READ_ONLY_OPTIMAL"
    TRANSFER_SRC_OPTIMAL = "TRANSFER_SRC_OPTIMAL"
    TRANSFER_DST_OPTIMAL = "TRANSFER_DST_OPTIMAL"
    PRESENT_SRC_KHR = "PRESENT_SRC_KHR"


class CycleError(Exception):
    pass


WRITE_USAGES = {
    ResourceUsage.COMPUTE_WRITE,
    ResourceUsage.COMPUTE_READ_WRITE,
    ResourceUsage.COLOR_ATTACHMENT_WRITE,
    ResourceUsage.COLOR_ATTACHMENT_READ_WRITE,
    ResourceUsage.DEPTH_ATTACHMENT_WRITE,
    ResourceUsage.TRANSFER_DST,
}


@dataclass(frozen=True)
class SyncState:
    stages: frozenset
    access: frozenset
    layout: ImageLayout
    is_write: bool


def usage_to_sync_state(usage: ResourceUsage) -> SyncState:
    mapping = {
        ResourceUsage.COMPUTE_READ: SyncState(frozenset({"COMPUTE_SHADER"}), frozenset({"SHADER_STORAGE_READ"}), ImageLayout.GENERAL, False),
        ResourceUsage.COMPUTE_WRITE: SyncState(frozenset({"COMPUTE_SHADER"}), frozenset({"SHADER_STORAGE_WRITE"}), ImageLayout.GENERAL, True),
        ResourceUsage.COMPUTE_READ_WRITE: SyncState(frozenset({"COMPUTE_SHADER"}), frozenset({"SHADER_STORAGE_READ", "SHADER_STORAGE_WRITE"}), ImageLayout.GENERAL, True),
        ResourceUsage.INDIRECT_READ: SyncState(frozenset({"DRAW_INDIRECT"}), frozenset({"INDIRECT_COMMAND_READ"}), ImageLayout.UNDEFINED, False),
        ResourceUsage.MESH_SHADER_READ: SyncState(frozenset({"TASK_SHADER_EXT", "MESH_SHADER_EXT"}), frozenset({"SHADER_STORAGE_READ"}), ImageLayout.UNDEFINED, False),
        ResourceUsage.FRAGMENT_READ: SyncState(frozenset({"FRAGMENT_SHADER"}), frozenset({"SHADER_STORAGE_READ"}), ImageLayout.UNDEFINED, False),
        ResourceUsage.SAMPLED_READ: SyncState(frozenset({"FRAGMENT_SHADER", "COMPUTE_SHADER"}), frozenset({"SHADER_SAMPLED_READ"}), ImageLayout.SHADER_READ_ONLY_OPTIMAL, False),
        ResourceUsage.DEPTH_SAMPLED_READ: SyncState(frozenset({"FRAGMENT_SHADER", "COMPUTE_SHADER"}), frozenset({"SHADER_SAMPLED_READ"}), ImageLayout.SHADER_READ_ONLY_OPTIMAL, False),
        ResourceUsage.COLOR_ATTACHMENT_WRITE: SyncState(frozenset({"COLOR_ATTACHMENT_OUTPUT"}), frozenset({"COLOR_ATTACHMENT_WRITE"}), ImageLayout.COLOR_ATTACHMENT_OPTIMAL, True),
        ResourceUsage.COLOR_ATTACHMENT_READ_WRITE: SyncState(frozenset({"COLOR_ATTACHMENT_OUTPUT"}), frozenset({"COLOR_ATTACHMENT_READ", "COLOR_ATTACHMENT_WRITE"}), ImageLayout.COLOR_ATTACHMENT_OPTIMAL, True),
        ResourceUsage.DEPTH_ATTACHMENT_WRITE: SyncState(frozenset({"EARLY_FRAGMENT_TESTS", "LATE_FRAGMENT_TESTS"}), frozenset({"DEPTH_STENCIL_ATTACHMENT_WRITE"}), ImageLayout.DEPTH_ATTACHMENT_OPTIMAL, True),
        ResourceUsage.DEPTH_ATTACHMENT_READ_ONLY: SyncState(frozenset({"EARLY_FRAGMENT_TESTS", "LATE_FRAGMENT_TESTS"}), frozenset({"DEPTH_STENCIL_ATTACHMENT_READ"}), ImageLayout.DEPTH_READ_ONLY_OPTIMAL, False),
        ResourceUsage.TRANSFER_SRC: SyncState(frozenset({"TRANSFER"}), frozenset({"TRANSFER_READ"}), ImageLayout.TRANSFER_SRC_OPTIMAL, False),
        ResourceUsage.TRANSFER_DST: SyncState(frozenset({"TRANSFER"}), frozenset({"TRANSFER_WRITE"}), ImageLayout.TRANSFER_DST_OPTIMAL, True),
        ResourceUsage.PRESENT: SyncState(frozenset({"BOTTOM_OF_PIPE"}), frozenset(), ImageLayout.PRESENT_SRC_KHR, False),
    }
    return mapping[usage]


@dataclass
class PhysicalResource:
    physical_id: int
    name: str
    kind: ResourceKind
    is_external: bool
    size_bytes: int
    memory_type_bits: int
    initial_layout: ImageLayout = ImageLayout.UNDEFINED
    first_pass: int = 10**9
    last_pass: int = -1
    backing_block_id: int = -1


@dataclass
class VirtualResource:
    handle: int
    name: str
    kind: ResourceKind
    physical_id: int
    version: int
    is_external: bool
    producer: int
    ref_count: int = 0


@dataclass
class ResourceAccess:
    handle: int
    usage: ResourceUsage


@dataclass
class BarrierEvent:
    pass_name: str
    physical_id: int
    resource_name: str
    kind: ResourceKind
    src_stages: frozenset
    src_access: frozenset
    dst_stages: frozenset
    dst_access: frozenset
    old_layout: ImageLayout
    new_layout: ImageLayout
    reason: str


@dataclass
class CrossQueueSync:
    src_queue: QueueType
    dst_queue: QueueType
    src_pass: str
    dst_pass: str
    wait_previous_frame_timeline: bool = False


@dataclass
class AliasedMemoryBlock:
    block_id: int
    size_bytes: int
    memory_type_bits: int
    occupied_ranges: list = field(default_factory=list)
    last_owner_physical_id: int = -1
    last_owner_sync: SyncState = None


@dataclass
class RenderPassNode:
    pass_id: int
    name: str
    queue: QueueType
    is_graphics: bool = False
    has_side_effects: bool = False
    reads: list = field(default_factory=list)
    writes: list = field(default_factory=list)
    color_targets: list = field(default_factory=list)
    depth_target: int = -1
    infer_ui_load_op: bool = False
    resolved_ui_load_op: LoadOp = LoadOp.CLEAR
    culled: bool = True
    barriers: list = field(default_factory=list)


class FrameGraph:
    def __init__(self, has_async_compute: bool = True):
        self.has_async_compute = has_async_compute
        self.physical_resources: list[PhysicalResource] = []
        self.virtual_resources: list[VirtualResource] = []
        self.passes: list[RenderPassNode] = []
        self.execution_order: list[int] = []
        self.backbuffer_target: int = -1
        self.memory_blocks: list[AliasedMemoryBlock] = []
        self.cross_queue_syncs: list[CrossQueueSync] = []
        self.inter_frame_async_wait_required: bool = False

    def import_resource(self, name: str, kind: ResourceKind, size_bytes: int = 0, memory_type_bits: int = 1, initial_layout: ImageLayout = ImageLayout.UNDEFINED) -> int:
        phys_id = len(self.physical_resources)
        self.physical_resources.append(PhysicalResource(phys_id, name, kind, True, size_bytes, memory_type_bits, initial_layout))
        v_id = len(self.virtual_resources)
        self.virtual_resources.append(VirtualResource(v_id, name, kind, phys_id, 0, True, -1))
        return v_id

    def create_resource(self, name: str, kind: ResourceKind, size_bytes: int, memory_type_bits: int = 1) -> int:
        phys_id = len(self.physical_resources)
        self.physical_resources.append(PhysicalResource(phys_id, name, kind, False, size_bytes, memory_type_bits, ImageLayout.UNDEFINED))
        v_id = len(self.virtual_resources)
        self.virtual_resources.append(VirtualResource(v_id, name, kind, phys_id, 0, False, -1))
        return v_id

    def add_pass(self, name: str, queue: QueueType = QueueType.GRAPHICS, is_graphics: bool = False, has_side_effects: bool = False, infer_ui_load_op: bool = False) -> int:
        pass_id = len(self.passes)
        self.passes.append(RenderPassNode(pass_id, name, queue, is_graphics=is_graphics, has_side_effects=has_side_effects, infer_ui_load_op=infer_ui_load_op))
        return pass_id

    def read(self, pass_id: int, res_handle: int, usage: ResourceUsage) -> int:
        self.passes[pass_id].reads.append(ResourceAccess(res_handle, usage))
        return res_handle

    def write(self, pass_id: int, res_handle: int, usage: ResourceUsage) -> int:
        old_v = self.virtual_resources[res_handle]
        new_handle = len(self.virtual_resources)
        self.virtual_resources.append(
            VirtualResource(new_handle, old_v.name, old_v.kind, old_v.physical_id, old_v.version + 1, old_v.is_external, pass_id)
        )
        self.passes[pass_id].writes.append(ResourceAccess(new_handle, usage))
        return new_handle

    def read_write(self, pass_id: int, res_handle: int, usage: ResourceUsage) -> int:
        self.passes[pass_id].reads.append(ResourceAccess(res_handle, usage))
        return self.write(pass_id, res_handle, usage)

    def set_backbuffer_target(self, res_handle: int):
        self.backbuffer_target = res_handle

    def _visit_dfs(self, pass_id: int, states: list[int]):
        if states[pass_id] == 2:
            return
        if states[pass_id] == 1:
            raise CycleError(f"Ciclo detectado no passe '{self.passes[pass_id].name}'")
        states[pass_id] = 1
        p = self.passes[pass_id]
        for access in p.reads:
            v_res = self.virtual_resources[access.handle]
            v_res.ref_count += 1
            if v_res.producer != -1:
                self._visit_dfs(v_res.producer, states)
        states[pass_id] = 2
        p.culled = False
        self.execution_order.append(pass_id)

    def compile(self):
        states = [0] * len(self.passes)
        self.execution_order.clear()
        for p in self.passes:
            p.culled = True
            p.barriers.clear()

        for idx, p in enumerate(self.passes):
            if p.has_side_effects and states[idx] == 0:
                self._visit_dfs(idx, states)

        if self.backbuffer_target != -1:
            sink_prod = self.virtual_resources[self.backbuffer_target].producer
            if sink_prod != -1:
                self._visit_dfs(sink_prod, states)

        for order_idx, pass_id in enumerate(self.execution_order):
            p = self.passes[pass_id]
            for access in p.reads + p.writes:
                phys_id = self.virtual_resources[access.handle].physical_id
                phys = self.physical_resources[phys_id]
                phys.first_pass = min(phys.first_pass, order_idx)
                phys.last_pass = max(phys.last_pass, order_idx)

        self._allocate_aliased_pool()
        self._infer_barriers_and_sync()

    def _allocate_aliased_pool(self):
        self.memory_blocks.clear()
        transients = [p for p in self.physical_resources if not p.is_external and p.last_pass >= p.first_pass]
        transients.sort(key=lambda p: p.size_bytes, reverse=True)

        for phys in transients:
            life = (phys.first_pass, phys.last_pass)
            chosen_block = None
            for block in self.memory_blocks:
                if (block.memory_type_bits & phys.memory_type_bits) == 0:
                    continue
                if block.size_bytes < phys.size_bytes:
                    continue
                conflict = any(not (used[1] < life[0] or life[1] < used[0]) for used in block.occupied_ranges)
                if not conflict:
                    chosen_block = block
                    break
            if chosen_block is None:
                chosen_block = AliasedMemoryBlock(len(self.memory_blocks), phys.size_bytes, phys.memory_type_bits)
                self.memory_blocks.append(chosen_block)
            chosen_block.occupied_ranges.append(life)
            phys.backing_block_id = chosen_block.block_id

    def _infer_barriers_and_sync(self):
        self.cross_queue_syncs.clear()
        self.inter_frame_async_wait_required = False

        last_sync: dict[int, SyncState] = {}
        last_queue: dict[int, QueueType] = {}
        last_pass_name: dict[int, str] = {}
        block_last_owner: dict[int, int] = {}
        block_last_sync: dict[int, SyncState] = {}
        block_last_queue: dict[int, QueueType] = {}

        for phys in self.physical_resources:
            last_sync[phys.physical_id] = SyncState(frozenset({"TOP_OF_PIPE"}), frozenset(), phys.initial_layout, False)

        swapchain_written_this_frame = False

        for pass_id in self.execution_order:
            p = self.passes[pass_id]
            effective_queue = p.queue if self.has_async_compute else QueueType.GRAPHICS

            if p.infer_ui_load_op:
                p.resolved_ui_load_op = LoadOp.LOAD if swapchain_written_this_frame else LoadOp.CLEAR

            merged_accesses: dict[int, ResourceUsage] = {}
            for access in p.reads:
                phys_id = self.virtual_resources[access.handle].physical_id
                merged_accesses[phys_id] = access.usage
            for access in p.writes:
                phys_id = self.virtual_resources[access.handle].physical_id
                if phys_id in merged_accesses and not usage_to_sync_state(merged_accesses[phys_id]).is_write:
                    if access.usage == ResourceUsage.COMPUTE_WRITE:
                        merged_accesses[phys_id] = ResourceUsage.COMPUTE_READ_WRITE
                    elif access.usage == ResourceUsage.COLOR_ATTACHMENT_WRITE:
                        merged_accesses[phys_id] = ResourceUsage.COLOR_ATTACHMENT_READ_WRITE
                    else:
                        merged_accesses[phys_id] = access.usage
                else:
                    merged_accesses[phys_id] = access.usage

            for phys_id, usage in merged_accesses.items():
                phys = self.physical_resources[phys_id]
                dst_sync = usage_to_sync_state(usage)
                prev_sync = last_sync[phys_id]

                if self.has_async_compute and phys_id in last_queue and last_queue[phys_id] != effective_queue:
                    self.cross_queue_syncs.append(CrossQueueSync(last_queue[phys_id], effective_queue, last_pass_name[phys_id], p.name))

                aliased_owner_changed = False
                if phys.backing_block_id != -1:
                    bid = phys.backing_block_id
                    if bid in block_last_owner and block_last_owner[bid] != phys_id:
                        aliased_owner_changed = True
                        prev_sync = block_last_sync[bid]
                        if self.has_async_compute and block_last_queue[bid] == QueueType.GRAPHICS and effective_queue == QueueType.ASYNC_COMPUTE:
                            self.inter_frame_async_wait_required = True
                    elif bid not in block_last_owner and effective_queue == QueueType.ASYNC_COMPUTE:
                        self.inter_frame_async_wait_required = True

                old_layout = ImageLayout.UNDEFINED if aliased_owner_changed else prev_sync.layout
                layout_changed = phys.kind == ResourceKind.IMAGE and old_layout != dst_sync.layout
                hazard = prev_sync.is_write or dst_sync.is_write

                if aliased_owner_changed or layout_changed or hazard:
                    reason = "ALIAS_OWNER_CHANGE" if aliased_owner_changed else ("LAYOUT_TRANSITION" if layout_changed else ("RAW" if prev_sync.is_write and not dst_sync.is_write else ("WAW" if prev_sync.is_write and dst_sync.is_write else "WAR")))
                    p.barriers.append(
                        BarrierEvent(
                            pass_name=p.name,
                            physical_id=phys_id,
                            resource_name=phys.name,
                            kind=phys.kind,
                            src_stages=prev_sync.stages,
                            src_access=prev_sync.access,
                            dst_stages=dst_sync.stages,
                            dst_access=dst_sync.access,
                            old_layout=old_layout if phys.kind == ResourceKind.IMAGE else ImageLayout.UNDEFINED,
                            new_layout=dst_sync.layout if phys.kind == ResourceKind.IMAGE else ImageLayout.UNDEFINED,
                            reason=reason,
                        )
                    )

                last_sync[phys_id] = dst_sync
                last_queue[phys_id] = effective_queue
                last_pass_name[phys_id] = p.name
                if phys.backing_block_id != -1:
                    block_last_owner[phys.backing_block_id] = phys_id
                    block_last_sync[phys.backing_block_id] = dst_sync
                    block_last_queue[phys.backing_block_id] = effective_queue
                if phys.name == "swapchain" and dst_sync.is_write:
                    swapchain_written_this_frame = True


def build_vox_engine_dag(
    gi_enabled: bool = True,
    hiz_active: bool = True,
    direct_restir: bool = True,
    visible_count: int = 100,
    coarse_visible_count: int = 50,
    edit_job_count: int = 2,
    legacy_block_light: bool = False,
    has_async_compute: bool = True,
) -> FrameGraph:
    fg = FrameGraph(has_async_compute=has_async_compute)

    chunk_pool = fg.import_resource("chunk_pool", ResourceKind.BUFFER)
    work_queue = fg.import_resource("work_queue", ResourceKind.BUFFER)
    coarse_work_queue = fg.import_resource("coarse_work_queue", ResourceKind.BUFFER)
    heavy_queue_state = fg.import_resource("heavy_queue_state", ResourceKind.BUFFER)
    heavy_queue_items = fg.import_resource("heavy_queue_items", ResourceKind.BUFFER)
    heavy_readback = fg.import_resource("heavy_queue_readback", ResourceKind.BUFFER)
    entity_light_readback = fg.import_resource("entity_light_state_readback", ResourceKind.BUFFER)
    hiz_pyramid = fg.import_resource("hiz_pyramid", ResourceKind.IMAGE, initial_layout=ImageLayout.SHADER_READ_ONLY_OPTIMAL)
    history_a = fg.import_resource("rt_history_a", ResourceKind.IMAGE, initial_layout=ImageLayout.GENERAL)
    history_b = fg.import_resource("rt_history_b", ResourceKind.IMAGE, initial_layout=ImageLayout.GENERAL)
    di_reservoirs = fg.import_resource("di_reservoirs", ResourceKind.BUFFER)
    swapchain = fg.import_resource("swapchain", ResourceKind.IMAGE, initial_layout=ImageLayout.UNDEFINED)

    depth_buffer = fg.create_resource("depth_buffer", ResourceKind.IMAGE, 1920 * 1080 * 4, memory_type_bits=2)
    gbuffer0 = fg.create_resource("gbuffer0", ResourceKind.IMAGE, 1920 * 1080 * 16, memory_type_bits=2)
    gbuffer1 = fg.create_resource("gbuffer1", ResourceKind.IMAGE, 1920 * 1080 * 8, memory_type_bits=2)
    gbuffer2 = fg.create_resource("gbuffer2", ResourceKind.IMAGE, 1920 * 1080 * 4, memory_type_bits=2)
    radiance = fg.create_resource("rt_radiance", ResourceKind.IMAGE, 1920 * 1080 * 8, memory_type_bits=2)
    filtered_output = fg.create_resource("rt_filtered_output", ResourceKind.IMAGE, 1920 * 1080 * 8, memory_type_bits=2)
    direct_radiance = fg.create_resource("direct_radiance", ResourceKind.IMAGE, 1920 * 1080 * 8, memory_type_bits=2)
    direct_filtered = fg.create_resource("direct_filtered", ResourceKind.IMAGE, 1920 * 1080 * 8, memory_type_bits=2)

    rejected_buf = fg.create_resource("hiz_rejected_buffers", ResourceKind.BUFFER, 8 * 1024 * 1024, memory_type_bits=1)
    light_instances = fg.create_resource("light_instances", ResourceKind.BUFFER, 1 * 1024 * 1024, memory_type_bits=1)
    light_grid_headers = fg.create_resource("light_grid_headers", ResourceKind.BUFFER, 1 * 1024 * 1024, memory_type_bits=1)
    light_grid_indices = fg.create_resource("light_grid_indices", ResourceKind.BUFFER, 6 * 1024 * 1024, memory_type_bits=1)

    has_world = visible_count > 0 or coarse_visible_count > 0

    if has_world:
        if edit_job_count > 0:
            p_edits = fg.add_pass("apply_voxel_edits", has_side_effects=True)
            chunk_pool = fg.read_write(p_edits, chunk_pool, ResourceUsage.COMPUTE_READ_WRITE)

        if legacy_block_light:
            p_relight = fg.add_pass("legacy_light_relight", has_side_effects=True)
            fg.read(p_relight, chunk_pool, ResourceUsage.COMPUTE_READ)

        p_clr = fg.add_pass("clear_rejected_buffers")
        rejected_buf = fg.write(p_clr, rejected_buf, ResourceUsage.TRANSFER_DST)

        if coarse_visible_count > 0:
            p_cb = fg.add_pass("build_coarse_queue")
            fg.read(p_cb, chunk_pool, ResourceUsage.COMPUTE_READ)
            fg.read(p_cb, hiz_pyramid, ResourceUsage.SAMPLED_READ)
            coarse_work_queue = fg.write(p_cb, coarse_work_queue, ResourceUsage.COMPUTE_WRITE)
            rejected_buf = fg.read_write(p_cb, rejected_buf, ResourceUsage.COMPUTE_READ_WRITE)

            p_cf = fg.add_pass("finalize_coarse_queue")
            coarse_work_queue = fg.read_write(p_cf, coarse_work_queue, ResourceUsage.COMPUTE_READ_WRITE)

        if visible_count > 0:
            p_fb = fg.add_pass("build_full_queue")
            fg.read(p_fb, chunk_pool, ResourceUsage.COMPUTE_READ)
            fg.read(p_fb, hiz_pyramid, ResourceUsage.SAMPLED_READ)
            work_queue = fg.write(p_fb, work_queue, ResourceUsage.COMPUTE_WRITE)
            rejected_buf = fg.read_write(p_fb, rejected_buf, ResourceUsage.COMPUTE_READ_WRITE)

            p_ff = fg.add_pass("finalize_full_queue")
            work_queue = fg.read_write(p_ff, work_queue, ResourceUsage.COMPUTE_READ_WRITE)

            p_hb = fg.add_pass("build_heavy_queue")
            fg.read(p_hb, chunk_pool, ResourceUsage.COMPUTE_READ)
            fg.read(p_hb, hiz_pyramid, ResourceUsage.SAMPLED_READ)
            heavy_queue_state = fg.write(p_hb, heavy_queue_state, ResourceUsage.COMPUTE_WRITE)
            heavy_queue_items = fg.write(p_hb, heavy_queue_items, ResourceUsage.COMPUTE_WRITE)
            rejected_buf = fg.read_write(p_hb, rejected_buf, ResourceUsage.COMPUTE_READ_WRITE)

            p_hf = fg.add_pass("finalize_heavy_queue")
            heavy_queue_state = fg.read_write(p_hf, heavy_queue_state, ResourceUsage.COMPUTE_READ_WRITE)

        p_dp1 = fg.add_pass("depth_prepass_p1", is_graphics=True)
        fg.read(p_dp1, chunk_pool, ResourceUsage.MESH_SHADER_READ)
        if visible_count > 0:
            fg.read(p_dp1, work_queue, ResourceUsage.INDIRECT_READ)
            fg.read(p_dp1, heavy_queue_state, ResourceUsage.INDIRECT_READ)
            fg.read(p_dp1, heavy_queue_items, ResourceUsage.MESH_SHADER_READ)
        if coarse_visible_count > 0:
            fg.read(p_dp1, coarse_work_queue, ResourceUsage.INDIRECT_READ)
        depth_buffer = fg.write(p_dp1, depth_buffer, ResourceUsage.DEPTH_ATTACHMENT_WRITE)

        p_hiz1 = fg.add_pass("hiz_build_p1")
        fg.read(p_hiz1, depth_buffer, ResourceUsage.DEPTH_SAMPLED_READ)
        hiz_pyramid = fg.write(p_hiz1, hiz_pyramid, ResourceUsage.COMPUTE_WRITE)

        if hiz_active:
            if visible_count > 0:
                p_p2 = fg.add_pass("build_full_heavy_p2")
                fg.read(p_p2, hiz_pyramid, ResourceUsage.SAMPLED_READ)
                fg.read(p_p2, rejected_buf, ResourceUsage.INDIRECT_READ)
                work_queue = fg.read_write(p_p2, work_queue, ResourceUsage.COMPUTE_READ_WRITE)
                heavy_queue_state = fg.read_write(p_p2, heavy_queue_state, ResourceUsage.COMPUTE_READ_WRITE)
                heavy_queue_items = fg.read_write(p_p2, heavy_queue_items, ResourceUsage.COMPUTE_READ_WRITE)
            if coarse_visible_count > 0:
                p_cp2 = fg.add_pass("build_coarse_p2")
                fg.read(p_cp2, hiz_pyramid, ResourceUsage.SAMPLED_READ)
                fg.read(p_cp2, rejected_buf, ResourceUsage.INDIRECT_READ)
                coarse_work_queue = fg.read_write(p_cp2, coarse_work_queue, ResourceUsage.COMPUTE_READ_WRITE)

            p_dp2 = fg.add_pass("depth_prepass_p2", is_graphics=True)
            if visible_count > 0:
                fg.read(p_dp2, work_queue, ResourceUsage.INDIRECT_READ)
                fg.read(p_dp2, heavy_queue_state, ResourceUsage.INDIRECT_READ)
                fg.read(p_dp2, heavy_queue_items, ResourceUsage.MESH_SHADER_READ)
            if coarse_visible_count > 0:
                fg.read(p_dp2, coarse_work_queue, ResourceUsage.INDIRECT_READ)
            depth_buffer = fg.read_write(p_dp2, depth_buffer, ResourceUsage.DEPTH_ATTACHMENT_WRITE)

            p_hiz2 = fg.add_pass("hiz_build_p2", has_side_effects=True)
            fg.read(p_hiz2, depth_buffer, ResourceUsage.DEPTH_SAMPLED_READ)
            hiz_pyramid = fg.write(p_hiz2, hiz_pyramid, ResourceUsage.COMPUTE_WRITE)

        p_gb = fg.add_pass("gbuffer_mrt", is_graphics=True)
        fg.read(p_gb, chunk_pool, ResourceUsage.MESH_SHADER_READ)
        if visible_count > 0:
            fg.read(p_gb, work_queue, ResourceUsage.INDIRECT_READ)
            fg.read(p_gb, heavy_queue_state, ResourceUsage.INDIRECT_READ)
            fg.read(p_gb, heavy_queue_items, ResourceUsage.MESH_SHADER_READ)
        if coarse_visible_count > 0:
            fg.read(p_gb, coarse_work_queue, ResourceUsage.INDIRECT_READ)
        fg.read(p_gb, depth_buffer, ResourceUsage.DEPTH_ATTACHMENT_READ_ONLY)
        gbuffer0 = fg.write(p_gb, gbuffer0, ResourceUsage.COLOR_ATTACHMENT_WRITE)
        gbuffer1 = fg.write(p_gb, gbuffer1, ResourceUsage.COLOR_ATTACHMENT_WRITE)
        gbuffer2 = fg.write(p_gb, gbuffer2, ResourceUsage.COLOR_ATTACHMENT_WRITE)

        if visible_count > 0:
            p_hrb = fg.add_pass("heavy_queue_readback", has_side_effects=True)
            fg.read(p_hrb, heavy_queue_state, ResourceUsage.TRANSFER_SRC)
            heavy_readback = fg.write(p_hrb, heavy_readback, ResourceUsage.TRANSFER_DST)

        p_lc = fg.add_pass("light_collect_emitters", queue=QueueType.ASYNC_COMPUTE)
        fg.read(p_lc, chunk_pool, ResourceUsage.COMPUTE_READ)
        light_instances = fg.write(p_lc, light_instances, ResourceUsage.COMPUTE_WRITE)

        p_lg = fg.add_pass("light_grid_build", queue=QueueType.ASYNC_COMPUTE)
        fg.read(p_lg, light_instances, ResourceUsage.COMPUTE_READ)
        light_grid_headers = fg.write(p_lg, light_grid_headers, ResourceUsage.COMPUTE_WRITE)
        light_grid_indices = fg.write(p_lg, light_grid_indices, ResourceUsage.COMPUTE_WRITE)

        p_erb = fg.add_pass("entity_light_readback", has_side_effects=True)
        fg.read(p_erb, light_instances, ResourceUsage.TRANSFER_SRC)
        entity_light_readback = fg.write(p_erb, entity_light_readback, ResourceUsage.TRANSFER_DST)

        p_di = fg.add_pass("light_direct_initial_temporal")
        fg.read(p_di, gbuffer0, ResourceUsage.COMPUTE_READ)
        fg.read(p_di, gbuffer1, ResourceUsage.COMPUTE_READ)
        fg.read(p_di, light_instances, ResourceUsage.COMPUTE_READ)
        fg.read(p_di, light_grid_headers, ResourceUsage.COMPUTE_READ)
        fg.read(p_di, light_grid_indices, ResourceUsage.COMPUTE_READ)
        di_reservoirs = fg.read_write(p_di, di_reservoirs, ResourceUsage.COMPUTE_READ_WRITE)
        direct_radiance = fg.write(p_di, direct_radiance, ResourceUsage.COMPUTE_WRITE)
        direct_filtered = fg.write(p_di, direct_filtered, ResourceUsage.COMPUTE_WRITE)

        if direct_restir:
            p_ds = fg.add_pass("light_direct_spatial")
            fg.read(p_ds, gbuffer0, ResourceUsage.COMPUTE_READ)
            fg.read(p_ds, gbuffer1, ResourceUsage.COMPUTE_READ)
            di_reservoirs = fg.read_write(p_ds, di_reservoirs, ResourceUsage.COMPUTE_READ_WRITE)
            direct_radiance = fg.write(p_ds, direct_radiance, ResourceUsage.COMPUTE_WRITE)

            for idx in range(3):
                p_da = fg.add_pass(f"light_direct_atrous_{idx}")
                fg.read(p_da, gbuffer0, ResourceUsage.COMPUTE_READ)
                fg.read(p_da, gbuffer1, ResourceUsage.COMPUTE_READ)
                if idx == 0:
                    fg.read(p_da, direct_radiance, ResourceUsage.COMPUTE_READ)
                    direct_filtered = fg.write(p_da, direct_filtered, ResourceUsage.COMPUTE_WRITE)
                elif idx == 1:
                    fg.read(p_da, direct_filtered, ResourceUsage.COMPUTE_READ)
                    direct_radiance = fg.write(p_da, direct_radiance, ResourceUsage.COMPUTE_WRITE)
                else:
                    fg.read(p_da, direct_radiance, ResourceUsage.COMPUTE_READ)
                    direct_filtered = fg.write(p_da, direct_filtered, ResourceUsage.COMPUTE_WRITE)

        p_rt = fg.add_pass("rt_trace")
        fg.read(p_rt, gbuffer0, ResourceUsage.COMPUTE_READ)
        fg.read(p_rt, gbuffer1, ResourceUsage.COMPUTE_READ)
        fg.read(p_rt, gbuffer2, ResourceUsage.COMPUTE_READ)
        fg.read(p_rt, light_grid_headers, ResourceUsage.COMPUTE_READ)
        fg.read(p_rt, light_grid_indices, ResourceUsage.COMPUTE_READ)
        radiance = fg.write(p_rt, radiance, ResourceUsage.COMPUTE_WRITE)

        p_acc = fg.add_pass("rt_accumulate", has_side_effects=gi_enabled)
        fg.read(p_acc, radiance, ResourceUsage.COMPUTE_READ)
        fg.read(p_acc, history_a, ResourceUsage.COMPUTE_READ)
        history_b = fg.write(p_acc, history_b, ResourceUsage.COMPUTE_WRITE)

        for idx in range(3):
            p_dn = fg.add_pass(f"rt_denoise_{idx}")
            if idx == 0:
                fg.read(p_dn, history_b, ResourceUsage.COMPUTE_READ)
                radiance = fg.write(p_dn, radiance, ResourceUsage.COMPUTE_WRITE)
            elif idx == 1:
                fg.read(p_dn, radiance, ResourceUsage.COMPUTE_READ)
                history_a = fg.write(p_dn, history_a, ResourceUsage.COMPUTE_WRITE)
            else:
                fg.read(p_dn, history_a, ResourceUsage.COMPUTE_READ)
                filtered_output = fg.write(p_dn, filtered_output, ResourceUsage.COMPUTE_WRITE)

        p_comp = fg.add_pass("composite_swapchain", is_graphics=True)
        fg.read(p_comp, gbuffer0, ResourceUsage.FRAGMENT_READ)
        fg.read(p_comp, gbuffer1, ResourceUsage.FRAGMENT_READ)
        fg.read(p_comp, gbuffer2, ResourceUsage.FRAGMENT_READ)
        fg.read(p_comp, direct_filtered, ResourceUsage.FRAGMENT_READ)
        if gi_enabled:
            fg.read(p_comp, filtered_output, ResourceUsage.FRAGMENT_READ)
        swapchain = fg.write(p_comp, swapchain, ResourceUsage.COLOR_ATTACHMENT_WRITE)

    p_ui = fg.add_pass("ui_overlay", is_graphics=True, infer_ui_load_op=True)
    if has_world:
        swapchain = fg.read_write(p_ui, swapchain, ResourceUsage.COLOR_ATTACHMENT_READ_WRITE)
    else:
        swapchain = fg.write(p_ui, swapchain, ResourceUsage.COLOR_ATTACHMENT_WRITE)

    p_pres = fg.add_pass("present_transition")
    swapchain = fg.read_write(p_pres, swapchain, ResourceUsage.PRESENT)
    fg.set_backbuffer_target(swapchain)
    fg.compile()
    return fg


def run_tests():
    results = []

    def check(name: str, cond: bool, detail: str = ""):
        results.append((name, cond, detail))
        status = "SUCESSO" if cond else "FALHA"
        suffix = f" — {detail}" if detail and not cond else ""
        print(f"[{status}] {name}{suffix}")

    fg_full = build_vox_engine_dag(gi_enabled=True, hiz_active=True, direct_restir=True)
    active_names = [fg_full.passes[i].name for i in fg_full.execution_order]
    check("cenario_1_dag_completo_sem_culled", all(not p.culled for p in fg_full.passes), f"culled={[p.name for p in fg_full.passes if p.culled]}")
    check("cenario_1_ui_infere_load", fg_full.passes[-2].resolved_ui_load_op == LoadOp.LOAD)
    check("cenario_1_present_eh_ultimo", active_names[-1] == "present_transition")

    fg_no_gi = build_vox_engine_dag(gi_enabled=False, hiz_active=True, direct_restir=True)
    culled_no_gi = {p.name for p in fg_no_gi.passes if p.culled}
    expected_culled_rt = {"rt_trace", "rt_accumulate", "rt_denoise_0", "rt_denoise_1", "rt_denoise_2"}
    check("cenario_2_gi_off_pass_culling", expected_culled_rt.issubset(culled_no_gi), f"culled={culled_no_gi}")
    check("cenario_2_composite_ativo", any(fg_no_gi.passes[i].name == "composite_swapchain" for i in fg_no_gi.execution_order))

    fg_no_hiz = build_vox_engine_dag(gi_enabled=True, hiz_active=False, direct_restir=True)
    active_no_hiz = {fg_no_hiz.passes[i].name for i in fg_no_hiz.execution_order}
    check("cenario_3_hiz_off_sem_p2", "depth_prepass_p2" not in active_no_hiz and "hiz_build_p2" not in active_no_hiz)

    fg_empty = build_vox_engine_dag(visible_count=0, coarse_visible_count=0)
    active_empty = [fg_empty.passes[i].name for i in fg_empty.execution_order]
    check("cenario_4_mundo_vazio_ui_clear", active_empty == ["ui_overlay", "present_transition"] and fg_empty.passes[0].resolved_ui_load_op == LoadOp.CLEAR, f"active={active_empty}")

    active_full_set = set(active_names)
    check("cenario_5_side_effects_preservados", {"apply_voxel_edits", "hiz_build_p2", "heavy_queue_readback", "entity_light_readback"}.issubset(active_full_set))

    fg_cycle = FrameGraph()
    res_a = fg_cycle.create_resource("a", ResourceKind.BUFFER, 64)
    res_b = fg_cycle.create_resource("b", ResourceKind.BUFFER, 64)
    p1 = fg_cycle.add_pass("p1")
    p2 = fg_cycle.add_pass("p2")
    res_b_v1 = fg_cycle.write(p1, res_b, ResourceUsage.COMPUTE_WRITE)
    fg_cycle.read(p2, res_b_v1, ResourceUsage.COMPUTE_READ)
    res_a_v1 = fg_cycle.write(p2, res_a, ResourceUsage.COMPUTE_WRITE)
    fg_cycle.read(p1, res_a_v1, ResourceUsage.COMPUTE_READ)
    fg_cycle.set_backbuffer_target(res_a_v1)
    cycle_detected = False
    try:
        fg_cycle.compile()
    except CycleError:
        cycle_detected = True
    check("cenario_6_deteccao_ciclo", cycle_detected)

    fg_rar = FrameGraph()
    buf = fg_rar.import_resource("shared_buf", ResourceKind.BUFFER)
    out1 = fg_rar.create_resource("out1", ResourceKind.IMAGE, 1024, 2)
    out2 = fg_rar.create_resource("out2", ResourceKind.IMAGE, 1024, 2)
    r1 = fg_rar.add_pass("reader_1")
    fg_rar.read(r1, buf, ResourceUsage.COMPUTE_READ)
    out1 = fg_rar.write(r1, out1, ResourceUsage.COMPUTE_WRITE)
    r2 = fg_rar.add_pass("reader_2")
    fg_rar.read(r2, buf, ResourceUsage.COMPUTE_READ)
    fg_rar.read(r2, out1, ResourceUsage.COMPUTE_READ)
    out2 = fg_rar.write(r2, out2, ResourceUsage.COLOR_ATTACHMENT_WRITE)
    fg_rar.set_backbuffer_target(out2)
    fg_rar.compile()
    buf_barriers_r2 = [b for b in fg_rar.passes[r2].barriers if b.resource_name == "shared_buf"]
    check("cenario_7_elisao_rar_zero_barreiras", len(buf_barriers_r2) == 0, f"barriers={buf_barriers_r2}")

    unaliased_bytes = sum(p.size_bytes for p in fg_full.physical_resources if not p.is_external)
    aliased_bytes = sum(b.size_bytes for b in fg_full.memory_blocks)
    saved_ratio = 1.0 - (aliased_bytes / unaliased_bytes)
    no_overlap = True
    for b in fg_full.memory_blocks:
        for i in range(len(b.occupied_ranges)):
            for j in range(i + 1, len(b.occupied_ranges)):
                a0, a1 = b.occupied_ranges[i]
                b0, b1 = b.occupied_ranges[j]
                if not (a1 < b0 or b1 < a0):
                    no_overlap = False
    alias_owner_undef = any(
        b.reason == "ALIAS_OWNER_CHANGE" and b.old_layout == ImageLayout.UNDEFINED
        for p in fg_full.passes
        for b in p.barriers
    )
    check("cenario_8_aliasing_sem_sobreposicao", no_overlap)
    check("cenario_8_aliasing_economia_vram", saved_ratio >= 0.20, f"unaliased={unaliased_bytes/1e6:.1f}MB aliased={aliased_bytes/1e6:.1f}MB saved={saved_ratio*100:.1f}%")
    check("cenario_8_aliasing_old_layout_undefined", alias_owner_undef)

    check("cenario_9_async_compute_cross_queue", len(fg_full.cross_queue_syncs) > 0 and fg_full.inter_frame_async_wait_required)
    fg_single = build_vox_engine_dag(has_async_compute=False)
    check("cenario_9_fallback_fila_unica", len(fg_single.cross_queue_syncs) == 0 and not fg_single.inter_frame_async_wait_required)

    print(f"\nResumo: {sum(1 for _, c, _ in results if c)}/{len(results)} casos passaram | VRAM transiente: {unaliased_bytes/1e6:.2f} MB -> {aliased_bytes/1e6:.2f} MB (economia {saved_ratio*100:.1f}%)")
    return 0 if all(c for _, c, _ in results) else 1


if __name__ == "__main__":
    sys.exit(run_tests())
