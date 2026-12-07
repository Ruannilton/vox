#ifndef VOX_MOD_SDK_H
#define VOX_MOD_SDK_H

#include <stdint.h>

typedef struct {
    int32_t x;
    int32_t y;
    int32_t z;
    uint16_t block_id;
    uint16_t padding;
} EmittedVoxel;

_Static_assert(sizeof(EmittedVoxel) == 16, "EmittedVoxel deve ter exatamente 16 bytes");

#define VOX_EVENT_SPAWNED 0u
#define VOX_EVENT_VOXEL_BROKEN 1u
#define VOX_EVENT_VOXEL_REPLACED 2u
#define VOX_EVENT_TICK 3u

#define VOX_LOG_INFO 0u
#define VOX_LOG_WARN 1u
#define VOX_LOG_ERROR 2u

#define VOX_EXPORT(name) __attribute__((export_name(#name)))

__attribute__((import_module("env"), import_name("host_palette_block")))
extern uint32_t host_palette_block(const char *key_ptr, int32_t key_len);

__attribute__((import_module("env"), import_name("host_block_id")))
extern uint32_t host_block_id(const char *name_ptr, int32_t name_len);

__attribute__((import_module("env"), import_name("host_get_voxel")))
extern uint32_t host_get_voxel(int32_t world_x, int32_t world_y, int32_t world_z);

__attribute__((import_module("env"), import_name("host_param")))
extern float host_param(const char *key_ptr, int32_t key_len, float default_value);

__attribute__((import_module("env"), import_name("host_emit_voxel")))
extern void host_emit_voxel(int32_t rel_x, int32_t rel_y, int32_t rel_z, uint32_t block_id);

__attribute__((import_module("env"), import_name("host_emit_voxels_batch")))
extern void host_emit_voxels_batch(const EmittedVoxel *ptr, int32_t count);

__attribute__((import_module("env"), import_name("host_set_world_voxel")))
extern void host_set_world_voxel(int32_t world_x, int32_t world_y, int32_t world_z, uint32_t block_id);

__attribute__((import_module("env"), import_name("host_schedule_tick")))
extern void host_schedule_tick(uint32_t delay_ms);

__attribute__((import_module("env"), import_name("host_log")))
extern void host_log(uint32_t level, const char *msg_ptr, int32_t msg_len);

static inline int32_t vox_strlen(const char *text) {
    int32_t length = 0;
    while (text && text[length] != '\0') {
        length += 1;
    }
    return length;
}

static inline uint16_t vox_palette_block(const char *key) {
    return (uint16_t)host_palette_block(key, vox_strlen(key));
}

static inline uint16_t vox_block_id(const char *name) {
    return (uint16_t)host_block_id(name, vox_strlen(name));
}

static inline uint16_t vox_get_voxel(int32_t world_x, int32_t world_y, int32_t world_z) {
    return (uint16_t)host_get_voxel(world_x, world_y, world_z);
}

static inline float vox_param(const char *key, float default_value) {
    return host_param(key, vox_strlen(key), default_value);
}

static inline void vox_emit_voxel(int32_t rel_x, int32_t rel_y, int32_t rel_z, uint16_t block_id) {
    host_emit_voxel(rel_x, rel_y, rel_z, (uint32_t)block_id);
}

static inline void vox_emit_voxels_batch(const EmittedVoxel *voxels, int32_t count) {
    host_emit_voxels_batch(voxels, count);
}

static inline void vox_set_world_voxel(int32_t world_x, int32_t world_y, int32_t world_z, uint16_t block_id) {
    host_set_world_voxel(world_x, world_y, world_z, (uint32_t)block_id);
}

static inline void vox_schedule_tick(uint32_t delay_ms) {
    host_schedule_tick(delay_ms);
}

static inline void vox_log(uint32_t level, const char *message) {
    host_log(level, message, vox_strlen(message));
}

#endif
