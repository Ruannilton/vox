import math
import zlib

import numpy
from PIL import Image

import palette
from output import CORE_DIRECTORY

SIZE = 16
TRANSPARENT = (0, 0, 0, 0)


class Canvas:
    def __init__(self, name: str) -> None:
        self.name = name
        self.random = numpy.random.default_rng(zlib.crc32(name.encode()))
        self.pixels = numpy.zeros((SIZE, SIZE, 4), dtype=numpy.uint8)

    def put(self, column: int, row: int, color: str) -> None:
        if 0 <= column < SIZE and 0 <= row < SIZE:
            self.pixels[row, column] = (*palette.rgb(color), 255)

    def clear(self, column: int, row: int) -> None:
        if 0 <= column < SIZE and 0 <= row < SIZE:
            self.pixels[row, column] = TRANSPARENT

    def rectangle(self, left: int, top: int, right: int, bottom: int, color: str) -> None:
        for row in range(top, bottom + 1):
            for column in range(left, right + 1):
                self.put(column, row, color)

    def chance(self, probability: float) -> bool:
        return self.random.random() < probability

    def integer(self, low: int, high: int) -> int:
        return int(self.random.integers(low, high + 1))

    def pick(self, colors: list[str]) -> str:
        return colors[self.integer(0, len(colors) - 1)]

    def save(self) -> None:
        save_pixels(self.name, self.pixels)


class Sheet:
    def __init__(self, name: str, frames: list[Canvas], columns: int) -> None:
        self.name = name
        self.columns = columns
        self.rows = len(frames) // columns
        self.pixels = numpy.concatenate([
            numpy.concatenate([frame.pixels for frame in frames[first:first + columns]], axis=1)
            for first in range(0, len(frames), columns)
        ])

    def save(self) -> None:
        save_pixels(self.name, self.pixels)

    def reference(self, frame_ms: int, **fields) -> dict:
        return {"sheet": self.name, "columns": self.columns, "rows": self.rows, "frame_ms": frame_ms, **fields}


def save_pixels(name: str, pixels: numpy.ndarray) -> None:
    path = CORE_DIRECTORY / "textures" / f"{name}.png"
    path.parent.mkdir(parents=True, exist_ok=True)
    Image.fromarray(pixels, "RGBA").save(path)


def tileable_noise(canvas: Canvas, cell: int) -> numpy.ndarray:
    count = SIZE // cell
    lattice = canvas.random.random((count, count))
    values = numpy.zeros((SIZE, SIZE))
    for row in range(SIZE):
        for column in range(SIZE):
            y, x = row / cell, column / cell
            y0, x0 = int(y) % count, int(x) % count
            y1, x1 = (y0 + 1) % count, (x0 + 1) % count
            fy, fx = y % 1.0, x % 1.0
            fy, fx = fy * fy * (3 - 2 * fy), fx * fx * (3 - 2 * fx)
            top = lattice[y0, x0] * (1 - fx) + lattice[y0, x1] * fx
            bottom = lattice[y1, x0] * (1 - fx) + lattice[y1, x1] * fx
            values[row, column] = top * (1 - fy) + bottom * fy
    return values


def grainy(name: str, shades: list[str], contrast: float = 1.0) -> Canvas:
    canvas = Canvas(name)
    values = tileable_noise(canvas, 4) * 0.5 + canvas.random.random((SIZE, SIZE)) * 0.5
    values = (values - 0.5) * contrast + 0.5
    for row in range(SIZE):
        for column in range(SIZE):
            index = int(numpy.clip(values[row, column], 0, 0.999) * len(shades))
            canvas.put(column, row, shades[index])
    return canvas


def flames(background: Canvas, name: str, columns: range, floor: int, tallest: int, frame_count: int, shades: list[str]) -> list[Canvas]:
    tongues = [(background.integer(1, 2), background.random.random(), background.integer(2, 3), background.random.random()) for _ in columns]
    frames = []
    for frame in range(frame_count):
        canvas = Canvas(name)
        canvas.pixels = background.pixels.copy()
        moment = frame / frame_count
        for index, column in enumerate(columns):
            slow, slow_phase, fast, fast_phase = tongues[index]
            arch = 1.0 - abs(2 * index / (len(columns) - 1) - 1) ** 2 * 0.55
            sway = 0.3 * math.sin(2 * math.pi * (slow * moment + slow_phase)) + 0.18 * math.sin(2 * math.pi * (fast * moment + fast_phase))
            height = min(tallest, max(2, round(tallest * arch * (0.68 + sway))))
            for level in range(height):
                heat = 1.0 - level / height
                canvas.put(column, floor - level, shades[min(int(heat * len(shades)), len(shades) - 1)])
        frames.append(canvas)
    return frames


