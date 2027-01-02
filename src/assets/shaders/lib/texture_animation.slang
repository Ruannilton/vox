import common;

struct TextureFaceFrame {
    uint  layer;
    uint  next_layer;
    float blend;
};

uint texture_face_layer(uint packed_face) {
    return packed_face & TEXTURE_FACE_LAYER_MASK;
}

bool texture_face_is_animated(uint packed_face) {
    return (packed_face >> TEXTURE_FACE_FRAME_COUNT_SHIFT) != 0u;
}

TextureFaceFrame texture_face_frame(uint packed_face, float time_seconds) {
    uint base_layer = texture_face_layer(packed_face);
    uint frame_count = ((packed_face >> TEXTURE_FACE_FRAME_COUNT_SHIFT) & TEXTURE_FACE_FRAME_COUNT_MASK) + 1u;
    uint duration = max((packed_face >> TEXTURE_FACE_DURATION_SHIFT) & TEXTURE_FACE_DURATION_MASK, 1u);
    uint cycle = (packed_face & TEXTURE_FACE_PING_PONG_BIT) != 0u ? max(2u * frame_count - 2u, 1u) : frame_count;
    float cycle_length = float(cycle);
    float position = time_seconds * TEXTURE_ANIMATION_UNITS_PER_SECOND / float(duration);
    position -= cycle_length * floor(position / cycle_length);
    uint step = min(uint(position), cycle - 1u);
    uint next_step = step + 1u == cycle ? 0u : step + 1u;

    TextureFaceFrame result;
    result.layer = base_layer + (step < frame_count ? step : cycle - step);
    result.next_layer = base_layer + (next_step < frame_count ? next_step : cycle - next_step);
    result.blend = (packed_face & TEXTURE_FACE_BLEND_BIT) != 0u ? saturate(position - float(step)) : 0.0;
    return result;
}
