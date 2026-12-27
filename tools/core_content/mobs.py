import palette
from flora_names import *
from output import read_json, write_json
from rigs import Rig, biped, bird, fish, insect, quadruped, shelled

NIGHT_SLEEP = (0.85, 0.22)
DAY_SLEEP = (0.3, 0.72)
DAY_HOURS = {"from": 0.24, "to": 0.76}
NIGHT_HOURS = {"from": 0.76, "to": 0.24}
FEARS_PLAYER, FEARS_MOBS = 1, 2
HOVERS, PERCHES = 2, 4
SETTLEMENT_FLOORS = ["trilha_batida", "tabuas_betula"]
DUNGEON_FLOORS = ["pedra_musgosa", "tijolo_ardosia", "tijolo_creme", "tronco_mae"]


def colors(coat: str, belly: str, face: str, limb: str, **more: str) -> dict[str, str]:
    return {"coat": coat, "belly": belly, "face": face, "limb": limb, **more}


def animation_map(moving: str = "walk", fast: str = "run") -> dict[str, str]:
    return {
        "idle": "idle", "walk": moving, "wander": moving, "graze": "graze", "flee": fast, "run": fast,
        "attack": "attack", "swim": moving, "drink": "graze", "sleep": "sleep", "death": "death",
    }


def needs(sleep: tuple[float, float], thirst: bool = True) -> dict:
    return {
        "thirst": 0.0, "sleepiness": 0.1, "thirst_per_second": 0.002, "sleepiness_per_second": 0.0008,
        "drink_seconds": 3.0, "water_search_radius": 16.0, "sleep_start_day_fraction": sleep[0], "sleep_end_day_fraction": sleep[1],
        "needs_flags": 3 if thirst else 2,
    }


def grazing(replacement: str = "core:terra") -> dict:
    return {
        "edible_block_tag_hashes": ["edible_grass"], "edible_block_tag_count": 1, "search_radius": 10, "hunger_decay_per_second": 0.0018,
        "graze_duration_seconds": 3.0, "satiety_gain": 0.5, "grazed_replacement_block_id": replacement, "hysteresis_bonus": 0.25,
    }


def fear(flags: int, tags: list[str], trigger: float, safe: float) -> dict:
    content = {"trigger_distance": trigger, "safe_distance": safe, "fear_flags": flags}
    if tags:
        content |= {"fear_mob_tag_hashes": tags, "fear_mob_tag_count": len(tags)}
    return content


def predation(tags: list[str], speed: float, reach: float, damage: float) -> dict:
    return {
        "prey_mob_tag_hashes": tags, "prey_mob_tag_count": len(tags), "hunt_speed": speed, "attack_reach": reach, "attack_damage": damage,
        "attack_interval_seconds": 0.9, "satiety_gain": 0.8, "give_up_seconds": 5.0,
    }


def herd(radius: float, cohesion: float, companion: str | None = None) -> dict:
    content = {"herd_radius": radius, "cohesion": cohesion, "alert_radius": radius * 0.8, "alert_max_hops": 2}
    return content | ({"companion_mob_tag_hash": companion} if companion else {})


WALKABLE_GROUND = ["#soil", "#sand", "snow", "ice"]


def spawn(biomes: list[str], group: tuple[int, int], weight: int, maximum: int, **rules) -> dict:
    return {"biomes": biomes, "group": {"min": group[0], "max": group[1]}, "weight": weight, "max_per_area": maximum, "area_radius": 96, **rules}


def grounded(rule: dict) -> dict:
    return rule if "soil" in rule or rule.get("layer") == "water" else {"soil": WALKABLE_GROUND, **rule}


def resident(soil: list[str], group: tuple[int, int], weight: int, maximum: int, **rules) -> dict:
    return {"soil": soil, "group": {"min": group[0], "max": group[1]}, "weight": weight, "max_per_area": maximum, "area_radius": 64, **rules}


