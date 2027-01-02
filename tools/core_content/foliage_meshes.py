import math
from dataclasses import dataclass, field

from output import write_json

MAXIMUM_VERTICES = 32
MAXIMUM_TRIANGLES = 24
MESH_RADIUS = 0.88
MESH_BOTTOM = -0.25
MESH_TOP = 1.4
NEVER_CULLED = 7
WHOLE = (0.0, 0.0, 1.0, 1.0)


@dataclass
class FoliageMesh:
    vertices: list[list[float]] = field(default_factory=list)
    triangles: list[list[int]] = field(default_factory=list)
    uvs: list[list[float]] = field(default_factory=list)

    def quad(self, corners: list[tuple], region: tuple = WHOLE) -> "FoliageMesh":
        left, top, right, bottom = region
        base = len(self.vertices)
        self.vertices += [[round(value, 5) for value in corner] for corner in corners]
        self.uvs += [[left, 1 - bottom], [right, 1 - bottom], [right, 1 - top], [left, 1 - top]]
        self.triangles += [[base, base + 1, base + 2], [base, base + 2, base + 3]]
        return self

    def card(self, yaw: float, width: float, height: float, offset: float = 0.0, lean: float = 0.0, base: float = 0.0, region: tuple = WHOLE) -> "FoliageMesh":
        side_x, side_z = math.cos(yaw), math.sin(yaw)
        out_x, out_z = -side_z, side_x
        low = (0.5 + out_x * offset, base, 0.5 + out_z * offset)
        high = (low[0] + out_x * lean, base + height, low[2] + out_z * lean)
        half = width / 2
        return self.quad([
            (low[0] - side_x * half, low[1], low[2] - side_z * half), (low[0] + side_x * half, low[1], low[2] + side_z * half),
            (high[0] + side_x * half, high[1], high[2] + side_z * half), (high[0] - side_x * half, high[1], high[2] - side_z * half),
        ], region)

    def dish(self, center: tuple, yaw: float, size: float, tilt: float, region: tuple) -> "FoliageMesh":
        side = (math.cos(yaw), 0.0, math.sin(yaw))
        up = (-side[2] * math.cos(tilt), math.sin(tilt), side[0] * math.cos(tilt))
        half = size / 2
        corners = []
        for across, along in ((-half, -half), (half, -half), (half, half), (-half, half)):
            corners.append(tuple(center[axis] + side[axis] * across + up[axis] * along for axis in range(3)))
        return self.quad(corners, region)

    def write(self, name: str) -> None:
        if len(self.vertices) > MAXIMUM_VERTICES or len(self.triangles) > MAXIMUM_TRIANGLES:
            raise ValueError(f"{name}: {len(self.vertices)} vertices e {len(self.triangles)} triangulos")
        for x, y, z in self.vertices:
            if math.hypot(x - 0.5, z - 0.5) > MESH_RADIUS or not MESH_BOTTOM <= y <= MESH_TOP:
                raise ValueError(f"{name}: vertice {(x, y, z)} alem da sobra de folhagem")
        write_json(f"meshes/{name}.json", {
            "name": name, "vertices": self.vertices, "triangles": self.triangles, "uvs": self.uvs,
            "cull_tags": [NEVER_CULLED] * len(self.triangles),
        })


def tuft(height: float = 1.0, width: float = 1.25) -> FoliageMesh:
    mesh = FoliageMesh()
    for index in range(3):
        mesh.card(index * math.pi / 3 + 0.2, width, height, 0.0, 0.12)
    for index in range(3):
        mesh.card(index * math.tau / 3 + 0.7, width * 0.8, height * 0.62, 0.22, 0.28)
    return mesh


def bush(height: float = 1.0) -> FoliageMesh:
    mesh = FoliageMesh()
    for index in range(3):
        mesh.card(index * math.pi / 3, 1.3, height, 0.0, 0.0)
    for index in range(4):
        mesh.card(index * math.tau / 4 + 0.5, 1.0, height * 0.66, 0.34, -0.14, -0.04)
    return mesh.dish((0.5, height * 0.66, 0.5), 0.8, 1.05, 0.35, WHOLE)


