import math

from output import write_json

IDENTITY = [0.0, 0.0, 0.0, 1.0]
EYE = "#22201F"


class Rig:
    def __init__(self, name: str) -> None:
        self.name = name
        self.bones: list[dict] = []
        self.parts: list[dict] = []
        self.animations: list[dict] = []
        self.resting_height = 0.0

    def bone(self, name: str, parent: str | None, position: tuple) -> None:
        self.bones.append({"name": name, "parent": parent, "rest_translation": [round(value, 4) for value in position], "rest_rotation": IDENTITY, "pivot": [0, 0, 0]})
        if parent is None:
            self.resting_height = position[1]

    def box(self, bone: str, center: tuple, size: tuple, color: str) -> None:
        low = [round(center[axis] - size[axis] / 2, 4) for axis in range(3)]
        high = [round(center[axis] + size[axis] / 2, 4) for axis in range(3)]
        self.parts.append({"bone": bone, "from": low, "to": high, "color": color})

    def mirrored(self, bone: str, center: tuple, size: tuple, color: str) -> None:
        self.box(bone, center, size, color)
        self.box(bone, (-center[0], center[1], center[2]), size, color)

    def has(self, bone: str) -> bool:
        return any(entry["name"] == bone for entry in self.bones)

    def clip(self, name: str, duration: float, tracks: dict[str, dict], loop: bool = True) -> None:
        self.animations.append({
            "name": name, "duration": duration, "loop": "loop" if loop else "once",
            "tracks": [{"bone": bone, **channels} for bone, channels in tracks.items() if self.has(bone)],
        })

    def write(self) -> None:
        write_json(f"mobs/rigs/{self.name}.rig.json", {"name": self.name, "bones": self.bones, "parts": self.parts, "animations": self.animations})


def swing(duration: float, degrees: tuple, phase: float = 0.0, cycles: int = 1) -> dict:
    frames = []
    steps = cycles * 4
    for index in range(steps + 1):
        factor = round(math.sin(2 * math.pi * (index / 4 + phase)), 4)
        frames.append({"time": round(duration * index / steps, 3), "deg": [round(value * factor, 2) for value in degrees]})
    return {"rotations": frames}


def pose(duration: float, degrees: tuple) -> dict:
    return {"rotations": [{"time": 0.0, "deg": list(degrees)}, {"time": duration, "deg": list(degrees)}]}


def bob(duration: float, height: float, cycles: int = 1, lift: float = 0.0) -> dict:
    count = cycles * 4
    return {"positions": [
        {"time": round(duration * index / count, 3), "value": [0, round(lift + height * (1 - math.cos(2 * math.pi * index / 4)) / 2, 4), 0]}
        for index in range(count + 1)
    ]}


def gesture(duration: float, start: float, degrees: tuple) -> dict:
    return {"rotations": [
        {"time": 0.0, "deg": [0, 0, 0]}, {"time": round(start, 3), "deg": [0, 0, 0]},
        {"time": round(start + 0.25, 3), "deg": list(degrees)}, {"time": round(start + 0.6, 3), "deg": [-value * 0.4 for value in degrees]},
        {"time": round(start + 0.9, 3), "deg": [0, 0, 0]}, {"time": duration, "deg": [0, 0, 0]},
    ]}


def fall_over(rig: Rig, side_degrees: float = 88.0) -> None:
    rig.clip("death", 0.9, {"body": {
        "rotations": [{"time": 0.0, "deg": [0, 0, 0]}, {"time": 0.6, "deg": [0, 0, side_degrees]}, {"time": 0.9, "deg": [0, 0, side_degrees]}],
        "positions": [{"time": 0.0, "value": [0, 0, 0]}, {"time": 0.6, "value": [0, round(-rig.resting_height * 0.55, 3), 0]}, {"time": 0.9, "value": [0, round(-rig.resting_height * 0.55, 3), 0]}],
    }}, loop=False)