def write_species(rig: Rig, tags: list[str], extents: tuple[float, float], components: dict, spawns: list[dict], color: str, animations: dict | None = None, minutes: tuple[float, float] = (15, 150), litter: tuple[int, int] | None = (1, 2), area_limit: int = 8, **fields) -> None:
    half_extents = [extents[0], extents[1], extents[0]]
    for component in components.values():
        if "half_extents" in component:
            component["half_extents"] = half_extents
    clips = {clip["name"] for clip in rig.animations}
    animations = {action: clip for action, clip in (animations or animation_map()).items() if clip in clips}
    content = {
        "name": rig.name, "rig": f"core:{rig.name}", "tags": tags, "half_extents": half_extents, "base_color_hex": color,
        "hunger_decay_per_second": 0.0016, "animation_map": animations,
        "lifecycle": {"baby_scale": 0.5, "adult_after_seconds": minutes[0] * 60, "max_age_seconds": minutes[1] * 60},
        "spawn": [grounded(rule) for rule in spawns] if "vox:mob_ground_locomotion" in components else spawns, "components": components, **fields,
    }
    if litter:
        content["reproduction"] = {
            "min_satiety": 0.6, "partner_radius": 12, "cooldown_seconds": 1200, "litter": {"min": litter[0], "max": litter[1]},
            "max_per_area": area_limit, "area_radius": 64,
        }
    rig.write()
    write_json(f"mobs/{rig.name}.json", content)


def walker(walk: float, run: float, vision: float = 14.0, step: int = 1, drop: int = 3) -> dict:
    return {
        "vox:mob_ground_locomotion": {"walk_speed": walk, "flee_speed": run, "half_extents": [], "max_step_up": step, "max_safe_drop": drop},
        "vox:mob_perception": {"vision_radius": vision, "hearing_radius": vision * 0.5, "block_scan_radius": 1, "fov_cos": -1.0},
    }


def flyer(cruise: float, run: float, altitude: tuple[float, float], flags: int = HOVERS | PERCHES, perch: float = 0.25) -> dict:
    return {
        "vox:mob_movement_config": {"walk_speed": cruise, "flee_speed": run, "half_extents": [], "max_step_up": 1, "max_safe_drop": 10},
        "vox:mob_aerial_locomotion": {
            "cruise_speed": cruise, "flee_speed": run, "min_agl": altitude[0], "max_agl": altitude[1], "vertical_speed": 2.2, "obstacle_avoid_radius": 2.0,
            "perch_chance": perch, "perch_timer": 0.0, "aerial_flags": flags, "target_altitude": sum(altitude) / 2, "perch_block_tag_hashes": ["leaves", "log"], "perch_block_tag_count": 2,
        },
        "vox:mob_perception": {"vision_radius": 12.0, "hearing_radius": 6.0, "block_scan_radius": 1, "fov_cos": -1.0},
    }


def swimmer(speed: float, run: float, depth: tuple[float, float], flags: int = 0) -> dict:
    return {
        "vox:mob_movement_config": {"walk_speed": speed, "flee_speed": run, "half_extents": [], "max_step_up": 1, "max_safe_drop": 3},
        "vox:mob_perception": {"vision_radius": 9.0, "hearing_radius": 4.0, "block_scan_radius": 1, "fov_cos": -1.0},
        "vox:mob_aquatic_locomotion": {
            "swim_speed": speed, "flee_speed": run, "vertical_speed": 1.4, "min_depth": depth[0], "max_depth": depth[1], "buoyancy": 1.0,
            "obstacle_avoid_radius": 1.4, "max_out_of_water_seconds": 12.0, "aquatic_flags": flags,
        },
    }


HOME = {"vox:mob_home": {"home_radius": 6.0, "home_flags": 6}}
FULL_FLIGHT = animation_map("fly", "run")


