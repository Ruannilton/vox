import constants;

struct GeometryList {
    uint* state;
    uint capacity;
    uint phase;

    void prepare(uint item_count) {
        if (phase == 0u) {
            state[GEOMETRY_LIST_COUNT_WORD] = 0u;
            state[GEOMETRY_LIST_OVERFLOW_WORD] = 0u;
            state[GEOMETRY_LIST_FIRST_PHASE_WORD] = 0u;
        } else {
            state[GEOMETRY_LIST_FIRST_PHASE_WORD] = min(state[GEOMETRY_LIST_COUNT_WORD], capacity);
        }
        state[GEOMETRY_LIST_DISPATCH_WORD + 0u] = min(item_count, GEOMETRY_LIST_GROUPS_PER_ROW);
        state[GEOMETRY_LIST_DISPATCH_WORD + 1u] = (item_count + GEOMETRY_LIST_GROUPS_PER_ROW - 1u) / GEOMETRY_LIST_GROUPS_PER_ROW;
        state[GEOMETRY_LIST_DISPATCH_WORD + 2u] = 1u;
    }

    uint allocate(uint count) {
        uint first = WavePrefixSum(count);
        uint wave_count = WaveActiveSum(count);
        uint wave_first = 0u;
        if (WaveIsFirstLane() && wave_count > 0u) {
            InterlockedAdd(state[GEOMETRY_LIST_COUNT_WORD], wave_count, wave_first);
            if (wave_first + wave_count > capacity) {
                InterlockedOr(state[GEOMETRY_LIST_OVERFLOW_WORD], 1u);
            }
        }
        return first + WaveReadLaneFirst(wave_first);
    }

    uint phase_count() {
        return min(state[GEOMETRY_LIST_COUNT_WORD], capacity) - state[GEOMETRY_LIST_FIRST_PHASE_WORD];
    }

    uint* phase_commands() {
        return state + GEOMETRY_LIST_STATE_WORDS
            + phase * GEOMETRY_LIST_DRAW_MAXIMUM * GEOMETRY_LIST_COMMAND_WORDS;
    }

    void finalize_quads() {
        uint first = state[GEOMETRY_LIST_FIRST_PHASE_WORD];
        uint count = phase_count();
        uint draw_count = (count + GEOMETRY_LIST_QUADS_PER_DRAW - 1u) / GEOMETRY_LIST_QUADS_PER_DRAW;
        for (uint draw = 0u; draw < draw_count; draw++) {
            uint drawn = draw * GEOMETRY_LIST_QUADS_PER_DRAW;
            uint* command = phase_commands() + draw * GEOMETRY_LIST_COMMAND_WORDS;
            command[0u] = min(count - drawn, GEOMETRY_LIST_QUADS_PER_DRAW) * 6u;
            command[1u] = 1u;
            command[2u] = 0u;
            command[3u] = (first + drawn) * 4u;
            command[4u] = 0u;
        }
        state[GEOMETRY_LIST_DRAW_COUNT_WORD + phase] = draw_count;
    }

    void finalize_triangles() {
        uint count = phase_count();
        uint* command = phase_commands();
        command[0u] = count * 3u;
        command[1u] = 1u;
        command[2u] = state[GEOMETRY_LIST_FIRST_PHASE_WORD] * 3u;
        command[3u] = 0u;
        state[GEOMETRY_LIST_DRAW_COUNT_WORD + phase] = min(count, 1u);
    }

    uint* records() {
        return state + GEOMETRY_LIST_STATE_WORDS
            + GEOMETRY_LIST_PHASES * GEOMETRY_LIST_DRAW_MAXIMUM * GEOMETRY_LIST_COMMAND_WORDS;
    }
};

GeometryList geometry_list_at(uint64_t address, uint capacity, uint phase) {
    GeometryList list;
    list.state = (uint*)address;
    list.capacity = capacity;
    list.phase = phase;
    return list;
}

uint geometry_list_item(uint3 group_id) {
    return group_id.y * GEOMETRY_LIST_GROUPS_PER_ROW + group_id.x;
}