def quadruped(name: str, size: float, colors: dict[str, str], body: tuple = (0.42, 0.42, 0.85), leg: float = 0.42, neck: float = 0.18, ears: tuple = (0.07, 0.12), tail: tuple = (0.07, 0.07, 0.16), horns: str | None = None, hop: bool = False, wool: bool = False, spines: bool = False) -> Rig:
    rig = Rig(name)
    width, height, length = (value * size for value in body)
    leg_length = leg * size
    coat, belly, face, limb = colors["coat"], colors["belly"], colors["face"], colors["limb"]
    rig.bone("body", None, (0, leg_length + height / 2, 0))
    rig.box("body", (0, 0, 0), (width, height, length), coat)
    rig.box("body", (0, -height * 0.42, 0), (width * 0.8, height * 0.24, length * 0.86), belly)
    if wool:
        rig.box("body", (0, height * 0.12, 0), (width * 1.22, height * 1.02, length * 1.02), coat)
    if spines:
        for row in range(3):
            rig.box("body", (0, height * (0.5 + 0.12 * (row % 2)), length * (0.28 - 0.26 * row)), (width * 1.1, height * 0.3, length * 0.2), belly if row % 2 else limb)
    rig.bone("head", "body", (0, height * 0.3 + neck * size, length / 2))
    head = 0.27 * size
    if neck > 0.2:
        rig.box("head", (0, -neck * size * 0.55, -head * 0.25), (head * 0.6, neck * size * 1.2, head * 0.6), coat)
    rig.box("head", (0, head * 0.2, head * 0.3), (head, head * 0.95, head * 1.05), face)
    rig.box("head", (0, 0, head * 0.98), (head * 0.6, head * 0.5, head * 0.42), belly)
    rig.box("head", (0, head * 0.1, head * 1.22), (head * 0.24, head * 0.16, 0.02 * size), EYE)
    rig.mirrored("head", (head * 0.51, head * 0.35, head * 0.5), (0.02 * size, head * 0.17, head * 0.14), EYE)
    ear_width, ear_height = (value * size for value in ears)
    for side, bone in ((-1, "ear_left"), (1, "ear_right")):
        rig.bone(bone, "head", (side * head * 0.34, head * 0.65, head * 0.05))
        rig.box(bone, (0, ear_height / 2, 0), (ear_width, ear_height, ear_width * 0.5), coat)
    if horns:
        antlers(rig, head, size, horns, colors["horn"])
    for bone, side, end in (("leg_fl", -1, 1), ("leg_fr", 1, 1), ("leg_bl", -1, -1), ("leg_br", 1, -1)):
        thickness = 0.12 * size
        rig.bone(bone, "body", (side * (width / 2 - thickness * 0.6), -height * 0.4, end * (length / 2 - thickness * 0.8)))
        rig.box(bone, (0, (height * 0.4 - (leg_length + height / 2)) / 2, 0), (thickness, leg_length + height * 0.1, thickness), limb)
    rig.bone("tail", "body", (0, height * 0.25, -length / 2))
    rig.box("tail", (0, 0, -tail[2] * size / 2), tuple(value * size for value in tail), belly if hop else coat)
    quadruped_clips(rig, size, hop)
    return rig


def antlers(rig: Rig, head: float, size: float, kind: str, color: str) -> None:
    beam = 0.04 * size
    if kind == "curved":
        rig.mirrored("head", (head * 0.3, head * 0.85, -head * 0.1), (beam * 1.5, head * 0.5, beam * 1.5), color)
        rig.mirrored("head", (head * 0.36, head * 1.05, -head * 0.4), (beam * 1.4, beam * 1.5, head * 0.6), color)
    elif kind == "straight":
        rig.mirrored("head", (head * 0.26, head * 1.25, -head * 0.1), (beam, head * 1.2, beam), color)
    elif kind == "broad":
        rig.mirrored("head", (head * 0.7, head * 1.0, 0), (head * 0.8, beam, beam), color)
        rig.mirrored("head", (head * 1.25, head * 1.3, 0), (head * 0.7, head * 0.65, beam), color)
    else:
        rig.mirrored("head", (head * 0.32, head * 1.1, -head * 0.1), (beam, head * 0.95, beam), color)
        rig.mirrored("head", (head * 0.62, head * 1.4, -head * 0.1), (head * 0.6, beam, beam), color)
        rig.mirrored("head", (head * 0.85, head * 1.65, -head * 0.1), (beam, head * 0.5, beam), color)
        rig.mirrored("head", (head * 0.32, head * 1.25, head * 0.15), (beam, beam, head * 0.45), color)