def write_grazers() -> None:
    timid = fear(FEARS_PLAYER | FEARS_MOBS, ["predator"], 6.0, 13.0)
    for name, coat, belly, biomes in (("coelho", "#A98A66", "#EFE4D2", [PRADO, POMAR, BETULAS, LAVANDA, FADAS, CEREJEIRAS, ANTIGO]), ("coelho_branco", "#EDEFF0", "#FFFFFF", [VALE, PINHAL, GELEIRA])):
        write_species(quadruped(name, 0.5, colors(coat, belly, coat, belly), (0.4, 0.42, 0.62), 0.24, 0.12, (0.1, 0.42), (0.16, 0.16, 0.12), hop=True), ["small_prey", "seed_carrier", "herbivore"], (0.2, 0.2),
            {**walker(2.4, 5.6), "vox:mob_fear": timid, "vox:mob_diet": grazing("core:air"), "vox:mob_needs": needs(NIGHT_SLEEP), **HOME}, [spawn(biomes, (1, 4), 12, 10)], coat, minutes=(10, 90), litter=(2, 4), area_limit=10)
    for name, coat in (("ovelha", "#EFE6D4"), ("ovelha_escura", "#6B5747")):
        write_species(quadruped(name, 1.0, colors(coat, "#D8CBB4", "#4C4038", "#4C4038"), (0.46, 0.44, 0.82), 0.36, 0.14, wool=True), ["prey", "domestic", "herbivore", "fertilizer"], (0.42, 0.5),
            {**walker(1.8, 4.2), "vox:mob_fear": fear(FEARS_MOBS, ["predator"], 7.0, 13.0), "vox:mob_diet": grazing(), "vox:mob_herd": herd(12, 0.7, "domestic"), "vox:mob_needs": needs(NIGHT_SLEEP)}, [spawn([PRADO, LAVANDA, POMAR], (2, 5) if name == "ovelha" else (1, 1), 9 if name == "ovelha" else 3, 9)], coat)
    write_species(quadruped("veado", 1.15, colors("#A9774A", "#EBDCC2", "#A9774A", "#7E5836", horn="#D9C6A0"), (0.36, 0.42, 0.92), 0.62, 0.36, (0.07, 0.16), horns="branched"), ["prey", "herbivore", "seed_carrier", "rival", "large_herbivore"], (0.4, 0.72),
        {**walker(2.6, 6.8, 20), "vox:mob_fear": timid, "vox:mob_diet": grazing(), "vox:mob_herd": herd(16, 0.6), "vox:mob_needs": needs(NIGHT_SLEEP)}, [spawn([ANTIGO, BETULAS, CEREJEIRAS, OUTONAL, FADAS], (2, 4), 9, 8)], "#A9774A")
    write_species(quadruped("cabra_montes", 1.0, colors("#D9D2C2", "#F2EDE2", "#CFC6B2", "#8C8272", horn="#6E6252"), (0.38, 0.44, 0.78), 0.46, 0.22, horns="curved"), ["prey", "herbivore", "rival"], (0.4, 0.58),
        {**walker(2.4, 6.0, 18, 2, 6), "vox:mob_fear": timid, "vox:mob_diet": grazing("core:pedra_musgosa"), "vox:mob_herd": herd(14, 0.55), "vox:mob_needs": needs(NIGHT_SLEEP)}, [spawn([SERRA, VALE], (2, 5), 12, 9)], "#D9D2C2")
    write_species(quadruped("alce", 1.55, colors("#5E452F", "#8A6B4B", "#5E452F", "#3F2E20", horn="#C9B48E"), (0.44, 0.5, 0.96), 0.66, 0.22, horns="broad"), ["prey", "herbivore", "seed_carrier", "large_herbivore"], (0.45, 1.0),
        {**walker(2.0, 5.6, 16), "vox:mob_fear": fear(FEARS_MOBS, ["predator"], 5.0, 11.0), "vox:mob_diet": grazing(), "vox:mob_needs": needs(NIGHT_SLEEP)}, [spawn([PINHAL, OUTONAL, PANTANO, VALE], (1, 2), 5, 4)], "#5E452F", litter=(1, 1), area_limit=4)
    write_species(quadruped("antilope", 1.05, colors("#C98F55", "#F0E0C4", "#B87B45", "#8E5E34", horn="#3E3128"), (0.34, 0.4, 0.84), 0.62, 0.32, horns="straight"), ["prey", "herbivore", "seed_carrier"], (0.38, 0.68),
        {**walker(2.8, 7.4, 24), "vox:mob_fear": timid, "vox:mob_diet": grazing(), "vox:mob_herd": herd(18, 0.7), "vox:mob_needs": needs(NIGHT_SLEEP)}, [spawn([SAVANA, DESERTO], (3, 6), 12, 12)], "#C98F55")
    write_species(quadruped("vaca", 1.3, colors("#A5653F", "#F3E8D6", "#A5653F", "#6E4229", horn="#E2D3B4"), (0.52, 0.5, 0.98), 0.4, 0.14, horns="curved"), ["domestic", "herbivore", "fertilizer"], (0.45, 0.72),
        {**walker(1.6, 3.8), "vox:mob_fear": fear(FEARS_MOBS, ["predator"], 5.0, 10.0), "vox:mob_diet": grazing(), "vox:mob_herd": herd(12, 0.5, "domestic"), "vox:mob_needs": needs(NIGHT_SLEEP)}, [spawn([PRADO, POMAR], (1, 3), 6, 6)], "#A5653F", litter=(1, 1), area_limit=6)


