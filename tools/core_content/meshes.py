from output import write_json

NEVER_CULLED = 7
DIRECTIONS = ("norte", "sul", "leste", "oeste")
AXES = ("x", "z")
FACE_CORNERS = {
    "east": (4, 6, 5, 4, 7, 6),
    "west": (0, 1, 2, 0, 2, 3),
    "top": (3, 2, 6, 3, 6, 7),
    "bottom": (0, 4, 5, 0, 5, 1),
    "south": (1, 5, 6, 1, 6, 2),
    "north": (0, 3, 7, 0, 7, 4),
}


class MeshBuilder:
    def __init__(self) -> None:
        self.vertices: list[list[float]] = []
        self.triangles: list[list[int]] = []

    def box(self, low: tuple, high: tuple, hidden: tuple = ()) -> "MeshBuilder":
        base = len(self.vertices)
        x0, y0, z0 = (value / 16 for value in low)
        x1, y1, z1 = (value / 16 for value in high)
        self.vertices += [
            [x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0],
            [x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0],
        ]
        for face, corners in FACE_CORNERS.items():
            if face not in hidden:
                self.triangles += [[base + corner for corner in corners[start:start + 3]] for start in (0, 3)]
        return self

    def quad(self, *corners: tuple) -> "MeshBuilder":
        base = len(self.vertices)
        self.vertices += [[value / 16 for value in corner] for corner in corners]
        self.triangles += [[base, base + 1, base + 2], [base, base + 2, base + 3]]
        return self

    def triangle(self, *corners: tuple) -> "MeshBuilder":
        base = len(self.vertices)
        self.vertices += [[value / 16 for value in corner] for corner in corners]
        self.triangles += [[base, base + 1, base + 2]]
        return self

    def turned(self, quarter_turns: int) -> "MeshBuilder":
        turned = MeshBuilder()
        turned.triangles = [list(triangle) for triangle in self.triangles]
        for x, y, z in self.vertices:
            for _ in range(quarter_turns):
                x, z = 1 - z, x
            turned.vertices.append([round(x, 6), y, round(z, 6)])
        return turned

    def write(self, name: str) -> None:
        write_json(f"meshes/{name}.json", {
            "name": name,
            "vertices": self.vertices,
            "triangles": self.triangles,
            "cull_tags": [NEVER_CULLED] * len(self.triangles),
        })


TURNS_FROM_NORTH = {"norte": 0, "leste": 1, "sul": 2, "oeste": 3}


def write_directional(name: str, facing_north: MeshBuilder) -> None:
    for direction in DIRECTIONS:
        facing_north.turned(TURNS_FROM_NORTH[direction]).write(f"{name}_{direction}")


def write_axial(name: str, along_x: MeshBuilder) -> None:
    along_x.write(f"{name}_x")
    along_x.turned(1).write(f"{name}_z")


