# river-terraces — Plano

## 1. Objetivo

Rios em encosta seguram água: o leito é escavado em patamares planos, separados por soleiras, em vez de virar poças isoladas.

## 2. Escopo

- Divisão dos rios em patamares sobre a grade hidrológica das 16 regiões, inclusive nas emendas entre regiões.
- Soleira onde um patamar encontra outro mais baixo, o mar ou um lago.

### Não escopo

- Queda d'água visível entre patamares.
- Água além de 1024 blocos da origem (`BLK-61`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `voxel_river_terraces.rs`, `voxel_gpu_uploads.rs`, `lib.rs`.
- **Estruturas, componentes e interfaces**: `terrace_river_beds(tiles, sea_level, sample_height) -> Vec<Arc<HydroTile>>`, executado depois de gerar os tiles e antes do envio à GPU. Só `river_bed_y` e `water_surface_y` mudam; o formato de `HydroTileSample` e os shaders continuam iguais.
- **Invariantes e limites**:
  - O nível de um patamar nunca passa do terreno mais baixo ao redor dele, nem fica abaixo do mar.
  - Texel vizinho de nível mais baixo vira soleira, com o topo do leito em `nível - 1`.
  - Rio ao lado de lago mais alto vira soleira no nível do lago, para não drená-lo.
  - Profundidade de 1 a 3 voxels, para a interpolação entre texels não rebaixar a soleira.

## 4. Fases

- **Fase 1 — Leito em patamares (`RVT-01`..`RVT-02`)**: cálculo e integração.
- **Fase 2 — Fechamento (`RVT-03`)**: conferência no jogo e custo.

## 5. Critérios de Aceite

1. `cargo test --workspace` verde.
2. Mais de 60% das colunas de rio com água no mundo gerado, sem água pendurada.
3. Terreno da CPU igual ao da GPU nos chunks conferidos.
4. `0 VUIDs` e captura Tracy sem regressão de quadro.