def write_small_animals() -> None:
    timid = fear(FEARS_PLAYER | FEARS_MOBS, ["predator"], 5.0, 11.0)
    write_species(quadruped("esquilo", 0.42, colors("#B4683A", "#F2DFC2", "#B4683A", "#8C4C28"), (0.36, 0.4, 0.62), 0.28, 0.16, (0.09, 0.16), (0.24, 0.62, 0.34)), ["small_prey", "seed_carrier"], (0.18, 0.18),
        {**walker(2.6, 6.0, 12, 2, 8), "vox:mob_fear": timid, "vox:mob_needs": needs(NIGHT_SLEEP), **HOME}, [spawn([ANTIGO, BETULAS, OUTONAL, PINHAL, POMAR, CEREJEIRAS], (1, 3), 11, 8)], "#B4683A", minutes=(8, 100), litter=(1, 3))
    write_species(quadruped("ourico", 0.4, colors("#7A6248", "#D9C2A0", "#C9AE88", "#4E3D2E"), (0.52, 0.42, 0.72), 0.14, 0.02, (0.06, 0.06), (0.05, 0.05, 0.05), spines=True), ["small", "seed_carrier"], (0.18, 0.14),
        {**walker(1.1, 1.8, 7), "vox:mob_fear": fear(FEARS_MOBS, ["predator"], 3.0, 6.0), "vox:mob_needs": needs(DAY_SLEEP), **HOME}, [spawn([ANTIGO, OUTONAL, BETULAS, LAVANDA], (1, 1), 6, 4)], "#7A6248")
    write_species(shelled("caracol", 0.4, colors("#C08D58", "#D9C8A6", "#D9C8A6", "#8C5F36"), "snail"), ["small", "decomposer"], (0.15, 0.12),
        {**walker(0.25, 0.35, 4), "vox:mob_needs": needs(DAY_SLEEP)}, [spawn([ANTIGO, PANTANO, COGUMELOS, FADAS, SERRA], (1, 3), 9, 6)], "#C08D58", minutes=(6, 60), litter=(1, 3))
    write_species(quadruped("gato", 0.55, colors("#D08F4C", "#F5EADB", "#D08F4C", "#B97A3C"), (0.3, 0.32, 0.72), 0.36, 0.18, (0.1, 0.12), (0.07, 0.07, 0.5)), ["domestic", "seed_carrier"], (0.2, 0.26),
        {**walker(2.2, 5.0, 16, 1, 5), "vox:mob_predation": predation(["vermin"], 4.4, 1.0, 0.3), "vox:mob_herd": herd(14, 0.45, "villager"), "vox:mob_needs": needs((0.4, 0.6)), **HOME}, [resident(SETTLEMENT_FLOORS, (1, 1), 4, 2)], "#D08F4C")
    write_species(quadruped("camundongo", 0.28, colors("#8E8478", "#DDD3C4", "#8E8478", "#C99E92"), (0.38, 0.36, 0.62), 0.16, 0.04, (0.16, 0.16), (0.04, 0.04, 0.55)), ["small_prey", "vermin"], (0.12, 0.1),
        {**walker(2.0, 4.0, 8), "vox:mob_fear": fear(FEARS_PLAYER | FEARS_MOBS, ["predator", "domestic"], 4.0, 8.0), "vox:mob_needs": needs(DAY_SLEEP), **HOME}, [spawn([PRADO, POMAR, SAVANA, OUTONAL], (1, 3), 8, 8)], "#8E8478", minutes=(5, 40), litter=(2, 4))


