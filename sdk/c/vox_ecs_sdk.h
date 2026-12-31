#ifndef VOX_ECS_SDK_H
#define VOX_ECS_SDK_H

#include <stdint.h>
#include <stddef.h>

#define VOX_ECS_ABI_VERSION 1u
#define VOX_ECS_MAX_QUERY_COLUMNS 16u

#define VOX_COL_READ 0u
#define VOX_COL_WRITE 1u
#define VOX_COL_WITH 2u
#define VOX_COL_WITHOUT 3u

#define VOX_STAGE_FIXED_EVERY_TICK 0u
#define VOX_STAGE_FIXED_FAST 1u
#define VOX_STAGE_FIXED_MEDIUM 2u
#define VOX_STAGE_FIXED_SLOW 3u
#define VOX_STAGE_FIXED_VERY_SLOW 4u
#define VOX_STAGE_FIXED_CUSTOM_INTERVAL 5u
#define VOX_STAGE_POST_FIXED 6u

#define VOX_CMD_SPAWN 1u
#define VOX_CMD_DESPAWN 2u
#define VOX_CMD_INSERT 3u
#define VOX_CMD_REMOVE 4u
#define VOX_CMD_EMIT_MESSAGE 5u
#define VOX_CMD_QUEUE_VOXEL_EDIT 6u
#define VOX_CMD_SPAWN_MOB 7u

#define VOX_TARGET_REAL 0u
#define VOX_TARGET_TEMP 1u

#define VOX_INVALID_BLOCK_ID 0xFFFFFFFFu
#define VOX_INVALID_STRUCTURE_ID 0xFFFFFFFFu
#define VOX_INVALID_ENTITY_BITS 0ull

#define VOX_ECS_EXPORT(name) __attribute__((export_name(#name)))
#define VOX_COMPONENT_DYNAMIC_VOXEL_LIGHT "vox:dynamic_voxel_light"

typedef struct {
    float intensity_scale;
    float range_scale;
    float flicker_boost;
    uint32_t active;
} VoxDynamicVoxelLight;

typedef struct {
    uint32_t component_handle;
    uint32_t mode;
} VoxColumnAccess;

typedef struct {
    float dt;
    float fixed_delta_seconds;
    double elapsed_seconds;
    uint64_t tick;
    uint64_t world_seed;
} VoxFrameHeader;

typedef struct {
    uint32_t offset;
    uint32_t stride;
    uint32_t access_mode;
    uint32_t reserved;
} VoxBatchColumnDesc;

typedef struct {
    uint32_t entity_count;
    uint32_t column_count;
    uint32_t entities_offset;
    uint32_t event_bytes_len;
    VoxBatchColumnDesc columns[VOX_ECS_MAX_QUERY_COLUMNS];
} VoxBatchHeader;

typedef struct {
    uint8_t opcode;
    uint8_t target_kind;
    uint16_t reserved;
    uint32_t component_or_message_handle;
    uint64_t target_entity;
    uint32_t payload_len;
    uint32_t padding;
} VoxCommandHeader;

typedef struct {
    uint64_t species_name_hash;
    float position[3];
    float yaw_radians;
    float age_seconds;
    uint32_t reserved;
} VoxSpawnMobParams;

typedef struct {
    uint32_t structure_id;
    uint32_t instance_index;
    uint32_t instance_generation;
    uint32_t rotation_yaw;
    int32_t anchor_x;
    int32_t anchor_y;
    int32_t anchor_z;
    uint32_t reserved;
} VoxStructureLifecycleMessage;

typedef struct {
    uint32_t structure_id;
    uint32_t instance_index;
    uint32_t instance_generation;
    uint32_t rotation_yaw;
    int32_t anchor_x;
    int32_t anchor_y;
    int32_t anchor_z;
    int32_t voxel_x;
    int32_t voxel_y;
    int32_t voxel_z;
    uint32_t old_block_id;
    uint32_t new_block_id;
} VoxStructureVoxelEventMessage;

__attribute__((import_module("engine"), import_name("register_component")))
extern uint32_t vox_register_component(const char *name_ptr, uint32_t name_len, uint32_t size, uint32_t align);

__attribute__((import_module("engine"), import_name("register_system")))
extern void vox_register_system(
    uint32_t system_id,
    uint32_t stage_id,
    uint32_t tick_period,
    uint32_t tick_phase,
    uint32_t wants_entity,
    const VoxColumnAccess *cols_ptr,
    uint32_t cols_len,
    const uint32_t *msg_reads_ptr,
    uint32_t msg_reads_len
);

__attribute__((import_module("engine"), import_name("register_message")))
extern uint32_t vox_register_message(const char *name_ptr, uint32_t name_len, uint32_t size, uint32_t align);

__attribute__((import_module("engine"), import_name("resolve_block_id")))
extern uint32_t vox_resolve_block_id(const char *name_ptr, uint32_t name_len);

__attribute__((import_module("engine"), import_name("resolve_structure_id")))
extern uint32_t vox_resolve_structure_id(const char *name_ptr, uint32_t name_len);

__attribute__((import_module("engine"), import_name("flush_commands")))
extern uint32_t vox_flush_commands(uint32_t cmd_len);

__attribute__((import_module("engine"), import_name("voxel_get_block")))
extern uint32_t vox_voxel_get_block(int32_t x, int32_t y, int32_t z);

__attribute__((import_module("engine"), import_name("voxel_get_surface_y")))
extern int32_t vox_voxel_get_surface_y(int32_t x, int32_t z, int32_t y_from);

__attribute__((import_module("engine"), import_name("voxel_get_entity")))
extern uint64_t vox_voxel_get_entity(int32_t x, int32_t y, int32_t z);

__attribute__((import_module("engine"), import_name("voxel_queue_set_block")))
extern uint32_t vox_voxel_queue_set_block(int32_t x, int32_t y, int32_t z, uint32_t block_id);

__attribute__((import_module("engine"), import_name("audio_play")))
extern uint32_t vox_audio_play(
    const char *sound_name_ptr,
    uint32_t sound_name_len,
    float x,
    float y,
    float z,
    float intensity
);

__attribute__((import_module("engine"), import_name("audio_trigger_event")))
extern uint32_t vox_audio_trigger_event(
    const char *event_name_ptr,
    uint32_t event_name_len,
    uint32_t target,
    float x,
    float y,
    float z,
    float intensity
);

__attribute__((import_module("engine"), import_name("audio_sound_id")))
extern uint32_t vox_audio_sound_id(const char *sound_name_ptr, uint32_t sound_name_len);

__attribute__((import_module("engine"), import_name("audio_zone_id")))
extern uint32_t vox_audio_zone_id(const char *zone_name_ptr, uint32_t zone_name_len);

__attribute__((import_module("engine"), import_name("particles_emit")))
extern uint32_t vox_particles_emit(
    const char *effect_name_ptr,
    uint32_t effect_name_len,
    float x,
    float y,
    float z,
    float velocity_x,
    float velocity_y,
    float velocity_z,
    uint32_t count
);

__attribute__((import_module("engine"), import_name("log_message")))
extern void vox_log_message(uint32_t level, const char *msg_ptr, uint32_t msg_len);

#endif
