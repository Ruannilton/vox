import json
import math
import random
from dataclasses import dataclass, field
from pathlib import Path

MOBS_FOLDER = Path(__file__).resolve().parents[2] / "mods/core/mobs"
AREA_SIDE = 192.0
MAX_ACTIVE_MOBS = 48
FEAR_THRESHOLD = 0.35
HUNT_MIN_HUNGER = 0.35
GRAZE_MIN_HUNGER = 0.4
REPRODUCTION_HUNGER_COST = 0.35
SPAWN_PERIOD_SECONDS = 1.0
SPAWN_ACCEPTANCE = 0.15
WANDER_FACTOR = 0.35
STAMINA_LOSS_PER_SECOND = 0.02
DAY_SECONDS = 1200.0


@dataclass
class Species:
    name: str
    tags: list
    hunger_per_second: float
    graze_gain: float
    walk_speed: float
    flee_speed: float
    vision: float
    fears: set
    prey: set
    hunt_speed: float
    attack_damage: float
    attack_interval: float
    attack_reach: float
    satiety_gain: float
    give_up_seconds: float
    adult_after: float
    max_age: float
    reproduction: dict
    spawn: dict
    sleep_window: tuple


@dataclass
class Mob:
    species: Species
    position: list
    hunger: float
    age: float
    cooldown: float = 0.0
    health: float = 1.0
    fear: float = 0.0
    chase_seconds: float = 0.0
    rest_seconds: float = 0.0
    attack_cooldown: float = 0.0
    heading: float = 0.0
    is_alive: bool = True


@dataclass
class World:
    species: list
    random: random.Random
    mobs: list = field(default_factory=list)
    spawns_naturally: bool = True
    seconds: float = 0.0
    births: int = 0
    kills: int = 0
    old_age: int = 0
    natural_spawns: int = 0


def load_species(name):
    document = json.loads((MOBS_FOLDER / f"{name}.json").read_text(encoding="utf-8"))
    components = document.get("components", {})
    movement = components.get("vox:mob_movement_config") or components.get("vox:mob_ground_locomotion", {})
    herbivore = components.get("vox:mob_herbivore_ai", {})
    predation = components.get("vox:mob_predation", {})
    fear = components.get("vox:mob_fear", {})
    needs = components.get("vox:mob_needs", {})
    lifecycle = document.get("lifecycle", {})
    return Species(
        name=name,
        tags=document.get("tags", []),
        hunger_per_second=herbivore.get(
            "hunger_decay_per_second", document.get("hunger_decay_per_second", 0.03)
        ),
        graze_gain=herbivore.get("graze_satiety_gain", 0.0),
        walk_speed=movement.get("walk_speed", 2.0),
        flee_speed=movement.get("flee_speed", 4.0),
        vision=components.get("vox:mob_perception", {}).get("vision_radius", fear.get("trigger_distance", 8.0)),
        fears=set(fear.get("fear_mob_tag_hashes", [])),
        prey=set(predation.get("prey_mob_tag_hashes", [])),
        hunt_speed=predation.get("hunt_speed", 0.0),
        attack_damage=predation.get("attack_damage", 0.0),
        attack_interval=predation.get("attack_interval_seconds", 1.0),
        attack_reach=predation.get("attack_reach", 1.5),
        satiety_gain=predation.get("satiety_gain", 0.0),
        give_up_seconds=predation.get("give_up_seconds", 3.0),
        adult_after=lifecycle.get("adult_after_seconds", 0.0),
        max_age=lifecycle.get("max_age_seconds", 0.0),
        reproduction=document.get("reproduction"),
        spawn=next(iter(document.get("spawn", [])), None),
        sleep_window=(needs.get("sleep_start_day_fraction", 0.0), needs.get("sleep_end_day_fraction", 0.0)),
    )


def wrapped_delta(origin, target):
    half = AREA_SIDE / 2
    return [(b - a + half) % AREA_SIDE - half for a, b in zip(origin, target)]


