import json
import sys
from collections import Counter
from pathlib import Path

MASK = 0xFFFFFFFFFFFFFFFF
MOBS_FOLDER = Path(__file__).resolve().parents[2] / "mods/core/mobs"
PICKS = 40_000
TOLERANCE = 0.15
SITES = (
    ("planície de dia", {"layer": "surface", "biome": "prado_florido", "soil": "grama", "day": 0.5, "water": 40}),
    ("planície à noite", {"layer": "surface", "biome": "prado_florido", "soil": "grama", "day": 0.9, "water": 40}),
    ("pântano na margem", {"layer": "surface", "biome": "pantano_dos_salgueiros", "soil": "lama_do_pantano", "day": 0.5, "water": 3}),
    ("água do pântano", {"layer": "water", "biome": "pantano_dos_salgueiros", "soil": "", "day": 0.5, "water": 0}),
    ("caverna", {"layer": "cave", "biome": "gruta_de_musgo", "soil": "moss_block", "day": 0.5, "water": 40}),
)


def hash_mix(first, second):
    state = first ^ (second * 0x9E3779B97F4A7C15 & MASK)
    state = (state ^ (state >> 30)) * 0xBF58476D1CE4E5B9 & MASK
    state = (state ^ (state >> 27)) * 0x94D049BB133111EB & MASK
    return state ^ (state >> 31)


def load_rules():
    rules = []
    for path in sorted(MOBS_FOLDER.glob("*.json")):
        document = json.loads(path.read_text(encoding="utf-8"))
        habitat = document.get("habitat", "land")
        for entry in document.get("spawn", []):
            layer = entry.get("layer", "water" if habitat == "water" else "surface")
            rules.append({**entry, "species": path.stem, "layer": layer})
    return rules


def is_inside_day_range(moment, window):
    first, last = window["from"], window["to"]
    return first <= moment < last if first <= last else moment >= first or moment < last


def accepts(rule, site):
    distance = rule.get("water_distance")
    return (
        rule["layer"] == site["layer"]
        and ("biomes" not in rule or site["biome"] in rule["biomes"])
        and ("soil" not in rule or site["soil"] in rule["soil"])
        and ("time_of_day" not in rule or is_inside_day_range(site["day"], rule["time_of_day"]))
        and (distance is None or distance.get("min", 0) <= site["water"] <= distance.get("max", 32))
    )


def choose(candidates, seed):
    roll = seed % sum(rule["weight"] for rule in candidates)
    for rule in candidates:
        if roll < rule["weight"]:
            return rule
        roll -= rule["weight"]
    return None


def main():
    rules = load_rules()
    is_valid = True
    for name, site in SITES:
        candidates = [rule for rule in rules if accepts(rule, site)]
        if not candidates:
            print(f"FALHA {name}: nenhuma espécie pode nascer")
            is_valid = False
            continue
        counts = Counter()
        for attempt in range(PICKS):
            step_seed = hash_mix(13388, attempt * 60)
            counts[choose(candidates, hash_mix(hash_mix(step_seed, 1), 1))["species"]] += 1
        total_weight = sum(rule["weight"] for rule in candidates)
        weights = Counter()
        for rule in candidates:
            weights[rule["species"]] += rule["weight"]
        errors = {
            species: abs(counts[species] / PICKS - weight / total_weight) / (weight / total_weight)
            for species, weight in weights.items()
        }
        is_close = max(errors.values()) <= TOLERANCE
        is_valid &= is_close
        shares = ", ".join(f"{species} {counts[species] / PICKS:.0%}" for species in weights)
        print(f"{'OK  ' if is_close else 'FALHA'} {name}: {shares}; maior desvio {max(errors.values()):.1%}")
    return 0 if is_valid else 1


if __name__ == "__main__":
    sys.exit(main())
