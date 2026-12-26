use crate::components::torch_fuel::TorchFuel;
use vox_mod_sdk::{Commands, Query, Res, Time, WorldInfo, log};

pub(crate) fn print_torch_value(
    query: Query<'_, &'static TorchFuel>,
    mut commands: Commands,
    time: Res<Time>,
    world: Res<WorldInfo>,
) {
    let _ = (&mut commands, &time, &world);
    for torch_fuel in query.iter() {
        log::info(&format!(
            "core: torch_fuel remaining={:.1}/{:.1}",
            torch_fuel.remaining, torch_fuel.capacity
        ));
    }
}
