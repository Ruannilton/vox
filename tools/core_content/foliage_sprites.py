import math
import zlib

import numpy
from PIL import Image

import palette
from output import CORE_DIRECTORY

SPRITE_SIZE = 32
TEXTURE_SIZE = 16
GOLDEN_ANGLE = math.pi * (3 - math.sqrt(5))


class Sprite:
    def __init__(self, name: str) -> None:
        self.name = name
        self.random = numpy.random.default_rng(zlib.crc32(name.encode()))
        self.colors = numpy.zeros((SPRITE_SIZE, SPRITE_SIZE, 3), dtype=numpy.uint8)
        self.covered = numpy.zeros((SPRITE_SIZE, SPRITE_SIZE), dtype=bool)

    def put(self, column: int, row: int, color: str) -> None:
        if 0 <= column < SPRITE_SIZE and 0 <= row < SPRITE_SIZE:
            self.colors[row, column] = palette.rgb(color)
            self.covered[row, column] = True

    def between(self, low: float, high: float) -> float:
        return float(self.random.uniform(low, high))

    def leaf(self, column: float, row: float, angle: float, length: float, width: float, shades: list[str], tone: int) -> None:
        direction_x, direction_y = math.cos(angle), math.sin(angle)
        reach = math.ceil(length + width)
        for pixel_row in range(int(row) - reach, int(row) + reach + 1):
            for pixel_column in range(int(column) - reach, int(column) + reach + 1):
                offset_x, offset_y = pixel_column + 0.5 - column, pixel_row + 0.5 - row
                along = (offset_x * direction_x + offset_y * direction_y) / length
                across = offset_y * direction_x - offset_x * direction_y
                if not 0 <= along <= 1:
                    continue
                half_width = width * 0.5 * math.sin(math.pi * along ** 0.75)
                if abs(across) > max(half_width, 0.5):
                    continue
                lit_side = across * direction_x < 0 or (direction_x == 0 and across > 0)
                shade = tone + (1 if lit_side else 0)
                if abs(across) < 0.5 and along < 0.8 and width > 3:
                    shade = tone - 1
                if along > 0.82:
                    shade += 1
                self.put(pixel_column, pixel_row, shades[min(max(shade, 0), len(shades) - 1)])

    def blade(self, column: float, base_row: float, height: float, lean: float, width: float, shades: list[str], tip: str | None = None) -> None:
        steps = int(height * 2)
        for step in range(steps + 1):
            progress = step / steps
            center = column + lean * progress ** 1.8
            row = int(base_row - height * progress)
            half_width = max(width * 0.5 * (1 - progress ** 1.6), 0.45)
            for pixel_column in range(math.floor(center - half_width), math.ceil(center + half_width) + 1):
                offset = pixel_column + 0.5 - center
                if abs(offset) > half_width:
                    continue
                shade = min(int(progress * (len(shades) - 1) + 0.6), len(shades) - 1)
                if offset > 0 and shade > 0 and half_width > 0.8:
                    shade -= 1
                self.put(pixel_column, row, tip if tip and progress > 0.86 else shades[shade])

    def disc(self, column: float, row: float, radius: float, shades: list[str]) -> None:
        for pixel_row in range(int(row - radius) - 1, int(row + radius) + 2):
            for pixel_column in range(int(column - radius) - 1, int(column + radius) + 2):
                offset_x, offset_y = pixel_column + 0.5 - column, pixel_row + 0.5 - row
                distance = math.hypot(offset_x, offset_y)
                if distance <= radius:
                    light = (-offset_x * 0.5 - offset_y) / max(radius, 1) * 0.5 + 0.5
                    self.put(pixel_column, pixel_row, shades[min(int(light * len(shades)), len(shades) - 1)])

    def reduced(self) -> tuple[numpy.ndarray, numpy.ndarray]:
        step = SPRITE_SIZE // TEXTURE_SIZE
        colors = numpy.zeros((TEXTURE_SIZE, TEXTURE_SIZE, 3), dtype=numpy.float32)
        covered = numpy.zeros((TEXTURE_SIZE, TEXTURE_SIZE), dtype=bool)
        for row in range(TEXTURE_SIZE):
            for column in range(TEXTURE_SIZE):
                area = (slice(row * step, (row + 1) * step), slice(column * step, (column + 1) * step))
                candidates = self.colors[area][self.covered[area]]
                if len(candidates) * 2 < step * step:
                    continue
                choices, counts = numpy.unique(candidates, axis=0, return_counts=True)
                most_common = choices[counts == counts.max()]
                colors[row, column] = most_common[numpy.argmax(most_common.sum(axis=1))]
                covered[row, column] = True
        return colors, covered

    def image(self) -> Image.Image:
        colors, covered = self.reduced()
        filled = covered.copy()
        while not filled.all() and filled.any():
            total = numpy.zeros_like(colors)
            count = numpy.zeros(filled.shape, dtype=numpy.float32)
            for shift in ((0, 1), (0, -1), (1, 0), (-1, 0)):
                neighbor = numpy.roll(filled, shift, (0, 1))
                total += numpy.roll(colors, shift, (0, 1)) * neighbor[..., None]
                count += neighbor
            grown = ~filled & (count > 0)
            colors[grown] = total[grown] / count[grown][:, None]
            filled |= grown
        alpha = covered.astype(numpy.uint8)[..., None] * 255
        return Image.fromarray(numpy.concatenate([colors.astype(numpy.uint8), alpha], axis=2), "RGBA")

    def save(self, texture: str | None = None) -> None:
        path = CORE_DIRECTORY / "textures" / f"{texture or self.name}.png"
        path.parent.mkdir(parents=True, exist_ok=True)
        self.image().save(path)