def write_predators() -> None:
    write_species(quadruped("lobo", 0.95, colors("#7E8288", "#C9C6BE", "#8C9096", "#5F6369"), (0.36, 0.42, 0.9), 0.46, 0.2, (0.09, 0.14), (0.12, 0.12, 0.42)), ["predator"], (0.38, 0.5),
        {**walker(2.8, 6.4, 24), "vox:mob_predation": predation(["prey", "small_prey"], 6.6, 1.7, 0.35), "vox:mob_fear": fear(FEARS_MOBS, ["guardian"], 7.0, 14.0), "vox:mob_herd": herd(20, 0.75), "vox:mob_needs": needs(DAY_SLEEP), **HOME}, [spawn([PINHAL, VALE, SERRA], (2, 3), 4, 4)], "#7E8288", litter=(1, 2), area_limit=4)
    for name, size, coat, belly, biomes, sleep in (("raposa_branca", 0.62, "#EEF2F5", "#FFFFFF", [VALE, GELEIRA], NIGHT_SLEEP), ("feneco", 0.46, "#E3C08A", "#F8EBD0", [DESERTO], DAY_SLEEP)):
        ears = (0.12, 0.34) if name == "feneco" else (0.1, 0.14)
        write_species(quadruped(name, size, colors(coat, belly, coat, coat), (0.36, 0.38, 0.8), 0.36, 0.16, ears, (0.16, 0.16, 0.5)), ["predator"], (0.24, 0.28),
            {**walker(2.4, 5.8, 16), "vox:mob_predation": predation(["small_prey"], 5.6, 1.2, 0.35), "vox:mob_fear": fear(FEARS_PLAYER | FEARS_MOBS, ["guardian"], 4.0, 9.0), "vox:mob_needs": needs(sleep), **HOME}, [spawn(biomes, (1, 2), 5, 3)], coat, area_limit=3)
    raptor = {"vox:mob_needs": needs(NIGHT_SLEEP, False), **HOME}
    write_species(bird("falcao", 1.0, colors("#7A5B3E", "#E8D8BC", "#8E6B49", "#4E3826", beak="#E0A83C", wing="#6A4D34"), wing=0.62), ["predator", "aerial"], (0.25, 0.25),
        {**flyer(5.0, 7.5, (10.0, 24.0), PERCHES, 0.12), "vox:mob_predation": predation(["small_prey"], 7.5, 1.2, 0.5), **raptor}, [spawn([SERRA, SAVANA, PRADO, LAVANDA, DESERTO], (1, 1), 4, 2)], "#7A5B3E", FULL_FLIGHT, litter=(1, 1), area_limit=2)
    write_species(bird("coruja", 0.9, colors("#9A8468", "#EFE4CE", "#D8C6A6", "#6F5C45", beak="#D9A441", wing="#86705A"), wing=0.55, neck=0.04, beak=(0.05, 0.08, 0.05), wide_head=True), ["predator", "aerial", "nocturnal"], (0.24, 0.24),
        {**flyer(3.6, 6.0, (4.0, 12.0), HOVERS | PERCHES, 0.45), "vox:mob_predation": predation(["small_prey"], 6.0, 1.1, 0.5), "vox:mob_needs": needs(DAY_SLEEP, False), **HOME}, [spawn([ANTIGO, PINHAL, OUTONAL, BETULAS, COGUMELOS], (1, 1), 6, 2, time_of_day=NIGHT_HOURS)], "#9A8468", FULL_FLIGHT, litter=(1, 1), area_limit=2)


def write_insects() -> None:
    pollinators = [PRADO, POMAR, LAVANDA, BETULAS, CEREJEIRAS, FADAS, ANTIGO, DESERTO, SAVANA]
    write_species(insect("abelha", 0.42, colors("#E3A82F", "#3B2B20", "#3B2B20", "#EAF2F4", wing="#DCE8EE"), (0.55, 0.4)), ["pollinator", "aerial", "small", "hive_defender"], (0.12, 0.12),
        {**flyer(2.6, 4.2, (0.8, 4.0), HOVERS, 0.0), "vox:mob_needs": needs(NIGHT_SLEEP, False), **HOME}, [spawn(pollinators, (2, 4), 14, 10, time_of_day=DAY_HOURS)], "#E3A82F", minutes=(4, 60), litter=(1, 3), area_limit=10)
    for name, wing, limb, biomes in (("borboleta", "#E9A23B", "#4A3226", pollinators), ("borboleta_azul", "#6E8FCB", "#33456F", [ANTIGO, FADAS, LAVANDA, BETULAS]), ("borboleta_rosa", "#E3A0B4", "#A8627B", [CEREJEIRAS, FADAS, POMAR]), ("mariposa_de_gelo", "#CFE6F2", "#8FB4CC", [GELEIRA, VALE])):
        write_species(insect(name, 0.42, colors("#3E3028", "#5A4636", "#3E3028", limb, wing=wing), (0.95, 0.9)), ["pollinator", "aerial", "small"], (0.14, 0.12),
            {**flyer(1.8, 3.2, (0.8, 5.0), HOVERS, 0.2), "vox:mob_fear": fear(FEARS_PLAYER, [], 1.6, 4.0), "vox:mob_needs": needs(NIGHT_SLEEP, False)}, [spawn(biomes, (1, 3), 10, 8, time_of_day=DAY_HOURS)], wing, minutes=(4, 45), litter=(1, 2), area_limit=8)
    write_species(insect("vagalume", 0.26, colors("#3A3428", "#4C4433", "#7E3F2E", "#5A5340", wing="#6E664E", glow="#F4F48C"), (0.6, 0.5), glow=True), ["aerial", "small", "nocturnal", "luminous", "firefly"], (0.08, 0.08),
        {**flyer(1.2, 2.4, (0.6, 4.0), HOVERS, 0.1), "vox:mob_needs": needs(DAY_SLEEP, False)}, [spawn([ANTIGO, PANTANO, FADAS, CEREJEIRAS, PRADO, POMAR, COGUMELOS], (3, 6), 16, 14, time_of_day=NIGHT_HOURS)], "#F4F48C", minutes=(3, 30), litter=(1, 3), area_limit=12,
        particles=[{"effect": "vagalume", "rate": 1.6, "offset": [0, 0, 0], "area": [0.1, 0.1, 0.1]}])
    write_species(insect("libelula", 0.5, colors("#3F8E86", "#2F6E72", "#2F6E72", "#CFE8E4", wing="#CFE8E4"), (0.9, 0.3), slender=True), ["aerial", "small"], (0.12, 0.1),
        {**flyer(3.4, 5.4, (0.6, 3.5), HOVERS, 0.15), "vox:mob_needs": needs(NIGHT_SLEEP, False)}, [spawn([PANTANO, PRADO, CEREJEIRAS, ANTIGO], (1, 3), 10, 8, water_distance={"min": 0, "max": 8}, time_of_day=DAY_HOURS)], "#3F8E86", minutes=(4, 40), area_limit=6)