def planks(name: str, shades: list[str]) -> Canvas:
    canvas = Canvas(name)
    for board in range(4):
        top = board * 4
        tone = canvas.integer(2, 3)
        joint = (board * 7 + canvas.integer(0, 3)) % SIZE
        for row in range(top, top + 4):
            streak = 0
            for column in range(SIZE):
                if streak <= 0:
                    streak = canvas.integer(2, 6)
                    shade = tone + canvas.integer(-1, 0) + (1 if row == top else 0)
                streak -= 1
                canvas.put(column, row, shades[min(max(shade, 1), 4)])
        for column in range(SIZE):
            canvas.put(column, top + 3, shades[1])
        for row in range(top, top + 3):
            canvas.put(joint, row, shades[1])
        canvas.put((joint + 1) % SIZE, top + 1, shades[0])
        canvas.put((joint - 1) % SIZE, top + 1, shades[0])
    return canvas


def bark(name: str, shades: list[str], groove: float = 0.45) -> Canvas:
    canvas = Canvas(name)
    for column in range(SIZE):
        shade = 1 if canvas.chance(groove) else canvas.integer(2, 3)
        for row in range(SIZE):
            if canvas.chance(0.22):
                shade = min(max(shade + canvas.integer(-1, 1), 0), 4)
            canvas.put(column, row, shades[shade])
    return canvas


def log_top(name: str, bark_shades: list[str], wood_shades: list[str]) -> Canvas:
    canvas = Canvas(name)
    for row in range(SIZE):
        for column in range(SIZE):
            distance = max(abs(column - 7.5), abs(row - 7.5)) * 0.55 + ((column - 7.5) ** 2 + (row - 7.5) ** 2) ** 0.5 * 0.45
            if min(column, row, SIZE - 1 - column, SIZE - 1 - row) == 0:
                canvas.put(column, row, bark_shades[canvas.integer(1, 3)])
            else:
                canvas.put(column, row, wood_shades[3 if int(distance) % 2 else 2] if not canvas.chance(0.12) else wood_shades[1])
    return canvas


def leaves(name: str, shades: list[str], accents: list[str] | None = None, accent_count: int = 0, holes: float = 0.16) -> Canvas:
    canvas = Canvas(name)
    noise = tileable_noise(canvas, 4)
    for row in range(SIZE):
        for column in range(SIZE):
            value = noise[row, column] * 0.6 + canvas.random.random() * 0.4
            if canvas.random.random() < holes and value < 0.55:
                continue
            canvas.put(column, row, shades[min(int(value * 5), 4)])
    for _ in range(26):
        column, row = canvas.integer(0, 14), canvas.integer(0, 14)
        canvas.put(column, row, shades[4])
        canvas.put(column + 1, row + 1, shades[1])
    for _ in range(accent_count):
        column, row = canvas.integer(1, 13), canvas.integer(1, 13)
        for offset_x, offset_y, shade in ((0, 0, -1), (1, 0, -2), (0, 1, -2), (1, 1, 0)):
            canvas.put(column + offset_x, row + offset_y, accents[shade])
    return canvas