def leaf_cluster(name: str, shades: list[str], accents: list[str] | None = None, accent_count: int = 0, leaf_length: float = 9.0, leaf_width: float = 6.0) -> Sprite:
    sprite = Sprite(name)
    center = SPRITE_SIZE / 2
    for column in range(7, SPRITE_SIZE - 7):
        for row in range(7, SPRITE_SIZE - 7):
            sprite.put(column, row, shades[0])
    rings = ((9.5, 20, 0), (7.5, 16, 1), (4.5, 11, 2), (1.2, 6, 2))
    for radius, count, tone in rings:
        for index in range(count):
            angle = index / count * math.tau + sprite.between(-0.25, 0.25)
            distance = radius + sprite.between(-1.2, 1.2)
            lit = tone + (1 if math.sin(angle) < -0.3 else 0)
            sprite.leaf(
                center + math.cos(angle) * distance * 0.8, center + math.sin(angle) * distance * 0.8,
                angle + sprite.between(-0.7, 0.7), leaf_length * sprite.between(0.8, 1.1), leaf_width, shades, min(lit, len(shades) - 2),
            )
    for index in range(accent_count):
        angle = index * GOLDEN_ANGLE
        distance = 2.5 + 8 * math.sqrt((index + 0.5) / accent_count)
        sprite.disc(center + math.cos(angle) * distance, center + math.sin(angle) * distance, 2.0, accents[1:])
    return sprite


def needle_cluster(name: str, shades: list[str]) -> Sprite:
    return leaf_cluster(name, shades, leaf_length=10.0, leaf_width=2.6)


def grass_tuft(name: str, shades: list[str], height: float, blades: int, width: float = 3.4, seeds: list[str] | None = None) -> Sprite:
    sprite = Sprite(name)
    for layer, (scale, tone) in enumerate(((1.0, 0), (0.78, 0), (0.55, 1))):
        for index in range(blades):
            column = (index + 0.5 + sprite.between(-0.4, 0.4)) / blades * (SPRITE_SIZE - 6) + 3
            lean = (column - SPRITE_SIZE / 2) * 0.28 + sprite.between(-3.5, 3.5)
            tall = height * scale * sprite.between(0.72, 1.0)
            sprite.blade(column, SPRITE_SIZE, tall, lean, width, shades[tone:], seeds[layer % len(seeds)] if seeds else None)
    return sprite