def write_birds() -> None:
    timid = fear(FEARS_PLAYER | FEARS_MOBS, ["predator"], 4.0, 10.0)
    for name, coat, belly, biomes in (("passaro_canoro", "#C2564A", "#F2DDBE", [ANTIGO, BETULAS, CEREJEIRAS, POMAR, PRADO, OUTONAL]), ("passaro_azul", "#5C86C4", "#EFE6D6", [BETULAS, PINHAL, LAVANDA, FADAS, SAVANA, DESERTO])):
        write_species(bird(name, 0.5, colors(coat, belly, coat, coat, beak="#D9A441", wing=coat), crest=name == "passaro_canoro"), ["aerial", "small_prey", "seed_carrier", "songbird"], (0.14, 0.14),
            {**flyer(3.6, 6.4, (3.0, 11.0), PERCHES, 0.5), "vox:mob_fear": timid, "vox:mob_herd": herd(12, 0.35, "prey"), "vox:mob_needs": needs(NIGHT_SLEEP, False), **HOME}, [spawn(biomes, (2, 5), 13, 10)], coat, FULL_FLIGHT, minutes=(6, 80), litter=(1, 3), area_limit=9)
    write_species(bird("gaivota", 0.8, colors("#F4F4F0", "#FFFFFF", "#F4F4F0", "#4C525A", beak="#E0A83C", wing="#B9C2CA"), wing=0.6), ["aerial", "seed_carrier"], (0.2, 0.2),
        {**flyer(4.4, 6.8, (5.0, 16.0), PERCHES, 0.2), "vox:mob_fear": timid, "vox:mob_herd": herd(18, 0.4), "vox:mob_predation": predation(["fish"], 5.0, 0.9, 0.3), "vox:mob_needs": needs(NIGHT_SLEEP, False)}, [spawn([PRAIA], (2, 5), 16, 9)], "#F4F4F0", FULL_FLIGHT, area_limit=8)
    write_species(bird("galinha", 0.8, colors("#F1E4CB", "#FBF4E6", "#F1E4CB", "#C99A5B", beak="#D8833A", wing="#DFC79F"), leg=0.16, neck=0.16, wing=0.24, crest=True), ["domestic", "small_prey", "fertilizer"], (0.22, 0.28),
        {**walker(1.6, 4.0, 10), "vox:mob_fear": fear(FEARS_MOBS, ["predator"], 5.0, 10.0), "vox:mob_diet": grazing("core:air"), "vox:mob_herd": herd(10, 0.5, "domestic"), "vox:mob_needs": needs(NIGHT_SLEEP), **HOME}, [spawn([PRADO, POMAR], (2, 4), 5, 6)], "#F1E4CB", minutes=(8, 90), litter=(1, 3))
    write_species(bird("pato", 0.85, colors("#8A7458", "#E9DEC8", "#3F6B4E", "#5F6F82", beak="#DDA23B", wing="#6E5C46"), leg=0.1, neck=0.18, wing=0.3, beak=(0.09, 0.04, 0.12)), ["small_prey", "amphibian"], (0.24, 0.24),
        {**walker(1.3, 3.4, 10), "vox:mob_fear": timid, "vox:mob_diet": grazing("core:air"), "vox:mob_herd": herd(10, 0.8), "vox:mob_needs": needs(NIGHT_SLEEP), "vox:mob_aquatic_locomotion": swimmer(1.5, 3.4, (0.0, 0.4), 4)["vox:mob_aquatic_locomotion"]},
        [spawn([PRADO, PANTANO, CEREJEIRAS, ANTIGO, OUTONAL, BETULAS], (2, 5), 10, 8, layer="water")], "#8A7458", animation_map() | {"swim": "swim"}, litter=(2, 4), habitat="amphibious")


