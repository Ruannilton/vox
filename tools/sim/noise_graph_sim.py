#!/usr/bin/env python3
"""Simulador de grafos de ruido (IR, inlining, linear-scan regs[16], VM e tile 34x34 com declividade)."""

import json
import math
import pathlib
import struct
import sys

NOISE_GRAPH_HEADER_FMT = "<IIIf"
NOISE_GRAPH_HEADER_SIZE = 16
NOISE_NODE_OP_FMT = "<IIIIIIIIIIffffII"
NOISE_NODE_OP_SIZE = 64
COLUMN_TILE_SAMPLE_FMT = "<If"
COLUMN_TILE_SAMPLE_SIZE = 8
MAX_REGISTERS = 16
REG_NONE = 0xFFFFFFFF


def eval_mock_noise_2d(seed: int, x: float, z: float, freq: float, octaves: int) -> float:
    total = 0.0
    amp = 1.0
    norm = 0.0
    f = freq
    for octave in range(max(1, octaves)):
        v = math.sin((x * f + seed * 0.013 + octave * 7.1)) * math.cos((z * f - seed * 0.017 + octave * 3.7))
        total += v * amp
        norm += amp
        amp *= 0.5
        f *= 2.0
    return total / norm if norm > 0.0 else 0.0


def flatten_graph_doc(doc: dict, all_docs: dict, flat: list[dict]) -> int:
    node_map = {n["id"]: n for n in doc["nodes"]}
    output_nodes = [n for n in doc["nodes"] if n["kind"] == "Output"]
    assert output_nodes, f"grafo '{doc['id']}' sem no Output"
    incoming: dict[int, list[int | None]] = {}
    for conn in doc.get("connections", []):
        slots = incoming.setdefault(conn["to_node"], [None, None, None])
        if 0 <= conn.get("to_slot", 0) < 3:
            slots[conn.get("to_slot", 0)] = conn["from_node"]

    visiting: set[int] = set()
    resolved: dict[int, int] = {}

    def visit(nid: int) -> int:
        if nid in resolved:
            return resolved[nid]
        assert nid not in visiting, f"ciclo detectado no no {nid}"
        visiting.add(nid)
        node = node_map[nid]
        slots = incoming.get(nid, [None, None, None])
        if node["kind"] == "SubGraph":
            sub_id = node["subgraph_id"]
            sub_root = flatten_graph_doc(all_docs[sub_id], all_docs, flat)
            idx = flat[sub_root]["inputs"][0] if flat[sub_root]["node"]["kind"] == "Output" and flat[sub_root]["inputs"][0] is not None else sub_root
        else:
            inputs = [visit(s) if s is not None else None for s in slots]
            idx = len(flat)
            flat.append({"node": node, "inputs": inputs})
        visiting.remove(nid)
        resolved[nid] = idx
        return idx

    return visit(output_nodes[-1]["id"])


def compile_graph_doc(doc: dict, all_docs: dict) -> list[dict]:
    flat: list[dict] = []
    flatten_graph_doc(doc, all_docs, flat)

    last_use = list(range(len(flat)))
    for i, item in enumerate(flat):
        for src in item["inputs"]:
            if src is not None:
                last_use[src] = max(last_use[src], i)

    free_regs = list(range(MAX_REGISTERS))
    active: list[tuple[int, int]] = []
    assigned: list[int] = [0] * len(flat)
    for i in range(len(flat)):
        still_active = []
        for end_i, reg in active:
            if end_i < i:
                free_regs.append(reg)
            else:
                still_active.append((end_i, reg))
        active = still_active
        free_regs.sort()
        assert free_regs, f"grafo '{doc['id']}' excedeu {MAX_REGISTERS} registradores"
        reg = free_regs.pop(0)
        assigned[i] = reg
        active.append((last_use[i], reg))

    ops = []
    for i, item in enumerate(flat):
        node = item["node"]
        ops.append({
            "kind": node["kind"],
            "sub_op": node.get("sub_op", 0),
            "dst_reg": assigned[i],
            "src_a": assigned[item["inputs"][0]] if item["inputs"][0] is not None else REG_NONE,
            "src_b": assigned[item["inputs"][1]] if item["inputs"][1] is not None else REG_NONE,
            "src_c": assigned[item["inputs"][2]] if item["inputs"][2] is not None else REG_NONE,
            "seed_offset": node.get("seed_offset", 0),
            "octaves": node.get("octaves", 1),
            "param0": node.get("param0", 0.0),
            "param1": node.get("param1", 0.0),
            "param2": node.get("param2", 0.0),
            "param3": node.get("param3", 0.0),
        })
    return ops


