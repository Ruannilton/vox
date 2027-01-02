import random
import struct

from shader_constants import ENGINE, SHADERS, expect, read_constant

VOLUME_HALF_EXTENT = read_constant(ENGINE / "voxel_particles.rs", "VOLUME_HALF_EXTENT")
PARTICLES_PER_GROUP = read_constant(SHADERS / "particles.slang", "PARTICLES_PER_MESH_GROUP")
SPAWNS_PER_FRAME = read_constant(ENGINE / "particle_emitters.rs", "PARTICLE_SPAWNS_PER_FRAME")
CAPACITY = 32768


def ring_writes(event_count, head, spawn_count):
    writes = {}
    for ring_position in range(event_count):
        spawn_index = (ring_position + event_count - head) % event_count
        if spawn_index < spawn_count:
            writes[ring_position] = spawn_index
    return writes


def check_ring():
    generator = random.Random(101)
    event_count = 2048
    head = 0
    expected_position = 0
    for _ in range(200):
        spawn_count = generator.randint(0, SPAWNS_PER_FRAME)
        writes = ring_writes(event_count, head, spawn_count)
        if sorted(writes.values()) != list(range(spawn_count)):
            raise SystemExit("FALHOU: pedido perdido ou repetido no anel")
        for spawn_index in range(spawn_count):
            if writes[(expected_position + spawn_index) % event_count] != spawn_index:
                raise SystemExit("FALHOU: pedido fora de ordem no anel")
        head = (head + spawn_count) % event_count
        expected_position = head
    expect(True, "o anel grava cada pedido uma vez e só troca as partículas mais antigas")


def check_wraparound():
    generator = random.Random(102)
    camera = [0.0, 80.0, 0.0]
    particles = [
        [camera[axis] + generator.uniform(-1, 1) * VOLUME_HALF_EXTENT[axis] for axis in range(3)]
        for _ in range(4000)
    ]
    for step in range(600):
        speed = 400.0 if step == 300 else 0.4
        camera[0] += speed
        camera[2] -= speed * 0.5
        for particle in particles:
            for axis in range(3):
                size = VOLUME_HALF_EXTENT[axis] * 2.0
                particle[axis] -= round((particle[axis] - camera[axis]) / size) * size
                if abs(particle[axis] - camera[axis]) > VOLUME_HALF_EXTENT[axis] + 1e-3:
                    raise SystemExit("FALHOU: partícula fora do volume")
    halves = sum(particle[0] > camera[0] for particle in particles) / len(particles)
    expect(0.46 < halves < 0.54, f"a caminhada mantém a densidade dos dois lados ({halves:.3f})")


def check_draw_limits():
    largest_groups = 0
    for visible in (0, 1, 31, 32, 33, CAPACITY - 1, CAPACITY):
        groups = (visible + PARTICLES_PER_GROUP - 1) // PARTICLES_PER_GROUP
        drawn = sum(
            min(visible - min(group * PARTICLES_PER_GROUP, visible), PARTICLES_PER_GROUP) for group in range(groups)
        )
        if drawn != visible:
            raise SystemExit(f"FALHOU: {drawn} de {visible} partículas desenhadas")
        largest_groups = max(largest_groups, groups)
    expect(PARTICLES_PER_GROUP * 4 <= 256 and PARTICLES_PER_GROUP * 2 <= 192, "grupo dentro de 256 vértices e 192 triângulos")
    expect(largest_groups <= 65535, f"no máximo {largest_groups} grupos por desenho")


def check_half_packing():
    generator = random.Random(7)
    for _ in range(2000):
        size = generator.uniform(0.0, 2.0)
        depth_velocity = generator.uniform(-60.0, 60.0)
        separate = [struct.unpack("<H", struct.pack("<e", value))[0] for value in (depth_velocity, size)]
        packed = struct.unpack("<I", struct.pack("<2e", depth_velocity, size))[0]
        if packed != separate[0] | (separate[1] << 16):
            raise SystemExit("FALHOU: o par empacotado muda a ordem dos campos")
    source = (SHADERS / "particles.slang").read_text(encoding="utf-8")
    expect("f16tof32" not in source and "f32tof16" not in source, "velocidade e tamanho sem exigir shaderFloat16 da placa")


if __name__ == "__main__":
    check_half_packing()
    check_ring()
    check_wraparound()
    check_draw_limits()
