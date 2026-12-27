from blueprint import LEVEL_GROUND, Blueprint
from castles import write_castles
from dungeons import write_dungeons
from flora_names import *
from houses import Theme, beekeeper_house, cottage, fisher_hut, greenhouse, mushroom_house, tree_house, windmill, woodcutter_cabin
from landmarks import LANDMARKS
from villages import write_villages

ANY_LAND_HEIGHT = (129, 360)
SHALLOW_SEABED = (122, 126)
LOW_SHORE = (128, 131)
THEMES = {
    "prado": Theme("prado", "mel", "creme", "palha", "reboco_creme", "enxaimel", "rosa", "grama", "oak_log", "oak_leaves", ("oxeye_daisy", "poppy", "cornflower", "trevo", "dandelion")),
    "floresta": Theme("floresta", "betula", "musgosa", "telha_musgo", "reboco_creme", "enxaimel_diagonal", "musgo", "grama", "birch_log", "birch_leaves", ("campanula", "violeta", "fern", "lily_of_the_valley"), "hera"),
    "cerejeira": Theme("cerejeira", "cerejeira", "creme", "telha_rosa", "reboco_rosa", "enxaimel", "lavanda", "grama", "tronco_cerejeira", "folhas_cerejeira", ("peony", "violeta", "iris", "petalas_caidas"), "glicinia"),
    "serra": Theme("serra", "nogueira", "ardosia", "telha_azul", "reboco_creme", "enxaimel_cruzado", "crepusculo", "musgo_denso", "spruce_log", "spruce_leaves", ("genciana", "edelvais", "fern", "urze"), "hera"),
    "outono": Theme("outono", "nogueira", "musgosa", "telha_rosa", "reboco_creme", "enxaimel_diagonal", "rosa", "chao_de_folhas", "oak_log", "oak_leaves", ("orange_tulip", "samambaia_dourada", "folhas_caidas"), "hera"),
    "lavanda": Theme("lavanda", "mel", "creme", "telha_azul", "reboco_lavanda", "enxaimel", "lavanda", "grama", "oak_log", "oak_leaves", ("lavanda", "allium", "cornflower")),
    "fadas": Theme("fadas", "cerejeira", "musgosa", "telha_musgo", "reboco_lavanda", "enxaimel_cruzado", "lavanda", "musgo_denso", "tronco_cerejeira", "folhas_cerejeira", ("flor_da_lua", "campanula", "cogumelo_lilas", "trevo"), "glicinia"),
    "savana": Theme("savana", "mel", "creme", "palha", "reboco_rosa", "enxaimel_cruzado", "rosa", "grama", "acacia_log", "acacia_leaves", ("papoula_do_deserto", "sunflower", "capim_dourado")),
    "deserto": Theme("deserto", "mel", "creme", "telha_rosa", "reboco_rosa", "enxaimel", "crepusculo", "sand", "acacia_log", "acacia_leaves", ("flor_do_deserto", "salvia_do_deserto")),
    "praia": Theme("praia", "mel", "creme", "palha", "reboco_creme", "enxaimel", "crepusculo", "areia_de_conchas", "oak_log", "oak_leaves", ("cravo_do_mar", "convolvulo_da_praia", "conchas")),
    "pantano": Theme("pantano", "nogueira", "musgosa", "palha", "reboco_creme", "enxaimel_diagonal", "musgo", "lama_do_pantano", "spruce_log", "oak_leaves", ("iris", "blue_orchid", "taboa"), "barba_de_velho"),
    "neve": Theme("neve", "nogueira", "ardosia", "telha_azul", "reboco_creme", "enxaimel_cruzado", "rosa", "grama_nevada", "spruce_log", "folhas_abeto_nevado", ("floco_da_neve", "rosa_de_inverno", "capim_gelado"), "hera"),
}
HOUSES = {
    "chale": (cottage, ("prado", "cerejeira", "lavanda", "savana"), [("galinha", 90, 3), ("gnomo", 240, 1), ("gato", 300, 1)]),
    "cabana_do_lenhador": (woodcutter_cabin, ("floresta", "serra", "outono", "neve"), [("gnomo", 200, 1), ("gato", 300, 1)]),
    "casa_do_apicultor": (beekeeper_house, ("prado", "cerejeira", "lavanda"), [("abelha", 60, 6), ("gnoma", 240, 1)]),
    "casa_cogumelo": (mushroom_house, ("floresta", "fadas", "outono"), [("gnomo", 200, 1), ("gnoma", 200, 1), ("cogumelinho", 200, 2)]),
    "casa_na_arvore": (tree_house, ("floresta", "outono", "fadas"), [("gnoma", 240, 1), ("esquilo", 120, 2), ("passaro_canoro", 100, 3)]),
    "moinho": (windmill, ("prado", "lavanda", "savana"), [("gnomo", 200, 1), ("galinha", 120, 2)]),
    "estufa": (greenhouse, ("prado", "floresta", "neve"), [("gnoma", 200, 1), ("borboleta", 100, 3)]),
    "cabana_de_pescador": (fisher_hut, ("praia", "pantano"), []),
}
LANDMARK_THEMES = {
    "circulo_de_cogumelos": ("fadas",), "circulo_de_pedras": ("serra", "lavanda"), "poco_dos_desejos": ("prado", "outono"), "santuario_da_floresta": ("floresta",),
    "arco_florido": ("cerejeira",), "ponte_de_pedra": ("floresta", "outono"), "coreto": ("prado", "cerejeira"), "carroca_abandonada": ("prado", "savana", "deserto"),
    "colmeia_silvestre": ("prado", "floresta"), "torre_de_vigia": ("floresta", "serra", "neve", "deserto"), "arvore_oca": ("floresta", "outono"), "acampamento": ("savana", "serra", "neve", "deserto", "praia"),
}
LANDMARK_RESIDENTS = {
    "circulo_de_cogumelos": [("fada", 200, 2), ("cogumelinho", 160, 3)], "santuario_da_floresta": [("espirito_da_floresta", 400, 1), ("fada", 260, 1)],
    "colmeia_silvestre": [("abelha", 50, 6)], "torre_de_vigia": [("coruja", 240, 1), ("golem_de_musgo", 500, 1), ("morcego", 160, 2)], "arvore_oca": [("esquilo", 90, 3), ("ourico", 240, 1)],
    "acampamento": [("raposa", 420, 1)], "arco_florido": [("borboleta_rosa", 90, 3)], "coreto": [("passaro_canoro", 100, 3)], "carroca_abandonada": [("camundongo", 160, 2)],
}
LANDMARK_TAGS = {"circulo_de_cogumelos": ["sacred"], "circulo_de_pedras": ["sacred"], "santuario_da_floresta": ["sacred"], "torre_de_vigia": ["ruin"], "arvore_oca": ["home"], "colmeia_silvestre": ["home"]}
BIOME_PLACES = {
    PRADO: (["chale_prado", "casa_do_apicultor_prado", "moinho_prado", "estufa_prado"], ["poco_dos_desejos_prado", "coreto_prado", "carroca_abandonada_prado", "colmeia_silvestre_prado"]),
    ANTIGO: (["cabana_do_lenhador_floresta", "casa_na_arvore_floresta", "casa_cogumelo_floresta"], ["santuario_da_floresta_floresta", "ponte_de_pedra_floresta", "torre_de_vigia_floresta", "arvore_oca_floresta", "colmeia_silvestre_floresta"]),
    BETULAS: (["cabana_do_lenhador_floresta", "estufa_floresta", "casa_na_arvore_floresta"], ["ponte_de_pedra_floresta", "arvore_oca_floresta", "colmeia_silvestre_floresta", "santuario_da_floresta_floresta"]),
    CEREJEIRAS: (["chale_cerejeira", "casa_do_apicultor_cerejeira"], ["arco_florido_cerejeira", "coreto_cerejeira", "ponte_de_pedra_floresta"]),
    OUTONAL: (["cabana_do_lenhador_outono", "casa_na_arvore_outono", "casa_cogumelo_outono"], ["poco_dos_desejos_outono", "ponte_de_pedra_outono", "arvore_oca_outono"]),
    FADAS: (["casa_cogumelo_fadas", "casa_na_arvore_fadas"], ["circulo_de_cogumelos_fadas", "arco_florido_cerejeira", "santuario_da_floresta_floresta"]),
    COGUMELOS: (["casa_cogumelo_fadas"], ["circulo_de_cogumelos_fadas", "torre_de_vigia_floresta"]),
    PINHAL: (["cabana_do_lenhador_serra"], ["torre_de_vigia_serra", "acampamento_serra", "circulo_de_pedras_serra"]),
    POMAR: (["chale_prado", "casa_do_apicultor_prado", "estufa_prado"], ["poco_dos_desejos_prado", "carroca_abandonada_prado", "colmeia_silvestre_prado", "arco_florido_cerejeira"]),
    LAVANDA: (["chale_lavanda", "casa_do_apicultor_lavanda", "moinho_lavanda"], ["circulo_de_pedras_lavanda", "coreto_prado", "colmeia_silvestre_prado"]),
    PANTANO: ([], ["torre_de_vigia_floresta", "circulo_de_cogumelos_fadas"]),
    SAVANA: (["chale_savana", "moinho_savana"], ["acampamento_savana", "carroca_abandonada_savana"]),
    DESERTO: ([], ["acampamento_deserto", "torre_de_vigia_deserto", "carroca_abandonada_deserto"]),
    SERRA: (["cabana_do_lenhador_serra"], ["circulo_de_pedras_serra", "torre_de_vigia_serra", "acampamento_serra"]),
    VALE: (["cabana_do_lenhador_neve", "estufa_neve"], ["torre_de_vigia_neve", "acampamento_neve"]),
    GELEIRA: ([], ["acampamento_neve", "torre_de_vigia_neve"]),
    PRAIA: ([], ["acampamento_praia"]),
}
SHORE_HOUSES = {
    MAR: (["cabana_de_pescador_praia", "cabana_de_pescador_pantano"], SHALLOW_SEABED), PRAIA: (["cabana_de_pescador_praia"], LOW_SHORE), PANTANO: (["cabana_de_pescador_pantano"], LOW_SHORE),
}
LARGE_AREAS = {
    PRADO: [("aldeia_do_prado", 260), ("castelo_das_roseiras", 60), ("masmorra", 60)], ANTIGO: [("aldeia_da_copa", 220), ("labirinto_das_raizes", 160), ("castelo_engolido", 60)],
    BETULAS: [("aldeia_do_prado", 140), ("aldeia_da_copa", 120), ("masmorra", 120)], CEREJEIRAS: [("castelo_das_roseiras", 70), ("cripta_do_jardim", 160)],
    OUTONAL: [("vila_dos_gnomos", 160), ("masmorra", 140), ("castelo_engolido", 40)], FADAS: [("vila_dos_gnomos", 260), ("cripta_do_jardim", 120)], COGUMELOS: [("vila_dos_gnomos", 240), ("labirinto_das_raizes", 120)],
    PINHAL: [("masmorra", 160), ("gruta_de_cristal", 80), ("castelo_engolido", 40)], POMAR: [("aldeia_do_prado", 260), ("castelo_das_roseiras", 60), ("cripta_do_jardim", 80)],
    LAVANDA: [("aldeia_do_prado", 140), ("castelo_das_roseiras", 60), ("cripta_do_jardim", 120)], PANTANO: [("labirinto_das_raizes", 160)], SAVANA: [("masmorra", 120), ("aldeia_do_prado", 80)],
    DESERTO: [("cripta_do_jardim", 140)], SERRA: [("gruta_de_cristal", 240), ("masmorra", 80)], VALE: [("gruta_de_cristal", 200)], GELEIRA: [("gruta_de_cristal", 220)],
}
HOUSE_CHANCE = 6
LANDMARK_CHANCE = 10
SHORE_CHANCE = 14