def quadruped_clips(rig: Rig, size: float, hop: bool) -> None:
    rig.clip("idle", 4.0, {
        "body": bob(4.0, 0.015 * size, 2), "head": gesture(4.0, 1.0, (0, 22, 0)), "tail": swing(4.0, (0, 14, 0)),
        "ear_left": gesture(4.0, 2.4, (0, 0, 24)), "ear_right": gesture(4.0, 2.7, (0, 0, -24)),
    })
    for name, duration, reach in (("walk", 0.8, 26), ("run", 0.42, 44)):
        if hop:
            tracks = {"leg_fl": swing(duration, (reach, 0, 0)), "leg_fr": swing(duration, (reach, 0, 0)), "leg_bl": swing(duration, (reach * 1.2, 0, 0), 0.5), "leg_br": swing(duration, (reach * 1.2, 0, 0), 0.5), "body": bob(duration, 0.2 * size)}
        else:
            tracks = {"leg_fl": swing(duration, (reach, 0, 0)), "leg_br": swing(duration, (reach, 0, 0)), "leg_fr": swing(duration, (reach, 0, 0), 0.5), "leg_bl": swing(duration, (reach, 0, 0), 0.5), "tail": swing(duration, (0, 10, 0)), "body": bob(duration, 0.02 * size, 2)}
        rig.clip(name, duration, tracks)
    rig.clip("graze", 1.6, {"head": {"rotations": [{"time": 0.0, "deg": [48, 0, 0]}, {"time": 0.8, "deg": [60, 0, 0]}, {"time": 1.6, "deg": [48, 0, 0]}]}, "tail": swing(1.6, (0, 16, 0))})
    rig.clip("drink", 1.0, {"head": {"rotations": [{"time": 0.0, "deg": [56, 0, 0]}, {"time": 0.5, "deg": [62, 0, 0]}, {"time": 1.0, "deg": [56, 0, 0]}]}})
    rig.clip("attack", 0.6, {"head": {"rotations": [{"time": 0.0, "deg": [0, 0, 0]}, {"time": 0.2, "deg": [-24, 0, 0]}, {"time": 0.35, "deg": [30, 0, 0]}, {"time": 0.6, "deg": [0, 0, 0]}]}})
    drop = -rig.resting_height * 0.45
    folded = {leg: pose(3.0, (78 if leg[4] == "f" else -78, 0, 0)) for leg in ("leg_fl", "leg_fr", "leg_bl", "leg_br")}
    rig.clip("sleep", 3.0, {"body": bob(3.0, 0.015 * size, 1, drop), "head": pose(3.0, (32, 24, 0)), **folded})
    fall_over(rig)