def fronds(reach: float = 0.62, height: float = 0.75) -> FoliageMesh:
    mesh = FoliageMesh()
    for index in range(6):
        yaw = index * math.tau / 6 + 0.3
        tall = height * (1.0 if index % 2 else 0.72)
        mesh.card(yaw, 0.7, tall, 0.03, reach * (0.75 if index % 2 else 1.0))
    return mesh


STEM_REGION = (0.0, 0.0, 0.5, 1.0)
HEAD_REGION = (0.5, 0.0, 1.0, 0.5)
ROSETTE_REGION = (0.5, 0.5, 1.0, 1.0)
CAP_SIDE_REGION = (0.0, 0.0, 1.0, 0.5)
CROWN_REGION = (0.0, 0.5, 0.5, 1.0)
SQUARE_CORNERS = ((-1, -1), (1, -1), (1, 1), (-1, 1))


def flower(head: str) -> FoliageMesh:
    mesh = FoliageMesh()
    for stem, (offset_x, offset_z, tall, yaw) in enumerate(((-0.17, -0.08, 0.72, 0.5), (0.2, 0.14, 0.5, 3.4))):
        start = len(mesh.vertices)
        mesh.card(yaw, 0.42, tall, region=STEM_REGION)
        if head == "open":
            crossed_heads(mesh, (0.5, tall + 0.05, 0.5), yaw, 0.48, 0.5)
        else:
            for turn in (0.0, math.pi / 2):
                mesh.card(yaw + turn, 0.4, 0.4, base=tall - 0.08, region=HEAD_REGION)
        if head == "ball" and stem == 0:
            mesh.dish((0.5, tall + 0.12, 0.5), yaw + math.pi / 4, 0.4, 0.0, HEAD_REGION)
        for vertex in mesh.vertices[start:]:
            vertex[0] = round(vertex[0] + offset_x, 5)
            vertex[2] = round(vertex[2] + offset_z, 5)
    mesh.dish((0.45, 0.08, 0.45), 0.4, 0.66, 0.14, ROSETTE_REGION)
    return mesh if head == "ball" else mesh.dish((0.66, 0.06, 0.62), 2.4, 0.5, 0.16, ROSETTE_REGION)


def crossed_heads(mesh: FoliageMesh, center: tuple, yaw: float, size: float, tilt: float) -> None:
    mesh.dish(center, yaw, size, tilt, HEAD_REGION)
    mesh.dish(center, yaw + math.pi, size, tilt, HEAD_REGION)


def mushroom() -> FoliageMesh:
    mesh = FoliageMesh()
    mesh.card(math.pi / 4, 0.34, 0.42, region=ROSETTE_REGION).card(-math.pi / 4, 0.34, 0.42, region=ROSETTE_REGION)
    rim = mushroom_cap(mesh, (0.5, 0.5), 0.32, 0.32, 0.28)
    return mesh.quad([(x, 0.32, z) for x, z in rim], ROSETTE_REGION)


def mushroom_cap(mesh: FoliageMesh, center: tuple, reach: float, bottom: float, height: float) -> list[tuple]:
    rim = [(center[0] + x * reach, center[1] + z * reach) for x, z in SQUARE_CORNERS]
    summit = [(center[0] + x * reach * 0.6, center[1] + z * reach * 0.6) for x, z in SQUARE_CORNERS]
    for index in range(4):
        following = (index + 1) % 4
        mesh.quad([
            (rim[index][0], bottom, rim[index][1]), (rim[following][0], bottom, rim[following][1]),
            (summit[following][0], bottom + height, summit[following][1]), (summit[index][0], bottom + height, summit[index][1]),
        ], CAP_SIDE_REGION)
    mesh.quad([(x, bottom + height, z) for x, z in summit], CROWN_REGION)
    return rim


