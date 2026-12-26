use crate::components::bat_flight_ai::FlightAi;
use crate::components::torch_fuel::TorchFuel;
use vox_mod_sdk::{App, BlockBrokenMessage, DynamicVoxelLight, LastSimulatedTick, Stage, StructureVoxelBrokenMessage, VoxelPosition, export_mod, log};

mod components {
    pub(crate) mod bat_flight_ai;
    pub(crate) mod torch_fuel;
}

mod shared {
    pub(crate) mod common;
}

mod systems {
    pub(crate) mod cacto_block_break;
    pub(crate) mod cacto_structure_break;
    pub(crate) mod cana_event;
    pub(crate) mod print_torch_value;
    pub(crate) mod torch_fuel_tick;
}

fn init(app: &mut App) {
    app.register_component::<DynamicVoxelLight>();
    app.register_component::<FlightAi>();
    app.register_component::<LastSimulatedTick>();
    app.register_component::<TorchFuel>();
    app.register_component::<VoxelPosition>();
    app.register_message::<BlockBrokenMessage>();
    app.register_message::<StructureVoxelBrokenMessage>();
    app.on_event::<BlockBrokenMessage>().for_blocks(&["core:cactus_bottom", "core:cactus_top"]).run(systems::cacto_block_break::cacto_block_break_system);
    app.on_event::<StructureVoxelBrokenMessage>().for_structure("core:cacto").run(systems::cacto_structure_break::cacto_structure_break_system);
    app.on_event::<BlockBrokenMessage>().for_block("core:cana").run(systems::cana_event::cana_event_system);
    app.add_system(Stage::FixedVerySlow, systems::print_torch_value::print_torch_value);
    app.add_system(Stage::FixedSlow, systems::torch_fuel_tick::torch_fuel_tick_system);
    log::info("core: modulo ECS inicializado");
}

export_mod!(init);