def residents(species: list[tuple[str, int, int]]) -> list[dict]:
    return [{"ticker": "vox:structure_ambient_spawn", "mob_species": f"core:{name}", "mean_interval_seconds": float(seconds), "max_nearby": maximum} for name, seconds, maximum in species]


def write_place(plan: Blueprint, name: str, ground: str, turn: int, tags: list[str], species: list[tuple[str, int, int]], fit: dict | None) -> None:
    plan.settle(ground)
    plan = plan.trimmed().turned(turn)
    fields: dict = {"tags": tags, "carve_air": True}
    if fit:
        fields["terrain_fit"] = fit
    if "ruin" in tags:
        fields["weathering"] = True
    if species:
        fields["random_tickers"] = residents(species)
    plan.write(name, **fields)


def write_houses() -> None:
    for name, (build, theme_names, species) in HOUSES.items():
        on_stilts = build is fisher_hut
        for turn, theme_name in enumerate(theme_names):
            theme = THEMES[theme_name]
            write_place(build(theme), f"{name}_{theme_name}", "gravel" if on_stilts else theme.ground, turn, ["home"], species, None if on_stilts else LEVEL_GROUND)


def write_landmarks() -> None:
    for name, build in LANDMARKS.items():
        for turn, theme_name in enumerate(LANDMARK_THEMES[name]):
            theme = THEMES[theme_name]
            write_place(build(theme), f"{name}_{theme_name}", theme.ground, turn, LANDMARK_TAGS.get(name, ["landmark"]), LANDMARK_RESIDENTS.get(name, []), LEVEL_GROUND)