def write_meshes() -> None:
    MeshBuilder().box((0, 0, 0), (16, 8, 16)).write("laje")
    write_directional("escada", MeshBuilder().box((0, 0, 0), (16, 8, 16)).box((0, 8, 0), (16, 16, 8), ("bottom",)))
    slope = MeshBuilder()
    slope.quad((0, 0, 0), (16, 0, 0), (16, 0, 16), (0, 0, 16))
    slope.quad((0, 0, 0), (0, 16, 0), (16, 16, 0), (16, 0, 0))
    slope.quad((0, 0, 16), (16, 0, 16), (16, 16, 0), (0, 16, 0))
    slope.triangle((0, 0, 0), (0, 0, 16), (0, 16, 0)).triangle((16, 0, 0), (16, 16, 0), (16, 0, 16))
    write_directional("telhado", slope)
    ridge = MeshBuilder()
    ridge.quad((0, 0, 0), (16, 0, 0), (16, 0, 16), (0, 0, 16))
    ridge.quad((0, 0, 0), (0, 8, 8), (16, 8, 8), (16, 0, 0)).quad((0, 0, 16), (16, 0, 16), (16, 8, 8), (0, 8, 8))
    ridge.triangle((0, 0, 0), (0, 0, 16), (0, 8, 8)).triangle((16, 0, 0), (16, 8, 8), (16, 0, 16))
    write_axial("cumeeira", ridge)
    MeshBuilder().box((6, 0, 6), (10, 16, 10)).write("poste")
    MeshBuilder().box((4, 0, 4), (12, 16, 12)).write("pilar")
    rails = ("bottom", "east", "west")
    write_axial("cerca", MeshBuilder().box((6, 0, 6), (10, 16, 10), ("bottom",)).box((0, 11, 7), (16, 13, 9), rails).box((0, 5, 7), (16, 7, 9), rails))
    write_axial("muro", MeshBuilder().box((0, 0, 4), (16, 13, 12)))
    write_axial("portao", MeshBuilder().box((0, 2, 6), (2, 16, 10), ("bottom",)).box((14, 2, 6), (16, 16, 10), ("bottom",)).quad((2, 4, 8), (14, 4, 8), (14, 13, 8), (2, 13, 8)))
    write_directional("porta", MeshBuilder().box((0, 0, 0), (16, 16, 3)))
    write_axial("vidraca", MeshBuilder().box((0, 0, 7), (16, 16, 9)))
    MeshBuilder().box((0, 12, 0), (16, 16, 16)).box((6, 0, 6), (10, 12, 10), ("top",)).write("mesa")
    write_directional("cadeira", MeshBuilder().box((3, 0, 3), (13, 8, 13)).box((3, 8, 11), (13, 16, 13), ("bottom",)))
    MeshBuilder().box((0, 0, 0), (16, 9, 16)).write("cama_pes")
    write_directional("cama_cabeceira", MeshBuilder().box((0, 0, 0), (16, 9, 16)).box((2, 9, 2), (14, 11, 8), ("bottom",)))
    MeshBuilder().box((0, 0, 0), (16, 1, 16), ("bottom",)).write("tapete")
    MeshBuilder().box((5, 0, 5), (11, 7, 11)).quad((2, 6, 8), (14, 6, 8), (14, 16, 8), (2, 16, 8)).quad((8, 6, 2), (8, 6, 14), (8, 16, 14), (8, 16, 2)).write("vaso")
    write_axial("floreira", MeshBuilder().box((0, 0, 4), (16, 7, 12)).quad((0, 6, 6), (16, 6, 6), (16, 16, 6), (0, 16, 6)).quad((0, 6, 10), (16, 6, 10), (16, 16, 10), (0, 16, 10)))
    write_axial("varal", MeshBuilder().quad((0, 0, 8), (16, 0, 8), (16, 16, 8), (0, 16, 8)))
    MeshBuilder().box((2, 0, 2), (14, 16, 14)).write("barril")
    MeshBuilder().box((2, 0, 2), (14, 10, 14)).write("cesto")
    MeshBuilder().box((5, 0, 5), (11, 9, 11)).box((7, 9, 7), (9, 11, 9), ("bottom",)).write("lanterna")
    MeshBuilder().box((5, 3, 5), (11, 12, 11)).box((7, 12, 7), (9, 16, 9), ("bottom", "top")).write("lanterna_suspensa")
    MeshBuilder().box((6, 0, 5), (9, 9, 8), ("bottom",)).box((9, 0, 9), (12, 5, 12), ("bottom",)).write("velas")
    MeshBuilder().box((3, 2, 3), (13, 14, 13)).write("luminaria")
    MeshBuilder().box((6, 0, 6), (10, 8, 10), ("bottom", "top")).box((3, 8, 3), (13, 14, 13)).write("cogumelo_lampada")
    MeshBuilder().box((4, 0, 4), (12, 10, 12)).box((5, 10, 5), (11, 12, 11), ("bottom",)).write("pote")
    write_directional("escada_de_mao", MeshBuilder().quad((0, 0, 1), (16, 0, 1), (16, 16, 1), (0, 16, 1)))
    MeshBuilder().quad((0, 0.5, 0), (16, 0.5, 0), (16, 0.5, 16), (0, 0.5, 16)).write("rasteira")
    MeshBuilder().quad((0, 15.6, 0), (16, 15.6, 0), (16, 15.6, 16), (0, 15.6, 16)).write("nenufar")
    crops = MeshBuilder()
    for offset in (4, 12):
        crops.quad((0, 0, offset), (16, 0, offset), (16, 16, offset), (0, 16, offset))
        crops.quad((offset, 0, 0), (offset, 0, 16), (offset, 16, 16), (offset, 16, 0))
    crops.write("cultivo")
    MeshBuilder().box((3, 0, 3), (13, 5, 13)).write("ninho")
