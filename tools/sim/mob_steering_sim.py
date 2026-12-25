import math


def context_flee_direction(pos, threat, blocked_dirs):
    dx = pos[0] - threat[0]
    dz = pos[1] - threat[1]
    dist = math.hypot(dx, dz)
    if dist < 1e-6:
        away = (1.0, 0.0)
    else:
        away = (dx / dist, dz / dist)

    best_score = -1e9
    best_dir = away
    samples = 12
    for index in range(samples):
        angle = (math.tau * index) / samples
        cand = (math.cos(angle), math.sin(angle))
        interest = cand[0] * away[0] + cand[1] * away[1]
        danger = 0.0
        for bx, bz in blocked_dirs:
            dot = cand[0] * bx + cand[1] * bz
            if dot > 0.7:
                danger = max(danger, 2.0 * dot)
        score = interest - danger
        if score > best_score:
            best_score = score
            best_dir = cand
    return best_dir


def run_tests() -> None:
    open_dir = context_flee_direction((0.0, 0.0), (-5.0, 0.0), [])
    assert open_dir[0] > 0.9

    blocked_east = context_flee_direction((0.0, 0.0), (-5.0, 0.0), [(1.0, 0.0)])
    assert blocked_east[0] < 0.7
    assert abs(blocked_east[1]) > 0.5

    print(f"mob_steering_sim: OK (open={open_dir}, deflected={blocked_east})")


if __name__ == "__main__":
    run_tests()