def bird(name: str, size: float, colors: dict[str, str], leg: float = 0.14, neck: float = 0.1, wing: float = 0.42, beak: tuple = (0.06, 0.06, 0.12), crest: bool = False, wide_head: bool = False) -> Rig:
    rig = Rig(name)
    body = (0.24 * size, 0.25 * size, 0.42 * size)
    rig.bone("body", None, (0, leg * size + body[1] / 2, 0))
    rig.box("body", (0, 0, 0), body, colors["coat"])
    rig.box("body", (0, -body[1] * 0.2, body[2] * 0.12), (body[0] * 0.86, body[1] * 0.7, body[2] * 0.9), colors["belly"])
    rig.bone("head", "body", (0, body[1] * 0.4 + neck * size, body[2] * 0.42))
    head = (0.24 if wide_head else 0.18) * size
    if neck > 0.12:
        rig.box("head", (0, -neck * size * 0.4, 0), (head * 0.6, neck * size, head * 0.6), colors["face"])
    rig.box("head", (0, head * 0.4, 0), (head, head, head), colors["face"])
    rig.box("head", (0, head * 0.3, head * 0.5 + beak[2] * size / 2), tuple(value * size for value in beak), colors["beak"])
    rig.mirrored("head", (head * 0.3 if wide_head else head * 0.51, head * 0.55, head * 0.51 if wide_head else head * 0.15), (head * 0.24, head * 0.24, 0.02 * size) if wide_head else (0.02 * size, head * 0.2, head * 0.2), EYE)
    if crest:
        rig.box("head", (0, head * 1.0, 0), (head * 0.2, head * 0.3, head * 0.7), colors["beak"])
    for side, bone in ((-1, "wing_left"), (1, "wing_right")):
        rig.bone(bone, "body", (side * body[0] * 0.5, body[1] * 0.3, 0))
        rig.box(bone, (side * wing * size / 2, 0, 0), (wing * size, 0.035 * size, body[2] * 0.72), colors["wing"])
        rig.box(bone, (side * wing * size * 0.85, 0, -body[2] * 0.12), (wing * size * 0.35, 0.03 * size, body[2] * 0.5), colors["limb"])
    for side, bone in ((-1, "leg_left"), (1, "leg_right")):
        rig.bone(bone, "body", (side * body[0] * 0.25, -body[1] * 0.45, 0))
        rig.box(bone, (0, -leg * size / 2, 0), (0.03 * size, leg * size, 0.03 * size), colors["beak"])
        rig.box(bone, (0, -leg * size + 0.01 * size, 0.03 * size), (0.07 * size, 0.02 * size, 0.1 * size), colors["beak"])
    rig.bone("tail", "body", (0, body[1] * 0.2, -body[2] * 0.5))
    rig.box("tail", (0, 0, -0.08 * size), (body[0] * 0.7, 0.03 * size, 0.18 * size), colors["wing"])
    bird_clips(rig, size)
    return rig


def folded_wings(duration: float) -> dict[str, dict]:
    return {"wing_left": pose(duration, (0, 0, 82)), "wing_right": pose(duration, (0, 0, -82))}


def bird_clips(rig: Rig, size: float) -> None:
    rig.clip("idle", 3.2, {**folded_wings(3.2), "head": gesture(3.2, 0.8, (0, 34, 12)), "tail": gesture(3.2, 2.0, (18, 0, 0))})
    rig.clip("walk", 0.5, {**folded_wings(0.5), "leg_left": swing(0.5, (30, 0, 0)), "leg_right": swing(0.5, (30, 0, 0), 0.5), "head": swing(0.5, (8, 0, 0))})
    for name, duration, reach in (("fly", 0.46, 38), ("run", 0.28, 48)):
        rig.clip(name, duration, {"wing_left": swing(duration, (0, 0, -reach)), "wing_right": swing(duration, (0, 0, reach)), "leg_left": pose(duration, (70, 0, 0)), "leg_right": pose(duration, (70, 0, 0)), "body": bob(duration, 0.05 * size)})
    rig.clip("graze", 0.9, {**folded_wings(0.9), "body": pose(0.9, (24, 0, 0)), "head": swing(0.9, (34, 0, 0))})
    rig.clip("swim", 1.4, {**folded_wings(1.4), "body": bob(1.4, 0.03 * size), "leg_left": swing(1.4, (30, 0, 0)), "leg_right": swing(1.4, (30, 0, 0), 0.5)})
    rig.clip("sleep", 3.0, {**folded_wings(3.0), "body": bob(3.0, 0.01 * size, 1, -rig.resting_height * 0.3), "head": pose(3.0, (20, 70, 0))})
    rig.clip("attack", 0.5, {"wing_left": pose(0.5, (0, 0, -35)), "wing_right": pose(0.5, (0, 0, 35)), "head": swing(0.5, (30, 0, 0))})
    fall_over(rig)