def leafy_bush(name: str, shades: list[str], accents: list[str] | None = None, accent_count: int = 0) -> Sprite:
    sprite = Sprite(name)
    center = SPRITE_SIZE / 2
    for row in range(12, SPRITE_SIZE):
        for column in range(8, SPRITE_SIZE - 8):
            sprite.put(column, row, shades[0])
    for radius, count, tone in ((13.0, 22, 0), (10.0, 20, 1), (6.5, 15, 1), (3.0, 9, 2)):
        for index in range(count):
            angle = math.pi + (index + 0.5) / count * math.pi + sprite.between(-0.12, 0.12)
            drop = sprite.between(0, 9) if index in (0, 1, count - 1, count - 2) else 0
            column = center + math.cos(angle) * radius * 0.9
            row = SPRITE_SIZE - 9 + math.sin(angle) * radius + drop
            sprite.leaf(column, row, angle + sprite.between(-0.8, 0.8), 7.5 * sprite.between(0.8, 1.1), 4.6, shades, min(tone + (1 if row < 16 else 0), len(shades) - 2))
    for index in range(18):
        sprite.leaf(sprite.between(5, 27), sprite.between(20, 27), sprite.between(-2.6, -0.5), 7.0, 4.4, shades, int(sprite.between(0, 2)))
    for index in range(accent_count):
        angle = math.pi + (index + 0.5) / accent_count * math.pi
        radius = 4 + (index * 5) % 9
        sprite.disc(center + math.cos(angle) * radius, SPRITE_SIZE - 8 + math.sin(angle) * radius + sprite.between(0, 4), 1.9, accents[1:])
    return sprite


def fern_frond(name: str, shades: list[str]) -> Sprite:
    sprite = Sprite(name)
    center = SPRITE_SIZE / 2
    for step in range(SPRITE_SIZE - 2):
        progress = step / (SPRITE_SIZE - 2)
        row = SPRITE_SIZE - step
        length = 13.0 * math.sin(math.pi * min(progress * 0.82 + 0.16, 1)) + 1
        if step % 3 == 0 and progress > 0.08:
            tone = min(int(progress * 3) + 1, len(shades) - 2)
            for side in (-1, 1):
                sprite.leaf(center, row, -math.pi / 2 + side * 1.15, length, 3.6, shades, tone)
        sprite.put(int(center), row - 1, shades[1])
    return sprite


def flower_atlas(name: str, head: str, petals: list[str], heart: str, greens: list[str]) -> Sprite:
    sprite = Sprite(name)
    for row in range(SPRITE_SIZE):
        sprite.put(8, row, greens[2])
        sprite.put(9, row, greens[1])
    for row, side in ((24, -1), (19, 1), (13, -1)):
        sprite.leaf(8, row, -math.pi / 2 + side * 1.0, 7.0, 4.0, greens, 2)
    center_x, center_y = 24.0, 8.0
    if head in ("daisy", "ball"):
        petal_count = 8 if head == "daisy" else 12
        for layer, (length, tone) in enumerate(((7.8, 1), (5.6, 2)) if head == "daisy" else ((7.8, 0), (6.4, 1), (4.2, 2))):
            for index in range(petal_count):
                angle = (index + layer * 0.5) / petal_count * math.tau
                sprite.leaf(center_x, center_y, angle, length, 4.4, petals, tone)
        if head == "daisy":
            sprite.disc(center_x, center_y, 2.4, [heart])
    else:
        for angle, tone in ((-2.25, 0), (-0.9, 0), (-1.95, 1), (-1.2, 1), (-1.57, 2)):
            sprite.leaf(center_x, 15.5, angle, 14.0, 7.0, petals, tone)
        if head == "bell":
            sprite.disc(center_x, 3.0, 1.6, [heart])
    for index in range(9):
        angle = index / 9 * math.tau
        sprite.leaf(24, 24, angle, 7.8, 4.0, greens, 1 + index % 2)
    return sprite


def spike_flowers(name: str, petals: list[str], greens: list[str], spikes: int = 5, blossom: float = 0.55) -> Sprite:
    sprite = Sprite(name)
    for index in range(9):
        column = 4 + index * 3
        sprite.blade(column, SPRITE_SIZE, sprite.between(8, 14), (column - 16) * 0.35, 3.2, greens)
    for index in range(spikes):
        column = (index + 0.5) / spikes * 22 + 5
        height = sprite.between(24, 31)
        lean = (column - 16) * 0.28
        sprite.blade(column, SPRITE_SIZE, height, lean, 1.2, greens[1:3])
        steps = int(height * blossom / 1.7)
        for step in range(steps):
            progress = 1 - blossom * step / steps
            center = column + lean * progress ** 1.8
            row = SPRITE_SIZE - height * progress + 1.5
            size = 1.1 + 1.3 * step / steps
            sprite.disc(center + (0.8 if step % 2 else -0.8), row, size, petals[1:] if step % 2 else petals[:-1])
    return sprite