def write_water_life() -> None:
    schooling = {"vox:mob_fear": fear(FEARS_PLAYER | FEARS_MOBS, ["predator"], 4.0, 8.0), "vox:mob_herd": herd(9, 0.8)}
    write_species(fish("carpa", 1.0, colors("#E8894A", "#F6EDE0", "#E8894A", "#F2C08C")), ["aquatic", "fish"], (0.2, 0.16),
        {**swimmer(1.4, 4.0, (0.4, 6.0)), **schooling}, [spawn([CEREJEIRAS, PANTANO, PRADO, ANTIGO], (2, 5), 16, 10, layer="water")], "#E8894A", habitat="water", area_limit=8)
    write_species(shelled("tartaruga", 1.0, colors("#6B7A45", "#C9BE93", "#97A26A", "#4E5B35"), "turtle"), ["aquatic", "amphibian"], (0.32, 0.16),
        {**walker(0.7, 1.1, 7), "vox:mob_needs": needs(NIGHT_SLEEP, False), "vox:mob_aquatic_locomotion": swimmer(1.5, 2.6, (0.4, 9.0), 4)["vox:mob_aquatic_locomotion"]},
        [spawn([PRAIA], (1, 2), 8, 4), spawn([MAR, PANTANO], (1, 2), 5, 4, layer="water")], "#6B7A45", animation_map() | {"swim": "swim"}, minutes=(20, 300), habitat="amphibious", area_limit=4)
    write_species(shelled("caranguejo", 0.6, colors("#C85B42", "#EBC1A0", "#C85B42", "#A84532"), "crab"), ["amphibian", "small"], (0.2, 0.12),
        {**walker(1.3, 3.2, 7), "vox:mob_fear": fear(FEARS_PLAYER, [], 3.0, 6.0), "vox:mob_needs": needs(NIGHT_SLEEP, False), "vox:mob_aquatic_locomotion": swimmer(1.0, 2.0, (0.4, 6.0), 4)["vox:mob_aquatic_locomotion"]},
        [spawn([PRAIA], (1, 4), 16, 8)], "#C85B42", animation_map() | {"swim": "swim"}, habitat="amphibious")


