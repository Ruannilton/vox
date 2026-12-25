import math


def mtth_to_probability(
    mean_interval_seconds: float,
    ticks_per_second: float,
    period_ticks: int,
    samples_per_chunk: int,
    domain_size: int,
) -> float:
    if (
        mean_interval_seconds <= 0.0
        or ticks_per_second <= 0.0
        or period_ticks <= 0
        or samples_per_chunk <= 0
        or domain_size <= 0
    ):
        return 0.0
    cycles = (mean_interval_seconds * ticks_per_second) / period_ticks
    expected_hits = cycles * (samples_per_chunk / domain_size)
    return max(0.0, min(1.0, 1.0 - math.exp(-1.0 / expected_hits)))


def rng_hash(world_seed: int, tick: int, x: int, y: int, z: int, salt: int) -> int:
    mask = (1 << 64) - 1
    state = (world_seed ^ ((tick * 0x9E3779B97F4A7C15) & mask)) & mask
    state ^= ((x & 0xFFFFFFFF) * 0xBF58476D1CE4E5B9) & mask
    state ^= ((y & 0xFFFFFFFF) * 0x94D049BB133111EB) & mask
    state ^= ((z & 0xFFFFFFFF) * 0xD6E8FEB86659FD93) & mask
    state ^= (salt * 0xA0761D6478BD642F) & mask
    state ^= state >> 30
    state = (state * 0xBF58476D1CE4E5B9) & mask
    state ^= state >> 27
    state = (state * 0x94D049BB133111EB) & mask
    return (state ^ (state >> 31)) & mask


def run_tests() -> None:
    prob_30s = mtth_to_probability(30.0, 60.0, 3, 3, 32768)
    prob_120s = mtth_to_probability(120.0, 60.0, 3, 3, 32768)
    assert prob_30s > prob_120s > 0.0

    trials = 10000
    expected_events = trials * (3 / 32768) * prob_30s
    assert expected_events > 0.0

    per_chunk_prob = mtth_to_probability(10.0, 60.0, 3, 1, 1)
    per_entity_10 = mtth_to_probability(10.0, 60.0, 3, 1, 10)
    assert per_entity_10 > per_chunk_prob

    total_chunks = 96
    budget = 32
    cursor = 0
    seen = set()
    for _ in range(3):
        for _ in range(budget):
            seen.add(cursor)
            cursor = (cursor + 1) % total_chunks
    assert len(seen) == total_chunks

    seed = 1337
    p = 0.05
    hits = 0
    for step in range(4000):
        u = ((rng_hash(seed, step, 1, 2, 3, 99) >> 40) / float(1 << 24))
        if u < p:
            hits += 1
    assert 130 <= hits <= 270

    print(f"chunk_ticker_sim: OK (hits={hits}/4000, prob_30s={prob_30s:.4f})")


if __name__ == "__main__":
    run_tests()
