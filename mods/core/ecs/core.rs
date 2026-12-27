use crate::components::bat_flight_ai::FlightAi;
use crate::components::torch_fuel::TorchFuel;
use vox_mod_sdk::{App, BlockBrokenMessage, DynamicVoxelLight, LastSimulatedTick, MobBrainOverride, MobSpeciesId, MobVitals, RandomMobTickMessage, RandomStructureTickMessage, RandomSurfaceTickMessage, Stage, StructureVoxelBrokenMessage, Transform, VoxelPosition, export_mod, log};

mod components {
    pub(crate) mod bat_flight_ai;
    pub(crate) mod torch_fuel;
}

mod shared {
    pub(crate) mod common;
    pub(crate) mod nature;
}

mod systems {
    pub(crate) mod animal_friendships;
    pub(crate) mod cacto_block_break;
    pub(crate) mod cacto_structure_break;
    pub(crate) mod cana_event;
    pub(crate) mod domestic_company;
    pub(crate) mod fairy_blooms;
    pub(crate) mod falling_canopy;
    pub(crate) mod forest_replanting;
    pub(crate) mod fruit_foraging;
    pub(crate) mod gnome_gardeners;
    pub(crate) mod herd_rivalry;
    pub(crate) mod hive_defense;
    pub(crate) mod mushroom_folk_patrol;
    pub(crate) mod old_tree_death;
    pub(crate) mod pollination;
    pub(crate) mod print_torch_value;
    pub(crate) mod sacred_guardian;
    pub(crate) mod seed_carriers;
    pub(crate) mod soil_succession;
    pub(crate) mod torch_fuel_tick;
}

fn init(app: &mut App) {
    app.register_component::<DynamicVoxelLight>();
    app.register_component::<FlightAi>();
    app.register_component::<LastSimulatedTick>();
    app.register_component::<TorchFuel>();
    app.register_component::<VoxelPosition>();
    app.register_component::<MobBrainOverride>();
    app.register_component::<MobSpeciesId>();
    app.register_component::<MobVitals>();
    app.register_component::<Transform>();
    app.register_message::<BlockBrokenMessage>();
    app.register_message::<RandomMobTickMessage>();
    app.register_message::<RandomStructureTickMessage>();
    app.register_message::<RandomSurfaceTickMessage>();
    app.register_message::<StructureVoxelBrokenMessage>();
    app.on_event::<BlockBrokenMessage>().for_blocks(&["core:cactus_bottom", "core:cactus_top"]).run(systems::cacto_block_break::cacto_block_break_system);
    app.on_event::<StructureVoxelBrokenMessage>().for_structure("core:cacto").run(systems::cacto_structure_break::cacto_structure_break_system);
    app.on_event::<BlockBrokenMessage>().for_block("core:cana").run(systems::cana_event::cana_event_system);
    app.on_event::<RandomMobTickMessage>().for_mob_tag("songbird").for_mob_tag("firefly").run(systems::animal_friendships::animal_friendships_system);
    app.on_event::<RandomMobTickMessage>().for_mob_tag("domestic").run(systems::domestic_company::domestic_company_system);
    app.on_event::<RandomMobTickMessage>().for_mob_tag("fairy").run(systems::fairy_blooms::fairy_blooms_system);
    app.on_event::<BlockBrokenMessage>().for_block_tag("log").run(systems::falling_canopy::falling_canopy_system);
    app.on_event::<RandomMobTickMessage>().for_mob_tag("spirit").run(systems::forest_replanting::forest_replanting_system);
    app.on_event::<RandomMobTickMessage>().for_mob_tag("seed_carrier").for_mob_tag("herbivore").run(systems::fruit_foraging::fruit_foraging_system);
    app.on_event::<RandomMobTickMessage>().for_mob_tag("villager").run(systems::gnome_gardeners::gnome_gardeners_system);
    app.on_event::<RandomMobTickMessage>().for_mob_tag("rival").run(systems::herd_rivalry::herd_rivalry_system);
    app.on_event::<BlockBrokenMessage>().for_block("core:colmeia_de_palha").run(systems::hive_defense::hive_defense_system);
    app.on_event::<RandomMobTickMessage>().for_mob_tag("mushroom_folk").run(systems::mushroom_folk_patrol::mushroom_folk_patrol_system);
    app.on_event::<RandomStructureTickMessage>().for_structure_tag("tree").run(systems::old_tree_death::old_tree_death_system);
    app.on_event::<RandomMobTickMessage>().for_mob_tag("pollinator").run(systems::pollination::pollination_system);
    app.on_event::<StructureVoxelBrokenMessage>().for_structure_tag("sacred").run(systems::sacred_guardian::sacred_guardian_system);
    app.on_event::<RandomMobTickMessage>().for_mob_tag("seed_carrier").run(systems::seed_carriers::seed_carriers_system);
    app.on_event::<RandomSurfaceTickMessage>().for_block("core:terra").for_block("core:grama").for_block_tag("ruin_stone").run(systems::soil_succession::soil_succession_system);
    app.add_system(Stage::FixedVerySlow, systems::print_torch_value::print_torch_value);
    app.add_system(Stage::FixedSlow, systems::torch_fuel_tick::torch_fuel_tick_system);
    log::info("core: modulo ECS inicializado");
}

export_mod!(init);
