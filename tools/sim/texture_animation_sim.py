import math
import struct

from shader_constants import REPOSITORY, SHADERS, expect, read_constant

CONSTANTS = SHADERS / "lib" / "constants.slang"
RUST = REPOSITORY / "crates" / "vox-vpack" / "src" / "texture_animation.rs"
FIELDS = ("LAYER_MASK", "FRAME_COUNT_SHIFT", "FRAME_COUNT_MASK", "DURATION_SHIFT", "DURATION_MASK", "PING_PONG_BIT", "BLEND_BIT")
UNITS_PER_SECOND = read_constant(CONSTANTS, "TEXTURE_ANIMATION_UNITS_PER_SECOND")
LAYER_MASK, COUNT_SHIFT, COUNT_MASK, DURATION_SHIFT, DURATION_MASK, PING_PONG, BLEND = (
    read_constant(CONSTANTS, f"TEXTURE_FACE_{field}") for field in FIELDS
)
SESSION_SECONDS = 6 * 3600


def float32(value):
    return struct.unpack("f", struct.pack("f", value))[0]


def pack(layer, frames, duration, ping_pong, blend):
    packed = layer | (frames - 1) << COUNT_SHIFT | duration << DURATION_SHIFT
    return packed | (PING_PONG if ping_pong else 0) | (BLEND if blend else 0)


def shader_frame(packed, seconds):
    base = packed & LAYER_MASK
    frames = (packed >> COUNT_SHIFT & COUNT_MASK) + 1
    duration = max(packed >> DURATION_SHIFT & DURATION_MASK, 1)
    cycle = max(2 * frames - 2, 1) if packed & PING_PONG else frames
    position = float32(float32(float32(seconds) * UNITS_PER_SECOND) / duration)
    position = float32(position - float32(cycle * math.floor(float32(position / cycle))))
    step = min(max(int(position), 0), cycle - 1)
    following = 0 if step + 1 == cycle else step + 1
    fold = lambda value: base + (value if value < frames else cycle - value)
    amount = min(max(position - step, 0.0), 1.0) if packed & BLEND else 0.0
    return fold(step), fold(following), amount


def check_constants():
    for field in FIELDS:
        name = f"TEXTURE_FACE_{field}"
        expect(read_constant(CONSTANTS, name) == read_constant(RUST, name), f"{name} igual no shader e no empacotador")
    unit = read_constant(RUST, "TEXTURE_ANIMATION_TIME_UNIT_MS")
    expect(UNITS_PER_SECOND * unit == 1000, "unidade de tempo igual no shader e no empacotador")
    spans = [LAYER_MASK, COUNT_MASK << COUNT_SHIFT, DURATION_MASK << DURATION_SHIFT, PING_PONG, BLEND]
    expect(sum(spans) == math.prod([2] * 31) - 1, "campos ocupam 31 bits sem sobreposicao")


def check_range():
    outside = 0
    for frames in (1, 2, 3, 8, 64):
        for duration in (1, 7, 10, 2047):
            for ping_pong in (False, True):
                packed = pack(100, frames, duration, ping_pong, True)
                for index in range(4000):
                    layer, following, amount = shader_frame(packed, index * SESSION_SECONDS / 3999)
                    outside += not (100 <= layer < 100 + frames and 100 <= following < 100 + frames and 0 <= amount <= 1)
    expect(outside == 0, "camada sempre dentro da folha em 6 horas de jogo")


def check_order():
    loop = [shader_frame(pack(5, 4, 10, False, False), 0.1 * step + 0.05)[0] - 5 for step in range(8)]
    bounce = [shader_frame(pack(5, 4, 10, True, False), 0.1 * step + 0.05)[0] - 5 for step in range(8)]
    expect(loop == [0, 1, 2, 3, 0, 1, 2, 3], "modo loop volta ao primeiro quadro")
    expect(bounce == [0, 1, 2, 3, 2, 1, 0, 1], "modo ping_pong nao repete as pontas")


def check_late_session_cadence():
    packed = pack(0, 8, 10, False, False)
    changes = []
    previous = None
    for frame in range(60 * 60):
        layer = shader_frame(packed, SESSION_SECONDS + frame / 60)[0]
        if previous is not None and layer != previous:
            changes.append(frame)
        previous = layer
    gaps = [after - before for before, after in zip(changes, changes[1:])]
    expect(5 <= min(gaps) and max(gaps) <= 7, f"cadencia de 100 ms continua regular apos 6 horas ({min(gaps)} a {max(gaps)} quadros de tela)")


def check_still_faces():
    expect(all(layer >> COUNT_SHIFT == 0 for layer in range(LAYER_MASK + 1)), "face parada continua sendo so o numero da camada")


if __name__ == "__main__":
    check_constants()
    check_range()
    check_order()
    check_late_session_cadence()
    check_still_faces()