def insect(name: str, size: float, colors: dict[str, str], wing: tuple, slender: bool = False, glow: bool = False) -> Rig:
    rig = Rig(name)
    length = (0.62 if slender else 0.34) * size
    thickness = (0.09 if slender else 0.16) * size
    rig.bone("body", None, (0, 0.2 * size, 0))
    segments = 4
    for index in range(segments):
        color = colors["coat"] if index % 2 == 0 else colors["belly"]
        rig.box("body", (0, 0, length * (0.375 - index * 0.25)), (thickness, thickness, length / segments), color)
    if glow:
        rig.box("body", (0, 0, -length * 0.55), (thickness * 1.2, thickness * 1.2, length * 0.3), colors["glow"])
    rig.box("body", (0, thickness * 0.15, length * 0.62), (thickness * 1.1, thickness, thickness), colors["face"])
    rig.mirrored("body", (thickness * 0.35, thickness * 0.9, length * 0.72), (0.015 * size, thickness * 0.7, 0.015 * size), EYE)
    for side, bone in ((-1, "wing_left"), (1, "wing_right")):
        rig.bone(bone, "body", (side * thickness * 0.4, thickness * 0.5, length * 0.1))
        rig.box(bone, (side * wing[0] * size / 2, 0, wing[1] * size * 0.3), (wing[0] * size, 0.015 * size, wing[1] * size * 0.6), colors["wing"])
        rig.box(bone, (side * wing[0] * size * 0.42, 0, -wing[1] * size * 0.32), (wing[0] * size * 0.8, 0.015 * size, wing[1] * size * 0.5), colors["limb"])
    for clip, duration, reach in (("idle", 0.5, 46), ("walk", 0.32, 52), ("run", 0.2, 60)):
        rig.clip(clip, duration, {"wing_left": swing(duration, (0, 0, -reach)), "wing_right": swing(duration, (0, 0, reach)), "body": bob(duration, 0.05 * size)})
    rig.clip("graze", 0.8, {"wing_left": swing(0.8, (0, 0, -30)), "wing_right": swing(0.8, (0, 0, 30)), "body": pose(0.8, (30, 0, 0))})
    rig.clip("sleep", 2.0, {"wing_left": pose(2.0, (0, 0, -78)), "wing_right": pose(2.0, (0, 0, 78))})
    fall_over(rig)
    return rig


def fish(name: str, size: float, colors: dict[str, str]) -> Rig:
    rig = Rig(name)
    rig.bone("body", None, (0, 0.2 * size, 0))
    rig.box("body", (0, 0, 0), (0.14 * size, 0.24 * size, 0.46 * size), colors["coat"])
    rig.box("body", (0, -0.06 * size, 0.02 * size), (0.15 * size, 0.1 * size, 0.38 * size), colors["belly"])
    rig.box("body", (0, 0.15 * size, -0.02 * size), (0.03 * size, 0.09 * size, 0.22 * size), colors["limb"])
    rig.box("body", (0, 0.0, 0.26 * size), (0.1 * size, 0.15 * size, 0.08 * size), colors["face"])
    rig.mirrored("body", (0.072 * size, 0.03 * size, 0.18 * size), (0.015 * size, 0.045 * size, 0.045 * size), EYE)
    rig.bone("tail", "body", (0, 0, -0.23 * size))
    rig.box("tail", (0, 0, -0.1 * size), (0.03 * size, 0.24 * size, 0.18 * size), colors["limb"])
    for side, bone in ((-1, "fin_left"), (1, "fin_right")):
        rig.bone(bone, "body", (side * 0.07 * size, -0.03 * size, 0.08 * size))
        rig.box(bone, (side * 0.06 * size, 0, 0), (0.12 * size, 0.02 * size, 0.09 * size), colors["limb"])
    for clip, duration, reach in (("idle", 1.8, 10), ("walk", 0.7, 24), ("run", 0.32, 36)):
        rig.clip(clip, duration, {"tail": swing(duration, (0, reach, 0)), "body": swing(duration, (0, reach * 0.25, 0), 0.25), "fin_left": swing(duration, (0, 0, 16)), "fin_right": swing(duration, (0, 0, -16))})
    fall_over(rig)
    return rig