def distance_between(origin, target):
    delta = wrapped_delta(origin, target)
    return math.hypot(delta[0], delta[1])


def add_mob(world, species, position, hunger=0.35, age=None):
    grown_age = species.adult_after if age is None else age
    mob = Mob(species, [axis % AREA_SIDE for axis in position], hunger, grown_age)
    world.mobs.append(mob)
    return mob


def is_asleep(world, species):
    first, last = species.sleep_window
    if first == last:
        return False
    moment = (world.seconds / DAY_SECONDS) % 1.0
    return first <= moment < last if first < last else moment >= first or moment < last


def count_near(world, species, position, radius):
    return sum(
        1
        for mob in world.mobs
        if mob.is_alive and mob.species is species and distance_between(position, mob.position) <= radius
    )


def move(mob, heading, speed, step_seconds):
    mob.heading = heading
    mob.position[0] = (mob.position[0] + math.cos(heading) * speed * step_seconds) % AREA_SIDE
    mob.position[1] = (mob.position[1] + math.sin(heading) * speed * step_seconds) % AREA_SIDE


def nearest(world, mob, tags, radius):
    found = None
    found_distance = radius
    for other in world.mobs:
        if other is mob or not other.is_alive or not tags.intersection(other.species.tags):
            continue
        distance = distance_between(mob.position, other.position)
        if distance <= found_distance:
            found, found_distance = other, distance
    return found, found_distance


def hunt(world, mob, step_seconds):
    prey, distance = nearest(world, mob, mob.species.prey, mob.species.vision)
    if prey is None:
        mob.chase_seconds = 0.0
        return False
    if distance > mob.species.attack_reach:
        mob.chase_seconds += step_seconds
        if mob.chase_seconds >= mob.species.give_up_seconds + distance / mob.species.hunt_speed:
            mob.chase_seconds = 0.0
            mob.rest_seconds = 10.0
            return False
        delta = wrapped_delta(mob.position, prey.position)
        speed = min(mob.species.hunt_speed, distance / step_seconds)
        move(mob, math.atan2(delta[1], delta[0]), speed, step_seconds)
        distance = distance_between(mob.position, prey.position)
    if distance <= mob.species.attack_reach and mob.attack_cooldown <= 0.0:
        mob.attack_cooldown = mob.species.attack_interval
        prey.health -= mob.species.attack_damage
        prey.fear = 1.0
        if prey.health <= 1e-6:
            prey.is_alive = False
            world.kills += 1
            mob.hunger = max(0.0, mob.hunger - mob.species.satiety_gain)
            mob.chase_seconds = 0.0
    return True


def update_mob(world, mob, step_seconds):
    species = mob.species
    mob.age += step_seconds
    mob.cooldown = max(0.0, mob.cooldown - step_seconds)
    mob.attack_cooldown = max(0.0, mob.attack_cooldown - step_seconds)
    mob.rest_seconds = max(0.0, mob.rest_seconds - step_seconds)
    mob.hunger = min(1.0, mob.hunger + species.hunger_per_second * step_seconds)
    if species.max_age and mob.age >= species.max_age:
        mob.is_alive = False
        world.old_age += 1
        return
    threat, distance = (None, 0.0)
    if species.fears:
        threat, distance = nearest(world, mob, species.fears, species.vision)
    mob.fear = max(0.0, mob.fear - 0.3 * step_seconds)
    if threat is not None and threat.chase_seconds > 0.0:
        mob.fear = max(mob.fear, 1.0 - distance / max(species.vision, 1e-3) * 0.6)
    if mob.fear >= FEAR_THRESHOLD and threat is not None:
        delta = wrapped_delta(threat.position, mob.position)
        move(mob, math.atan2(delta[1], delta[0]) + world.random.uniform(-0.4, 0.4), species.flee_speed, step_seconds)
        return
    if species.prey and mob.hunger >= HUNT_MIN_HUNGER and mob.rest_seconds <= 0.0 and mob.age >= species.adult_after:
        if hunt(world, mob, step_seconds):
            return
    if is_asleep(world, species):
        return
    if species.graze_gain and mob.hunger >= GRAZE_MIN_HUNGER:
        mob.hunger = max(0.0, mob.hunger - species.graze_gain * world.random.uniform(0.6, 1.0))
        return
    if world.random.random() < 0.1 * step_seconds:
        mob.heading = world.random.uniform(0, math.tau)
        kin, kin_distance = nearest(world, mob, set(species.tags), 48.0)
        if kin is not None and kin_distance > 6.0:
            delta = wrapped_delta(mob.position, kin.position)
            mob.heading = math.atan2(delta[1], delta[0])
    move(mob, mob.heading, species.walk_speed * WANDER_FACTOR, step_seconds)