def bricks(name: str, shades: list[str], mortar: str, course: int = 4, width: int = 8) -> Canvas:
    canvas = Canvas(name)
    for row in range(SIZE):
        course_index = row // course
        offset = (width // 2) * (course_index % 2)
        for column in range(SIZE):
            brick_index = ((column + offset) % SIZE) // width
            tone = (zlib.crc32(f"{name}{course_index}{brick_index}".encode()) % 3) + 1
            if row % course == course - 1 or (column + offset) % width == width - 1:
                canvas.put(column, row, mortar)
            else:
                lift = 1 if row % course == 0 else 0
                canvas.put(column, row, shades[min(tone + lift - (1 if canvas.chance(0.15) else 0), 4)])
    return canvas


def rubble(name: str, shades: list[str], moss: list[str] | None = None, stones: int = 9) -> Canvas:
    canvas = Canvas(name)
    centers = [(canvas.random.random() * SIZE, canvas.random.random() * SIZE, canvas.integer(2, 3)) for _ in range(stones)]
    noise = tileable_noise(canvas, 8)
    for row in range(SIZE):
        for column in range(SIZE):
            distances = []
            for center_x, center_y, tone in centers:
                delta_x = abs(column - center_x)
                delta_y = abs(row - center_y)
                delta_x, delta_y = min(delta_x, SIZE - delta_x), min(delta_y, SIZE - delta_y)
                distances.append((delta_x * delta_x + delta_y * delta_y, tone))
            distances.sort()
            gap = distances[1][0] ** 0.5 - distances[0][0] ** 0.5
            if moss and noise[row, column] > 0.56 and not canvas.chance(0.2):
                canvas.put(column, row, moss[canvas.integer(1, 3)])
            elif gap < 0.9:
                canvas.put(column, row, shades[0])
            else:
                canvas.put(column, row, shades[min(distances[0][1] + (1 if gap > 3.2 else 0), 4)])
    return canvas


def thatch(name: str, shades: list[str]) -> Canvas:
    canvas = Canvas(name)
    for column in range(SIZE):
        for row in range(SIZE):
            layer = (row + (column % 3)) % 8
            shade = 1 if layer == 7 else canvas.integer(2, 3) + (1 if layer < 2 else 0)
            canvas.put(column, row, shades[min(shade, 4)])
        if canvas.chance(0.4):
            canvas.put(column, canvas.integer(0, 15), shades[0])
    return canvas


def roof_tiles(name: str, shades: list[str]) -> Canvas:
    canvas = Canvas(name)
    for row in range(SIZE):
        band = row // 4
        for column in range(SIZE):
            local = (column + (band % 2) * 2) % 4
            depth = row % 4
            if depth == 3 or (depth == 2 and local in (0, 3)):
                shade = 0
            else:
                shade = 3 if depth == 0 else 2
                shade += 1 if local == 1 and depth < 2 else 0
            canvas.put(column, row, shades[max(shade - (1 if canvas.chance(0.12) else 0), 0)])
    return canvas


def bordered(name: str, shades: list[str], border: str, highlight: str | None = None) -> Canvas:
    canvas = grainy(name, shades, 0.7)
    for index in range(SIZE):
        for column, row in ((index, 0), (index, 15), (0, index), (15, index)):
            canvas.put(column, row, border)
        if highlight:
            canvas.put(index, 1, highlight)
    return canvas


def overlay_beams(name: str, base: list[str], beam: list[str], diagonal: bool, cross: bool) -> Canvas:
    canvas = grainy(name, base, 0.6)
    for index in range(SIZE):
        for thickness in range(2):
            canvas.put(index, thickness, beam[2 + thickness % 2])
            canvas.put(index, 15 - thickness, beam[1 + thickness])
            canvas.put(thickness, index, beam[2])
            canvas.put(15 - thickness, index, beam[1])
        if diagonal:
            canvas.put(index, index, beam[2])
            canvas.put(index + 1, index, beam[1])
        if cross:
            canvas.put(15 - index, index, beam[2])
            canvas.put(14 - index, index, beam[3])
    return canvas


def window(name: str, frame: list[str], glow: bool) -> Canvas:
    canvas = Canvas(name)
    for row in range(SIZE):
        for column in range(SIZE):
            glint = (column + row) % 7 < 2
            if glow:
                canvas.put(column, row, palette.GOLDS[4 if glint else 3])
            elif glint and row % 8 in (3, 4):
                canvas.put(column, row, "#DCE8EE")
    for index in range(SIZE):
        for thickness in range(2):
            for column, row in ((index, thickness), (index, 15 - thickness), (thickness, index), (15 - thickness, index)):
                canvas.put(column, row, frame[2 + (thickness ^ 1)])
        canvas.put(7, index, frame[2])
        canvas.put(8, index, frame[1])
        canvas.put(index, 7, frame[2])
    return canvas


def cloth(name: str, shades: list[str], accent: list[str]) -> Canvas:
    canvas = Canvas(name)
    for row in range(SIZE):
        for column in range(SIZE):
            canvas.put(column, row, shades[2 + ((column + row) % 2)])
            ring = min(column, row, 15 - column, 15 - row)
            if ring in (1, 4):
                canvas.put(column, row, accent[2 + ((column + row) % 2)])
            if abs(column - 7.5) + abs(row - 7.5) in (2, 3):
                canvas.put(column, row, accent[3])
    return canvas


def with_moss(canvas: Canvas, moss: list[str], from_top: bool, amount: int) -> Canvas:
    for column in range(SIZE):
        depth = max(canvas.integer(amount - 2, amount + 2), 0)
        for step in range(depth):
            canvas.put(column, step if from_top else 15 - step, moss[canvas.integer(1, 4)])
    return canvas


def stem(canvas: Canvas, column: int, top: int, shades: list[str], sway: int = 0) -> None:
    height = 16 - top
    for step in range(height):
        shift = round(sway * (step / max(height - 1, 1)) ** 2)
        canvas.put(column + shift, 15 - step, shades[1 + (step % 3 == 0)])


def leaf_pair(canvas: Canvas, column: int, row: int, length: int, shades: list[str]) -> None:
    for step in range(1, length + 1):
        rise = step // 2
        canvas.put(column - step, row - rise, shades[2 + step % 2])
        canvas.put(column + step, row - rise, shades[2 + (step + 1) % 2])


def bloom(canvas: Canvas, column: int, row: int, shape: str, shades: list[str], heart: str) -> None:
    shapes = {
        "daisy": [(0, -2, 4), (-2, 0, 3), (2, 0, 3), (0, 2, 2), (-1, -1, 4), (1, -1, 3), (-1, 1, 2), (1, 1, 2), (0, -1, 3), (-1, 0, 3), (1, 0, 3), (0, 1, 2)],
        "cup": [(-2, -2, 3), (0, -2, 4), (2, -2, 3), (-2, -1, 3), (-1, -1, 4), (0, -1, 3), (1, -1, 3), (2, -1, 2), (-1, 0, 2), (0, 0, 2), (1, 0, 2), (0, 1, 1)],
        "bell": [(-1, 0, 3), (0, 0, 4), (1, 0, 3), (-1, 1, 3), (0, 1, 3), (1, 1, 2), (-2, 2, 4), (0, 2, 2), (2, 2, 4)],
        "ball": [(0, -2, 4), (-1, -2, 3), (1, -2, 3), (-2, -1, 3), (-1, -1, 4), (0, -1, 3), (1, -1, 3), (2, -1, 2), (-2, 0, 2), (-1, 0, 3), (0, 0, 2), (1, 0, 3), (2, 0, 1), (-1, 1, 2), (0, 1, 1), (1, 1, 1)],
        "dot": [(0, 0, 4), (1, 0, 3), (0, 1, 2), (1, 1, 2)],
    }
    for offset_x, offset_y, shade in shapes[shape]:
        canvas.put(column + offset_x, row + offset_y, shades[shade])
    if shape in ("daisy", "ball"):
        canvas.put(column, row, heart)


def flower(name: str, shape: str, petals: list[str], heart: str, greens: list[str], heads: list[tuple[int, int]]) -> Canvas:
    canvas = Canvas(name)
    for column, row in heads:
        stem(canvas, column, row + 2, greens)
        leaf_pair(canvas, column, min(row + 8, 14), 2, greens)
    for column, row in heads:
        bloom(canvas, column, row, shape, petals, heart)
    return canvas


def spikes(name: str, petals: list[str], greens: list[str], columns: list[tuple[int, int]], length: int) -> Canvas:
    canvas = Canvas(name)
    for column, top in columns:
        stem(canvas, column, top, greens)
        leaf_pair(canvas, column, 14, 3, greens)
        for step in range(length):
            shade = petals[canvas.integer(1, 4)]
            canvas.put(column, top + step, shade)
            if step % 2 == 0 and step > 0:
                canvas.put(column - 1, top + step, petals[canvas.integer(2, 3)])
                canvas.put(column + 1, top + step, petals[canvas.integer(1, 3)])
    return canvas


def tuft(name: str, shades: list[str], height: int, blades: int, tips: list[str] | None = None) -> Canvas:
    canvas = Canvas(name)
    for blade in range(blades):
        column = round((blade + 0.5) * SIZE / blades)
        blade_height = canvas.integer(max(height - 4, 2), height)
        sway = canvas.integer(-3, 3)
        for step in range(blade_height):
            shift = round(sway * (step / blade_height) ** 2)
            shade = min(1 + step * 4 // blade_height, 4)
            canvas.put(column + shift, 15 - step, shades[shade])
        if tips:
            canvas.put(column + sway, 16 - blade_height, canvas.pick(tips))
            canvas.put(column + sway, 15 - blade_height, canvas.pick(tips))
    return canvas


def shrub(name: str, greens: list[str], accents: list[str] | None, accent_count: int, height: int = 13) -> Canvas:
    canvas = Canvas(name)
    top = SIZE - height
    for row in range(top, SIZE):
        spread = 7.6 * (1 - ((row - (top + height * 0.6)) / (height * 0.72)) ** 2) ** 0.5 if abs(row - (top + height * 0.6)) < height * 0.72 else 2
        for column in range(SIZE):
            if abs(column - 7.5) <= spread and not canvas.chance(0.14):
                shade = canvas.integer(0, 2) + (2 if row < top + height * 0.4 else 1 if column < 8 else 0)
                canvas.put(column, row, greens[min(shade, 4)])
    for _ in range(accent_count):
        column, row = canvas.integer(2, 12), canvas.integer(top + 1, 13)
        bloom(canvas, column, row, "dot", accents, accents[4])
    return canvas


def mushroom(name: str, cap: list[str], stalk: list[str], heads: list[tuple[int, int, int]], spotted: bool) -> Canvas:
    canvas = Canvas(name)
    for column, top, radius in heads:
        for row in range(top + 1, SIZE):
            canvas.put(column, row, stalk[3])
            canvas.put(column + 1, row, stalk[1])
        for layer in range(radius):
            reach = min(layer + max(radius - 2, 1), radius)
            for offset in range(-reach, reach + 2):
                shade = 4 if layer == 0 else 3 if offset < 0 else 2
                canvas.put(column + offset, top - radius + 2 + layer, cap[shade])
        for offset in range(-radius + 1, radius + 1):
            canvas.put(column + offset, top + 2, cap[1])
        if spotted:
            canvas.put(column - 1, top - radius + 3, "#F8F0DA")
            canvas.put(column + 2, top - radius + 4, "#F8F0DA")
    return canvas


def crop_rows(name: str, greens: list[str], height: int, fruit: list[str] | None, fruit_shape: str = "dot") -> Canvas:
    canvas = Canvas(name)
    for column in (3, 8, 13):
        top = 16 - max(height - canvas.integer(0, 1), 1)
        stem(canvas, column, top, greens)
        for row in range(top + 1, 15, 3):
            leaf_pair(canvas, column, row, min(2, height // 3 + 1), greens)
        if fruit:
            bloom(canvas, column, max(top, 3) if fruit_shape == "ear" else 13, "dot" if fruit_shape == "ear" else fruit_shape, fruit, fruit[4])
            if fruit_shape == "ear":
                for row in range(top, top + 5):
                    canvas.put(column, row, fruit[2 + row % 3])
                    canvas.put(column + (1 if row % 2 else -1), row, fruit[3])
    return canvas


def sapling(name: str, greens: list[str], trunk: list[str], accents: list[str] | None = None) -> Canvas:
    canvas = Canvas(name)
    for row in range(8, SIZE):
        canvas.put(7, row, trunk[2])
        canvas.put(8, row, trunk[1])
    for row in range(2, 11):
        spread = [1, 2, 4, 5, 5, 4, 5, 3, 2][row - 2]
        for column in range(8 - spread, 8 + spread):
            if not canvas.chance(0.18):
                canvas.put(column, row, greens[canvas.integer(1, 4)])
    if accents:
        for _ in range(4):
            canvas.put(canvas.integer(4, 11), canvas.integer(3, 9), accents[3])
    return canvas


def hanging(name: str, shades: list[str], accents: list[str] | None = None) -> Canvas:
    canvas = Canvas(name)
    for column in range(1, SIZE, 2):
        length = canvas.integer(8, 16)
        for row in range(length):
            canvas.put(column + (1 if row % 5 == 3 else 0), row, shades[canvas.integer(1, 4)])
            if row % 4 == 1:
                canvas.put(column - 1, row, shades[2])
        if accents:
            canvas.put(column, length - 1, accents[3])
            canvas.put(column, max(length - 4, 0), accents[4])
    return canvas


def flat_patch(name: str, shades: list[str], density: float, accents: list[str] | None = None, accent_count: int = 0) -> Canvas:
    canvas = Canvas(name)
    noise = tileable_noise(canvas, 4)
    for row in range(SIZE):
        for column in range(SIZE):
            if noise[row, column] * 0.6 + canvas.random.random() * 0.4 < density:
                canvas.put(column, row, shades[canvas.integer(1, 4)])
    for _ in range(accent_count):
        bloom(canvas, canvas.integer(2, 12), canvas.integer(2, 12), "dot", accents, accents[4])
    return canvas


def lily_pad(name: str, with_flower: bool) -> Canvas:
    canvas = Canvas(name)
    greens = palette.FRESH_GREENS
    for row in range(SIZE):
        for column in range(SIZE):
            distance = ((column - 7.5) ** 2 + (row - 7.5) ** 2) ** 0.5
            if distance > 7.3 or (row < 8 and abs(column - 7.5) < (8 - row) * 0.35):
                continue
            canvas.put(column, row, greens[1] if distance > 6.4 else greens[3] if (column + row) % 5 == 0 else greens[2])
    if with_flower:
        bloom(canvas, 8, 9, "daisy", palette.BLOSSOMS, palette.GOLDS[3])
    return canvas


def particle_dot(name: str, color: str) -> Canvas:
    canvas = Canvas(name)
    for row in range(5, 11):
        for column in range(5, 11):
            if abs(column - 7.5) + abs(row - 7.5) < 4:
                canvas.put(column, row, color)
    return canvas