def shelled(name: str, size: float, colors: dict[str, str], kind: str) -> Rig:
    rig = Rig(name)
    rig.bone("body", None, (0, 0.16 * size, 0))
    if kind == "snail":
        rig.box("body", (0, -0.1 * size, 0.06 * size), (0.16 * size, 0.12 * size, 0.6 * size), colors["belly"])
        rig.box("body", (0, 0.14 * size, -0.06 * size), (0.18 * size, 0.36 * size, 0.36 * size), colors["coat"])
        rig.box("body", (0, 0.14 * size, -0.06 * size), (0.2 * size, 0.18 * size, 0.18 * size), colors["limb"])
    else:
        broad = 0.62 if kind == "crab" else 0.5
        rig.box("body", (0, 0.02 * size, 0), (broad * size, 0.18 * size, (0.38 if kind == "crab" else 0.6) * size), colors["coat"])
        rig.box("body", (0, 0.13 * size, 0), (broad * size * 0.7, 0.1 * size, 0.4 * size if kind != "crab" else 0.24 * size), colors["limb"])
    rig.bone("head", "body", (0, 0.0 if kind != "crab" else 0.08 * size, 0.3 * size if kind != "crab" else 0.2 * size))
    rig.box("head", (0, 0, 0.06 * size), (0.16 * size, 0.14 * size, 0.14 * size), colors["face"])
    rig.mirrored("head", (0.05 * size, 0.12 * size, 0.08 * size), (0.03 * size, 0.12 * size, 0.03 * size), colors["face"] if kind != "crab" else EYE)
    if kind != "snail":
        for bone, side, end in (("leg_fl", -1, 1), ("leg_fr", 1, 1), ("leg_bl", -1, -1), ("leg_br", 1, -1)):
            rig.bone(bone, "body", (side * 0.26 * size, -0.05 * size, end * 0.18 * size))
            rig.box(bone, (side * 0.05 * size, -0.05 * size, 0), (0.18 * size, 0.09 * size, 0.1 * size), colors["face"])
        if kind == "crab":
            rig.mirrored("head", (0.26 * size, 0, 0.16 * size), (0.16 * size, 0.12 * size, 0.18 * size), colors["coat"])
    legs = {"leg_fl": swing(0.8, (0, 26, 0)), "leg_br": swing(0.8, (0, 26, 0)), "leg_fr": swing(0.8, (0, 26, 0), 0.5), "leg_bl": swing(0.8, (0, 26, 0), 0.5)}
    rig.clip("idle", 3.0, {"head": gesture(3.0, 1.0, (10, 24, 0)), "body": bob(3.0, 0.01 * size)})
    rig.clip("walk", 0.8, {**legs, "body": swing(0.8, (3, 0, 3)), "head": swing(0.8, (6, 0, 0))})
    rig.clip("run", 0.8, {**legs, "head": pose(0.8, (0, 0, 0))})
    rig.clip("swim", 0.8, legs)
    rig.clip("graze", 1.6, {"head": swing(1.6, (24, 0, 0))})
    rig.clip("sleep", 3.0, {"head": {"positions": [{"time": 0.0, "value": [0, -0.02 * size, -0.2 * size]}, {"time": 3.0, "value": [0, -0.02 * size, -0.2 * size]}]}})
    fall_over(rig, 170.0)
    return rig