def reproduce(world):
    for species in world.species:
        rules = species.reproduction
        if not rules:
            continue
        willing = [
            mob
            for mob in world.mobs
            if mob.is_alive
            and mob.species is species
            and mob.age >= species.adult_after
            and mob.cooldown <= 0.0
            and 1.0 - mob.hunger >= rules["min_satiety"]
            and mob.fear < 0.2
        ]
        while willing:
            mother = willing.pop()
            partners = [
                mate for mate in willing if distance_between(mother.position, mate.position) <= rules["partner_radius"]
            ]
            if not partners:
                continue
            partner = min(partners, key=lambda mate: distance_between(mother.position, mate.position))
            population = count_near(world, species, mother.position, rules["area_radius"])
            litter = min(
                world.random.randint(rules["litter"]["min"], rules["litter"]["max"]),
                max(0, rules["max_per_area"] - population),
                max(0, MAX_ACTIVE_MOBS - len(world.mobs)),
            )
            if litter == 0:
                continue
            willing.remove(partner)
            for _ in range(litter):
                add_mob(world, species, mother.position, age=0.0)
                world.births += 1
            for parent in (mother, partner):
                parent.hunger = min(1.0, parent.hunger + REPRODUCTION_HUNGER_COST)
                parent.cooldown = rules["cooldown_seconds"]


def spawn_naturally(world):
    if len(world.mobs) >= MAX_ACTIVE_MOBS or world.random.random() > SPAWN_ACCEPTANCE:
        return
    rules = [species for species in world.species if species.spawn]
    if not rules:
        return
    species = world.random.choices(rules, [entry.spawn["weight"] for entry in rules])[0]
    rule = species.spawn
    position = [world.random.uniform(0, AREA_SIDE), world.random.uniform(0, AREA_SIDE)]
    room = min(
        rule["max_per_area"] - count_near(world, species, position, rule["area_radius"]),
        MAX_ACTIVE_MOBS - len(world.mobs),
    )
    group = world.random.randint(rule["group"]["min"], rule["group"]["max"])
    if room < min(group, rule["group"]["min"]):
        return
    for _ in range(min(group, room)):
        offset = [axis + world.random.uniform(-5, 5) for axis in position]
        add_mob(world, species, offset, hunger=world.random.uniform(0.2, 0.5))
        world.natural_spawns += 1


def step_world(world, step_seconds):
    world.seconds += step_seconds
    for mob in list(world.mobs):
        if mob.is_alive:
            update_mob(world, mob, step_seconds)
    world.mobs = [mob for mob in world.mobs if mob.is_alive]
    if world.seconds % SPAWN_PERIOD_SECONDS < step_seconds:
        reproduce(world)
        if world.spawns_naturally:
            spawn_naturally(world)


def population(world, species):
    return sum(1 for mob in world.mobs if mob.species is species)


def check(name, condition):
    print(f"{'OK  ' if condition else 'FALHA'} {name}")
    return bool(condition)
