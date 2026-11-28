import common;
#include "./lib/FastNoiseLite.slang"

// ----------------------------------------------------------------------------
// VS-27 (ADR-LOD1): worldgen compartilhado entre a geração full (voxel.slang)
// e a geração coarse (lod.slang) — mesma função, mesma sequência de ruído.
// ----------------------------------------------------------------------------

uint wang_hash(uint a) {
    a = (a ^ 61u) ^ (a >> 16);
    a = a + (a << 3);
    a = a ^ (a >> 4);
    a = a * 0x27d4eb2du;
    a = a ^ (a >> 15);
    return a;
}

bool plant_spawns(int world_x, int world_z) {
    uint h = wang_hash(wang_hash(uint(world_x)) ^ uint(world_z));
    return h % 1000u < 100u; // 10% das colunas
}

static const uint BIOME_FLAG_PERMITE_PLANTAS = 1u;

uint biome_seed_warp_x(uint semente)   { return semente ^ 0x9E3779B9u; }
uint biome_seed_warp_z(uint semente)   { return semente ^ 0x85EBCA6Bu; }
uint biome_seed_temperatura(uint semente) { return semente + 101u; }
uint biome_seed_umidade(uint semente)  { return semente + 202u; }
uint biome_seed_camada(uint semente, uint bioma, uint camada) {
    return semente ^ ((bioma + 1u) * 0x27D4EB2Du) ^ ((camada + 1u) * 0x165667B1u);
}

float smoothstep_transicao(float limiar, float x) {
    float t = clamp((x - limiar) / (0.0 - limiar), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

int biome_noise_type(uint tipo) {
    switch (tipo) {
    case 1u:  return FNL_NOISE_PERLIN;
    case 2u:  return FNL_NOISE_CELLULAR;
    default:  return FNL_NOISE_OPENSIMPLEX2;
    }
}

float biome_altura(BiomeDefinition def, uint bioma_index, uint semente, float2 pos) {
    float altura = def.altura_base;
    for (uint l = 0; l < def.layer_count; l++) {
        uint camada_global = def.layer_start + l;
        BiomeNoiseLayer camada = biome_noise_layers[camada_global];
        fnl_state fnl = fnlCreateState(int(biome_seed_camada(semente, bioma_index, camada_global)));
        fnl.noise_type = biome_noise_type(camada.tipo);
        fnl.frequency = camada.frequencia;
        fnl.octaves = int(camada.oitavas);
        float valor = fnlGetNoise2D(fnl, pos.x, pos.y) * camada.amplitude;
        altura += (camada.operacao == 1u) ? -valor : valor;
    }
    return altura;
}

// Altura e bioma primário de uma coluna mundial (x,z) — mesma matemática do
// generate_voxels (warp → clima → bioma primário → altura com blending).
void worldgen_column(int world_x, int world_z, out uint out_height, out uint out_biome_index) {
    BiomeGlobals g = biome_globals[0];

    float2 pos = float2(float(world_x), float(world_z)) + g.offset_mundial;

    fnl_state warp_x = fnlCreateState(int(biome_seed_warp_x(g.semente)));
    warp_x.noise_type = FNL_NOISE_OPENSIMPLEX2;
    fnl_state warp_z = fnlCreateState(int(biome_seed_warp_z(g.semente)));
    warp_z.noise_type = FNL_NOISE_OPENSIMPLEX2;
    pos += float2(fnlGetNoise2D(warp_x, pos.x, pos.y),
                  fnlGetNoise2D(warp_z, pos.x, pos.y)) * g.forca_distorcao;

    fnl_state fnl_t = fnlCreateState(int(biome_seed_temperatura(g.semente)));
    fnl_t.noise_type = FNL_NOISE_OPENSIMPLEX2;
    fnl_t.frequency = g.frequencia_temperatura;
    fnl_state fnl_h = fnlCreateState(int(biome_seed_umidade(g.semente)));
    fnl_h.noise_type = FNL_NOISE_OPENSIMPLEX2;
    fnl_h.frequency = g.frequencia_umidade;
    float2 clima = float2(fnlGetNoise2D(fnl_t, pos.x, pos.y),
                          fnlGetNoise2D(fnl_h, pos.x, pos.y));

    uint prim = 0u;
    float dist_prim = 1e30;
    for (uint i = 0; i < g.num_biomas; i++) {
        float d = distance(clima, biome_definitions[i].centro_climatico);
        if (d < dist_prim) { dist_prim = d; prim = i; }
    }

    float altura_acc = 0.0;
    float peso_acc = 0.0;
    for (uint i = 0; i < g.num_biomas; i++) {
        float s = smoothstep_transicao(g.limiar_transicao, distance(clima, biome_definitions[i].centro_climatico) - dist_prim);
        if (s > 0.0) {
            altura_acc += s * biome_altura(biome_definitions[i], i, g.semente, pos);
            peso_acc += s;
        }
    }
    float altura_f = altura_acc / peso_acc;

    out_height = uint(clamp(floor(altura_f + 0.5), 1.0, 32767.0));
    out_biome_index = prim;
}

// Bloco de um voxel mundial dado o bioma/altura da coluna — mesma seleção do
// generate_voxels (planta, profundo, subsuperfície, superfície, ar).
uint worldgen_block_at(BiomeDefinition biome, uint height, int3 voxel_world_position) {
    uint block_id = 0;
    int profundidade = int(min(biome.profundidade_subsuperficie, 65536u));
    int y = voxel_world_position.y;
    if (y > int(height)) {
        if (y == int(height) + 1
            && (biome.flags & BIOME_FLAG_PERMITE_PLANTAS) != 0u
            && plant_spawns(voxel_world_position.x, voxel_world_position.z)) {
            block_id = 4; // planta
        }
    } else if (y <= int(height) - profundidade) {
        block_id = biome.bloco_profundo;
    } else if (y < int(height)) {
        block_id = biome.bloco_subsuperficie;
    } else {
        block_id = biome.bloco_superficie;
    }
    return block_id;
}