def eval_ops(ops: list[dict], seed: int, ctx: dict) -> float:
    regs = [0.0] * MAX_REGISTERS
    out = 0.0
    for op in ops:
        kind = op["kind"]
        dst = op["dst_reg"]
        a = regs[op["src_a"]] if op["src_a"] != REG_NONE else 0.0
        b = regs[op["src_b"]] if op["src_b"] != REG_NONE else 0.0
        c = regs[op["src_c"]] if op["src_c"] != REG_NONE else 0.0
        if kind == "Constant":
            val = op["param0"]
        elif kind == "ContextInput":
            mapping = ["raw_x", "raw_z", "warped_x", "warped_z", "base_height", "eroded_height", "temperature", "humidity"]
            val = ctx.get(mapping[op["sub_op"]], 0.0) if op["sub_op"] < len(mapping) else 0.0
        elif kind == "Noise2D":
            val = eval_mock_noise_2d(seed ^ op["seed_offset"], ctx["warped_x"], ctx["warped_z"], op["param0"], op["octaves"])
        elif kind == "MathUnary":
            sub = op["sub_op"]
            if sub == 0:
                val = abs(a)
            elif sub == 1:
                val = -a
            elif sub == 2:
                val = math.floor(a)
            elif sub == 3:
                val = math.ceil(a)
            elif sub == 4:
                val = math.sqrt(max(a, 0.0))
            elif sub == 5:
                val = math.sin(a)
            elif sub == 6:
                val = math.cos(a)
            elif sub == 7:
                val = max(0.0, min(1.0, a))
            elif sub == 8:
                val = a * a
            elif sub == 9:
                val = 1.0 - a
            else:
                val = a
        elif kind == "MathBinary":
            lhs = regs[op["src_a"]] if op["src_a"] != REG_NONE else op["param0"]
            rhs = regs[op["src_b"]] if op["src_b"] != REG_NONE else op["param1"]
            sub = op["sub_op"]
            if sub == 0:
                val = lhs + rhs
            elif sub == 1:
                val = lhs - rhs
            elif sub == 2:
                val = lhs * rhs
            elif sub == 3:
                val = lhs / rhs if abs(rhs) > 1e-6 else 0.0
            elif sub == 4:
                val = min(lhs, rhs)
            elif sub == 5:
                val = max(lhs, rhs)
            elif sub == 6:
                val = max(lhs, 0.0) ** rhs
            else:
                val = lhs
        elif kind == "Interpolate":
            start = regs[op["src_a"]] if op["src_a"] != REG_NONE else op["param0"]
            end = regs[op["src_b"]] if op["src_b"] != REG_NONE else op["param1"]
            t = regs[op["src_c"]] if op["src_c"] != REG_NONE else op["param2"]
            if op["sub_op"] == 1:
                clamped = max(0.0, min(1.0, t))
                t = clamped * clamped * (3.0 - 2.0 * clamped)
            val = start + (end - start) * t
        elif kind == "Remap":
            span = op["param1"] - op["param0"]
            t = max(0.0, min(1.0, (a - op["param0"]) / span)) if abs(span) > 1e-6 else 0.0
            val = op["param2"] + t * (op["param3"] - op["param2"])
        elif kind == "SmoothSelect":
            low = regs[op["src_b"]] if op["src_b"] != REG_NONE else op["param2"]
            high = regs[op["src_c"]] if op["src_c"] != REG_NONE else op["param3"]
            threshold = op["param0"]
            falloff = op["param1"]
            if falloff <= 1e-6:
                val = high if a >= threshold else low
            else:
                t = max(0.0, min(1.0, (a - (threshold - falloff)) / (2.0 * falloff)))
                smooth = t * t * (3.0 - 2.0 * t)
                val = low + (high - low) * smooth
        elif kind == "Clamp":
            lo = min(op["param0"], op["param1"])
            hi = max(op["param0"], op["param1"])
            val = max(lo, min(hi, a))
        elif kind == "Terrace":
            steps = max(op["param0"], 1.0)
            edge = max(0.01, min(1.0, op["param1"]))
            lo = op["param2"]
            hi = op["param3"]
            span = hi - lo
            if abs(span) <= 1e-6:
                val = a
            else:
                norm = max(0.0, min(1.0, (a - lo) / span))
                scaled = norm * steps
                idx = math.floor(scaled)
                frac = scaled - idx
                t = max(0.0, min(1.0, (frac - (1.0 - edge)) / edge))
                smooth_frac = t * t * (3.0 - 2.0 * t)
                val = lo + ((idx + smooth_frac) / steps) * span
        elif kind == "Output":
            val = a
            out = val
        else:
            val = 0.0
        regs[dst] = val
    return out


def main() -> int:
    assert struct.calcsize(NOISE_GRAPH_HEADER_FMT) == NOISE_GRAPH_HEADER_SIZE
    assert struct.calcsize(NOISE_NODE_OP_FMT) == NOISE_NODE_OP_SIZE
    assert struct.calcsize(COLUMN_TILE_SAMPLE_FMT) == COLUMN_TILE_SAMPLE_SIZE

    graphs_dir = pathlib.Path(__file__).resolve().parents[2] / "mods" / "core" / "worldgen" / "graphs"
    docs = {}
    for path in sorted(graphs_dir.glob("*.vgraph.json")):
        doc = json.loads(path.read_text(encoding="utf-8"))
        docs[doc["id"]] = doc

    assert len(docs) == 7, f"esperados 7 grafos no core, encontrados {len(docs)}"
    compiled = {gid: compile_graph_doc(doc, docs) for gid, doc in docs.items()}

    tile = [[0.0] * 34 for _ in range(34)]
    for gz in range(34):
        for gx in range(34):
            ctx = {"raw_x": float(gx - 1), "raw_z": float(gz - 1), "warped_x": float(gx - 1), "warped_z": float(gz - 1)}
            base_h = eval_ops(compiled["core:base_terrain"], 13388, ctx)
            ctx["base_height"] = base_h
            eroded_h = eval_ops(compiled["core:erosion"], 13388, ctx)
            tile[gz][gx] = 128.0 + eroded_h * 128.0

    max_slope = 0.0
    for lz in range(32):
        for lx in range(32):
            dhdx = 0.5 * (tile[lz + 1][lx + 2] - tile[lz + 1][lx])
            dhdz = 0.5 * (tile[lz + 2][lx + 1] - tile[lz][lx + 1])
            slope = math.hypot(dhdx, dhdz)
            max_slope = max(max_slope, slope)
            assert math.isfinite(slope)

    print(f"noise_graph_sim OK: 7 core graphs compiled (<=16 regs), tile 34x34 max_slope={max_slope:.4f}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