def crop_rows() -> FoliageMesh:
    mesh = FoliageMesh()
    for offset in (-0.27, 0.27):
        mesh.card(0.0, 1.1, 1.0, offset, offset * 0.25)
        mesh.card(math.pi / 2, 1.1, 1.0, offset, offset * 0.25)
    mesh.card(math.pi / 4, 1.2, 0.95)
    return mesh.card(-math.pi / 4, 1.2, 0.95)


def column(width: float = 1.1) -> FoliageMesh:
    mesh = FoliageMesh()
    for index in range(3):
        mesh.card(index * math.pi / 3 + 0.3, width, 1.0)
    return mesh


def young_tree() -> FoliageMesh:
    mesh = FoliageMesh()
    for index in range(3):
        mesh.card(index * math.pi / 3, 1.0, 1.05)
    return mesh.dish((0.5, 0.7, 0.5), 0.6, 0.75, 0.3, (0.1, 0.0, 0.9, 0.7))


def tall_flower() -> FoliageMesh:
    mesh = FoliageMesh()
    mesh.card(0.5, 0.6, 1.1, region=STEM_REGION).card(0.5 + math.pi / 2, 0.6, 1.1, region=STEM_REGION)
    crossed_heads(mesh, (0.5, 1.04, 0.5), 0.5, 0.72, 0.6)
    mesh.dish((0.45, 0.1, 0.5), 0.4, 0.8, 0.2, ROSETTE_REGION)
    return mesh.dish((0.55, 0.3, 0.5), 2.0, 0.6, 0.3, ROSETTE_REGION)


def gourd(size: float) -> FoliageMesh:
    mesh = FoliageMesh()
    low, high, top = 0.5 - size / 2, 0.5 + size / 2, size * 0.75
    corners = ((low, low), (high, low), (high, high), (low, high))
    for index in range(4):
        start, end = corners[index], corners[(index + 1) % 4]
        mesh.quad([(start[0], 0.0, start[1]), (end[0], 0.0, end[1]), (end[0], top, end[1]), (start[0], top, start[1])], (0.0, 0.0, 1.0, 0.5))
    mesh.quad([(x, top, z) for x, z in corners], (0.0, 0.5, 0.5, 1.0))
    mesh.dish((low, 0.14, 0.5), 0.9, 0.6, 0.35, ROSETTE_REGION)
    mesh.dish((high, 0.12, 0.4), 3.6, 0.55, 0.3, ROSETTE_REGION)
    return mesh.card(0.7, 0.3, 0.22, base=top - 0.02, lean=0.1, region=ROSETTE_REGION)


def ground_patch() -> FoliageMesh:
    mesh = FoliageMesh()
    mesh.quad([(0.0, 0.03, 0.0), (1.0, 0.03, 0.0), (1.0, 0.03, 1.0), (0.0, 0.03, 1.0)])
    for index in range(4):
        mesh.dish((0.5 + 0.2 * math.cos(index * 1.7), 0.12 + index * 0.02, 0.5 + 0.2 * math.sin(index * 1.7)), index * 1.7, 0.75, 0.2 + index * 0.05, WHOLE)
    return mesh


def write_foliage_meshes() -> None:
    meshes = {
        "touceira_baixa": tuft(0.62, 1.1), "touceira": tuft(0.9), "touceira_alta": tuft(1.3), "arbusto": bush(1.05), "arbusto_baixo": bush(0.7),
        "samambaia": fronds(), "samambaia_alta": fronds(0.6, 1.1), "flor": flower("open"), "flor_em_taca": flower("cup"), "flor_em_bola": flower("ball"), "flor_alta": tall_flower(),
        "cogumelo": mushroom(), "lavoura": crop_rows(), "coluna": column(), "muda": young_tree(), "abobora_pequena": gourd(0.4), "abobora_grande": gourd(0.72),
        "tapete_vivo": ground_patch(),
    }
    for name, mesh in meshes.items():
        mesh.write(name)