def shared_chance(names: list[str], total: int, heights: tuple[int, int]) -> list[dict]:
    portions = [total // len(names) + (index < total % len(names)) for index in range(len(names))] if names else []
    return [{"structure": name, "chance_per_mille": max(1, portion), "min_terrain_y": heights[0], "max_terrain_y": heights[1]} for name, portion in zip(names, portions)]


def structures_by_biome() -> dict[str, list[dict]]:
    result: dict[str, list[dict]] = {}
    for biome, (houses, landmarks) in BIOME_PLACES.items():
        result[biome] = shared_chance(houses, HOUSE_CHANCE, ANY_LAND_HEIGHT) + shared_chance(landmarks, LANDMARK_CHANCE, ANY_LAND_HEIGHT)
    for biome, (names, heights) in SHORE_HOUSES.items():
        result.setdefault(biome, []).extend(shared_chance(names, SHORE_CHANCE, heights))
    for biome, areas in LARGE_AREAS.items():
        for name, chance in areas:
            result[biome] += shared_chance([name], chance, ANY_LAND_HEIGHT)
    return result


def write_structures() -> dict[str, list[dict]]:
    write_houses()
    write_landmarks()
    write_villages(THEMES["prado"], THEMES["floresta"], THEMES["fadas"])
    write_dungeons()
    write_castles(THEMES["cerejeira"], THEMES["floresta"])
    return structures_by_biome()