def mushroom_atlas(name: str, cap: list[str], stem: list[str], spots: bool) -> Sprite:
    sprite = Sprite(name)
    for row in range(16):
        for column in range(SPRITE_SIZE):
            shade = 4 - row * 5 // 16
            if sprite.random.random() < 0.18:
                shade -= 1
            sprite.put(column, row, cap[min(max(shade, 0), 4)])
    for row in range(16, SPRITE_SIZE):
        for column in range(16):
            edge = math.hypot(column - 7.5, row - 23.5)
            shade = 4 if edge < 5 else 3
            sprite.put(column, row, cap[shade - (1 if sprite.random.random() < 0.15 else 0)])
        for column in range(16, SPRITE_SIZE):
            shade = 3 if (column * 7 + row // 5) % 3 else 2
            sprite.put(column, row, stem[shade - (1 if row > 28 else 0)])
    if spots:
        for column, row, radius in ((4, 20, 2.0), (11, 23, 2.4), (6, 28, 1.8), (5, 6, 1.9), (14, 8, 2.0), (22, 5, 1.9), (29, 8, 1.8)):
            sprite.disc(column, row, radius, stem[3:])
    return sprite


def crop_ears(name: str, stalks: list[str], grains: list[str], height: float, ripe: bool) -> Sprite:
    sprite = Sprite(name)
    for index in range(7):
        column = 3 + index * 4.3
        tall = height * sprite.between(0.85, 1.0)
        lean = sprite.between(-2, 2)
        sprite.blade(column, SPRITE_SIZE, tall, lean, 1.6, stalks)
        sprite.leaf(column, SPRITE_SIZE - tall * 0.35, -math.pi / 2 + (0.8 if index % 2 else -0.8), tall * 0.35, 2.6, stalks, 2)
        if ripe:
            for step in range(6):
                side = 1 if step % 2 else -1
                sprite.leaf(column + lean, SPRITE_SIZE - tall + step * 1.9 + 1, -math.pi / 2 + side * 0.6, 4.2, 2.6, grains, 2 + step % 2)
    return sprite


def sapling(name: str, shades: list[str], bark: list[str], conifer: bool = False, accents: list[str] | None = None) -> Sprite:
    sprite = Sprite(name)
    for row in range(14, SPRITE_SIZE):
        for column in range(14, 18):
            sprite.put(column, row, bark[2 if column < 16 else 1])
    if conifer:
        for tier in range(5):
            row, reach = 24 - tier * 5, 11 - tier * 2
            for index in range(7):
                angle = math.pi * (0.06 + 0.88 * index / 6)
                sprite.leaf(16, row, angle if index % 2 else math.pi - angle, reach * (0.7 + 0.3 * abs(math.cos(angle))), 3.6, shades, min(1 + tier // 2, len(shades) - 2))
        return sprite
    sprite.disc(16, 11, 6.0, shades[:3])
    for radius, count, tone in ((6.5, 13, 0), (4.5, 10, 1), (1.5, 6, 2)):
        for index in range(count):
            angle = index / count * math.tau + sprite.between(-0.2, 0.2)
            sprite.leaf(16 + math.cos(angle) * radius, 11 + math.sin(angle) * radius * 0.9, angle, 6.0, 4.4, shades, tone)
    if accents:
        for column, row in ((11, 9), (20, 8), (16, 14), (22, 14)):
            sprite.disc(column, row, 1.6, accents[1:])
    return sprite


def branches(name: str, shades: list[str], width: float = 3.0, spread: float = 0.55, tips: list[str] | None = None) -> Sprite:
    sprite = Sprite(name)

    def grow(column: float, row: float, angle: float, length: float, thickness: float, depth: int) -> None:
        end_column, end_row = column + math.cos(angle) * length, row + math.sin(angle) * length
        for step in range(int(length * 2) + 1):
            progress = step / (length * 2)
            sprite.disc(column + (end_column - column) * progress, row + (end_row - row) * progress, max(thickness / 2, 0.8), shades[min(3 - depth, 2):][:3])
        if depth == 0:
            if tips:
                sprite.disc(end_column, end_row, 1.6, tips[1:])
            return
        for side in (-1, 1):
            grow(end_column, end_row, angle + side * spread * sprite.between(0.7, 1.2), length * 0.74, thickness * 0.75, depth - 1)

    for column, angle in ((10, -1.95), (16, -1.5), (22, -1.15)):
        grow(column, SPRITE_SIZE, angle, 9.5, width, 3)
    return sprite


def climbing_strands(name: str, shades: list[str], accents: list[str] | None = None, strands: int = 4, leaf_length: float = 6.0, stem: list[str] | None = None) -> Sprite:
    sprite = Sprite(name)
    stem_shades = stem or shades
    for index in range(strands):
        center = (index + 0.5) / strands * (SPRITE_SIZE - 6) + 3
        for row in range(SPRITE_SIZE):
            column = int(center + math.sin(row / SPRITE_SIZE * math.tau + index * 1.7) * 1.6)
            sprite.put(column, row, stem_shades[1])
            sprite.put(column + 1, row, stem_shades[2])
        for step in range(8):
            row = step * 4 + index * 1.3 + 1
            column = center + math.sin(row / SPRITE_SIZE * math.tau + index * 1.7) * 1.6
            side = 1 if (step + index) % 2 else -1
            sprite.leaf(column, row, math.pi / 2 - side * 0.95, leaf_length * sprite.between(0.8, 1.1), 4.0, shades, 1 + step % 2)
            if accents and (step + index) % 3 == 0:
                sprite.disc(column + side * 2, row + 3, 1.9, accents[1:])
    return sprite


def canes(name: str, shades: list[str], leaves: list[str]) -> Sprite:
    sprite = Sprite(name)
    for index, column in enumerate((3, 10, 18, 26)):
        joint = (index * 5) % 12
        for row in range(SPRITE_SIZE):
            is_joint = (row + joint) % 16 < 2
            for offset in range(4):
                sprite.put(column + offset, row, shades[1] if is_joint else shades[(4, 3, 3, 2)[offset]])
        for row, side in ((6 + index * 3, 1), (20 + index * 2, -1)):
            sprite.leaf(column + 2, row, -math.pi / 2 + side * 0.9, 8.0, 3.4, leaves, 2)
    return sprite


def gourd_atlas(name: str, skin: list[str], greens: list[str]) -> Sprite:
    sprite = Sprite(name)
    for row in range(16):
        for column in range(SPRITE_SIZE):
            groove = (column % 8) < 2
            shade = 1 if groove else 3 if row < 10 else 2
            sprite.put(column, row, skin[shade + (1 if row < 3 and not groove else 0)])
    for row in range(16, SPRITE_SIZE):
        for column in range(16):
            angle = math.atan2(row - 23.5, column - 7.5)
            sprite.put(column, row, skin[2 if math.sin(angle * 6) < -0.4 else 4])
    sprite.disc(7.5, 23.5, 2.2, greens[:3])
    for index in range(9):
        sprite.leaf(24, 24, index / 9 * math.tau, 7.8, 4.4, greens, 1 + index % 2)
    return sprite


def leafy_rosette(name: str, shades: list[str], accents: list[str] | None = None) -> Sprite:
    sprite = Sprite(name)
    for radius, count, tone, length in ((4.0, 9, 0, 21.0), (3.0, 7, 1, 16.0), (1.0, 5, 2, 11.0)):
        for index in range(count):
            angle = -math.pi * (index + 0.5) / count
            sprite.leaf(16 + math.cos(angle) * radius, SPRITE_SIZE - 1, angle, length * (0.62 + 0.38 * abs(math.sin(angle))), 8.5, shades, tone)
    if accents:
        for column, row in ((7, 23), (12, 15), (18, 21), (24, 16), (26, 25)):
            sprite.disc(column, row, 2.1, accents[1:])
    return sprite


def root_tops(name: str, greens: list[str], height: int, roots: list[str] | None) -> Sprite:
    sprite = Sprite(name)
    for index, column in enumerate((5, 12, 20, 27)):
        for side in (-1, 0, 1):
            tip = height * (1.0 if side == 0 else 0.8)
            sprite.blade(column, SPRITE_SIZE - 1, tip, side * 4, 2.4, greens)
            for step in range(2, 6):
                row = SPRITE_SIZE - tip * step / 6
                sprite.leaf(column + side * step / 1.5, row, -math.pi / 2 + (1 if step % 2 else -1) * 1.0, 5.0, 2.8, greens, 1 + (step + index) % 2)
        if roots:
            sprite.disc(column, SPRITE_SIZE - 2, 3.0, roots[1:])
    return sprite
