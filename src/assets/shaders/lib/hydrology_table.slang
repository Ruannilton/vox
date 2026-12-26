import lib.gpu_types;

static const uint HYDROLOGY_TILE_INVALID = 0xFFFFFFFFu;

int hydrology_region_of(int world_axis, int region_size) {
    return (world_axis >= 0) ? (world_axis / region_size) : ((world_axis - region_size + 1) / region_size);
}

int hydrology_window_axis(int region_axis, int window_side) {
    int remainder = region_axis % window_side;
    return (remainder < 0) ? (remainder + window_side) : remainder;
}

uint find_hydrology_region(HydrologyTableSlot* slots, uint window_side, int region_x, int region_z) {
    int side = int(window_side);
    if (side == 0) return HYDROLOGY_TILE_INVALID;
    int slot_index = hydrology_window_axis(region_x, side) + hydrology_window_axis(region_z, side) * side;
    HydrologyTableSlot slot = slots[slot_index];
    return (slot.region_x == region_x && slot.region_z == region_z) ? slot.tile_index : HYDROLOGY_TILE_INVALID;
}