def biped(name: str, size: float, colors: dict[str, str], hat: str | None = None, wings: bool = False, bulky: float = 1.0, beard: bool = False, floating: bool = False) -> Rig:
    rig = Rig(name)
    leg = 0.26 * size
    torso = (0.32 * size * bulky, 0.38 * size, 0.22 * size * bulky)
    rig.bone("body", None, (0, leg + torso[1] / 2, 0))
    rig.box("body", (0, 0, 0), torso, colors["coat"])
    rig.box("body", (0, -torso[1] * 0.3, 0), (torso[0] * 1.06, torso[1] * 0.16, torso[2] * 1.08), colors["limb"])
    rig.bone("head", "body", (0, torso[1] / 2, 0))
    head = 0.3 * size
    rig.box("head", (0, head * 0.5, 0), (head, head, head), colors["face"])
    rig.mirrored("head", (head * 0.22, head * 0.5, head * 0.51), (head * 0.14, head * 0.2, 0.015 * size), EYE)
    if beard:
        rig.box("head", (0, head * 0.05, head * 0.5), (head * 0.9, head * 0.62, head * 0.18), colors["belly"])
        rig.box("head", (0, head * 0.38, head * 0.56), (head * 0.22, head * 0.2, head * 0.2), colors["face"])
    if hat == "pointed":
        for level, width in enumerate((1.16, 0.84, 0.5, 0.24)):
            rig.box("head", (0, head * (1.02 + level * 0.3), -head * 0.05 * level), (head * width, head * 0.32, head * width), colors["wing"])
    elif hat == "mushroom":
        rig.box("head", (0, head * 1.05, 0), (head * 1.9, head * 0.4, head * 1.9), colors["wing"])
        rig.box("head", (0, head * 1.35, 0), (head * 1.3, head * 0.3, head * 1.3), colors["wing"])
        rig.mirrored("head", (head * 0.6, head * 1.2, head * 0.5), (head * 0.26, head * 0.14, head * 0.26), colors["belly"])
    elif hat == "leaves":
        rig.box("head", (0, head * 1.05, 0), (head * 1.2, head * 0.25, head * 1.2), colors["wing"])
        antlers(rig, head * 0.8, size, "branched", colors["limb"])
    for side, arm, foot in ((-1, "arm_left", "leg_left"), (1, "arm_right", "leg_right")):
        rig.bone(arm, "body", (side * (torso[0] / 2 + 0.05 * size), torso[1] * 0.42, 0))
        rig.box(arm, (0, -0.15 * size, 0), (0.09 * size * bulky, 0.32 * size, 0.1 * size * bulky), colors["coat"])
        rig.box(arm, (0, -0.33 * size, 0), (0.08 * size * bulky, 0.07 * size, 0.09 * size * bulky), colors["face"])
        rig.bone(foot, "body", (side * torso[0] * 0.26, -torso[1] / 2, 0))
        rig.box(foot, (0, -leg / 2, 0), (0.11 * size * bulky, leg, 0.12 * size * bulky), colors["limb"])
        if wings:
            wing = f"wing_{'left' if side < 0 else 'right'}"
            rig.bone(wing, "body", (side * 0.05 * size, torso[1] * 0.25, -torso[2] * 0.55))
            rig.box(wing, (side * 0.22 * size, 0.12 * size, 0), (0.42 * size, 0.34 * size, 0.015 * size), colors["wing"])
            rig.box(wing, (side * 0.16 * size, -0.12 * size, 0), (0.28 * size, 0.24 * size, 0.015 * size), colors["wing"])
    biped_clips(rig, size, floating)
    return rig


def biped_clips(rig: Rig, size: float, floating: bool) -> None:
    def flutter(duration: float, cycles: int) -> dict[str, dict]:
        return {"wing_left": swing(duration, (0, 34, 0), cycles=cycles), "wing_right": swing(duration, (0, -34, 0), cycles=cycles)}

    hover = 0.12 * size if floating else 0.012 * size
    rig.clip("idle", 4.0, {"body": bob(4.0, hover, 2), "head": gesture(4.0, 1.2, (0, 26, 10)), "arm_right": gesture(4.0, 2.4, (-110, 0, 18)), "arm_left": swing(4.0, (4, 0, 0)), **flutter(4.0, 12)})
    for name, duration, reach in (("walk", 0.8, 30), ("run", 0.45, 48)):
        rig.clip(name, duration, {"leg_left": swing(duration, (reach, 0, 0)), "leg_right": swing(duration, (reach, 0, 0), 0.5), "arm_left": swing(duration, (reach, 0, 0), 0.5), "arm_right": swing(duration, (reach, 0, 0)), "body": bob(duration, max(hover, 0.03 * size), 2), **flutter(duration, 2)})
    rig.clip("graze", 1.2, {"body": pose(1.2, (24, 0, 0)), "arm_left": swing(1.2, (-40, 0, 0)), "arm_right": swing(1.2, (-40, 0, 0), 0.5)})
    rig.clip("attack", 0.7, {"arm_left": swing(0.7, (-90, 0, 0)), "arm_right": swing(0.7, (-90, 0, 0)), "body": swing(0.7, (14, 0, 0))})
    rig.clip("sleep", 3.0, {"body": bob(3.0, 0.012 * size, 1, -rig.resting_height * 0.35), "head": pose(3.0, (26, 0, 12)), "leg_left": pose(3.0, (-84, 0, 0)), "leg_right": pose(3.0, (-84, 0, 0))})
    fall_over(rig)