def write_folk() -> None:
    villager = {"vox:mob_needs": needs(NIGHT_SLEEP, False), **HOME}
    for name, hat, coat in (("gnomo", "#B0453E", "#5F7D9C"), ("gnoma", "#7C8F55", "#A8627B")):
        write_species(biped(name, 0.95, colors(coat, "#F3EDE0", "#E9BE9C", "#5E452D", wing=hat), "pointed", beard=name == "gnomo"), ["villager", "caretaker"], (0.24, 0.45),
            {**walker(1.7, 3.6, 14), "vox:mob_fear": fear(FEARS_MOBS, ["predator"], 7.0, 13.0), "vox:mob_herd": herd(16, 0.35, "villager"), **villager}, [resident(SETTLEMENT_FLOORS, (1, 2), 12, 4, time_of_day=DAY_HOURS)], hat, minutes=(30, 1200), litter=None)
    write_species(biped("fada", 0.55, colors("#C7B4E6", "#FCE6E8", "#F2D2BC", "#9F8DD8", wing="#E4F1F4"), wings=True, floating=True), ["fairy", "caretaker", "aerial", "luminous"], (0.16, 0.24),
        {**flyer(2.2, 4.6, (1.0, 5.0), HOVERS, 0.05), "vox:mob_fear": fear(FEARS_PLAYER, [], 2.5, 6.0), "vox:mob_needs": needs(DAY_SLEEP, False), **HOME},
        [spawn([FADAS], (1, 3), 10, 5), spawn([ANTIGO, COGUMELOS], (1, 1), 1, 1, time_of_day=NIGHT_HOURS)], "#C7B4E6", minutes=(30, 1200), litter=None,
        particles=[{"effect": "brilho_de_fada", "rate": 2.0, "offset": [0, 0, 0], "area": [0.4, 0.5, 0.4]}])
    write_species(biped("espirito_da_floresta", 1.9, colors("#6F8A5C", "#DDE6C4", "#A9BE8E", "#4E6340", wing="#8FB161"), "leaves", floating=True), ["spirit", "caretaker", "guardian"], (0.4, 0.95),
        {**walker(1.3, 2.4, 22), "vox:mob_needs": needs(DAY_SLEEP, False), **HOME}, [spawn([ANTIGO, FADAS], (1, 1), 1, 1, time_of_day=NIGHT_HOURS)], "#6F8A5C", minutes=(60, 2400), litter=None,
        particles=[{"effect": "brilho_de_fada", "rate": 1.2, "offset": [0, 0.4, 0], "area": [0.9, 1.6, 0.9]}])
    write_species(biped("golem_de_musgo", 1.8, colors("#83857D", "#5B7040", "#A1A299", "#666862", wing="#5B7040"), "leaves", bulky=1.7), ["guardian", "ruin_keeper"], (0.45, 0.95),
        {**walker(1.1, 2.0, 14), "vox:mob_predation": predation(["predator"], 2.4, 2.0, 0.5), "vox:mob_needs": needs(DAY_SLEEP, False), **HOME}, [resident(DUNGEON_FLOORS, (1, 2), 10, 4, layer="cave"), resident(["#ruin_stone"], (1, 1), 3, 2)], "#83857D", minutes=(60, 6000), litter=None)
    write_species(biped("cogumelinho", 0.6, colors("#F3E6CF", "#F8F0DA", "#F3E6CF", "#D6C5A1", wing="#B0453E"), "mushroom"), ["small", "decomposer", "mushroom_folk"], (0.2, 0.26),
        {**walker(1.4, 3.0, 9), "vox:mob_fear": fear(FEARS_PLAYER, [], 3.0, 7.0), "vox:mob_herd": herd(10, 0.6), "vox:mob_needs": needs(DAY_SLEEP, False), **HOME}, [spawn([COGUMELOS, FADAS], (2, 4), 12, 7)], "#B0453E", minutes=(12, 120), litter=(1, 2))


def update_existing_mobs() -> None:
    pilot = read_json("mobs/herbivore_pilot.json")
    pilot["spawn"] = []
    write_json("mobs/herbivore_pilot.json", pilot)
    fox = read_json("mobs/raposa.json")
    fox["tags"] = ["predator"]
    fox["spawn"][0]["biomes"] = [PRADO, ANTIGO, OUTONAL, BETULAS, LAVANDA, SAVANA]
    fox["spawn"][0]["soil"] = WALKABLE_GROUND
    fox["components"]["vox:mob_predation"] |= {"prey_mob_tag_hashes": ["small_prey"]}
    fox["components"]["vox:mob_fear"] = fear(FEARS_PLAYER | FEARS_MOBS, ["guardian"], 4.0, 9.0)
    write_json("mobs/raposa.json", fox)
    frog = read_json("mobs/sapo.json")
    frog["spawn"][0]["biomes"] = [PANTANO, PRADO, ANTIGO, CEREJEIRAS, COGUMELOS]
    frog["spawn"][0]["soil"] = WALKABLE_GROUND
    frog["spawn"][1]["biomes"] = [PANTANO, CEREJEIRAS]
    write_json("mobs/sapo.json", frog)
    minnow = read_json("mobs/peixe_prateado.json")
    minnow["tags"] = ["aquatic", "fish"]
    write_json("mobs/peixe_prateado.json", minnow)
    bat = read_json("mobs/morcego.json")
    bat["tags"] = ["aerial", "ambient", "nocturnal"]
    write_json("mobs/morcego.json", bat)


def write_mobs() -> None:
    write_grazers()
    write_small_animals()
    write_predators()
    write_insects()
    write_birds()
    write_water_life()
    write_folk()
    update_existing_mobs()
