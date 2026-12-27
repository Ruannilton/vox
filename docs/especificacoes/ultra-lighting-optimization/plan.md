# ultra-lighting-optimization — Plano

## 1. Objetivo

Reduzir o tempo de GPU da iluminação do nível Ultra sem mudar a imagem. Linha de base (0.1.153, RTX 3050 Laptop, 1280×720, médias da captura `consumo_b`): luz direta 1,13 ms, luz global 1,73 ms, `Composite` 0,71 ms. Alvo: 1,9 a 2,2 ms de iluminação (hoje 2,86 ms), confirmado por medição a cada fase.

## 2. Escopo

- Leituras do G-buffer, contas dos filtros e travessia dos raios (fase 1).
- Luz direta só nos blocos de 8×8 pixels alcançados por alguma luz, e um raio de sombra por luz e pixel em vez de dois (fase 2).
- Raio de visibilidade do ReSTIR GI espacial em fila compacta (fase 3).
- Protótipo do filtro de luz global em meia resolução e do atalho do `Composite`, com comparação de imagens (fase 4). Só entra na `main` com aprovação do Ruan.

### Não escopo

- Agrupamento de raios por direção: ganho incerto.
- Dispatch indireto de `light_grid_count` e `light_grid_scatter`: custam 0,05 ms somados.
- Async compute, segundo rebote pelo Surface Cache.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `render_graph_bridge.rs`, `voxel_rt.rs`, `voxel_types.rs`, `vulkan/context.rs`; `entity_light.slang`, `wavefront_pt.slang`, `rt.slang`, `lib/ray_intersection.slang`, `lib/voxel_grid.slang`, `lib/gbuffer_guides.slang`, `lib/restir_reservoir.slang`, `lib/bindings.slang`.
- **G-buffer**: `guide_normal_block`, `prev_guide_normal_block` e `albedo_roughness` são `SAMPLED_IMAGE` em `SHADER_READ_ONLY_OPTIMAL`. Quando a luz direta ou a global estão desligadas, o `Composite` recebe `RenderTargets::inactive_lighting` (1×1).
- **Travessia**: o bit do brick em `HEAVY_BRICK_WORD_BASE` decide se um voxel não opaco pode ser atingido por raio; sem ele, o bloco não é lido.
- **Atividade por bloco de tela**: `RtGlobals.di_tile_activity_address` aponta para um buffer transiente com uma word por bloco de 8×8. Bit 0: algum reservatório com luz; bit 1: alguma radiância depois do passe espacial. O passe espacial roda se houver bit 0 a até 2 blocos (raio de 10 pixels) e o à-trous se houver bit 1 a até 1 bloco (alcance de 7 pixels). Blocos inativos gravam zero, então nenhum outro passe muda.
- **Visibilidade no reservatório de luz direta**: `packed_sample` usa os bits 0..29. Bit 30: o pixel testou esta luz no quadro e ela está ocluída; bit 31: testou e está visível. O histórico ignora os dois bits.
- **Fila de visibilidade espacial da GI**: `wf_shadow_queue` é reutilizada depois de `wf_shadow_traverse`; o contador é a word 3 de `wf_counters`. Se o raio for bloqueado, o reservatório do centro é restaurado de `gi_reservoirs_temp`.

## 4. Fases

- **Fase 1 — Sem mudança de imagem (`ULO-01`..`ULO-03`)**.
- **Fase 2 — Luz direta (`ULO-04`..`ULO-05`)**.
- **Fase 3 — Visibilidade da luz global (`ULO-06`)**.
- **Fase 4 — Protótipos que mudam a imagem (`ULO-07`..`ULO-08`)**: só preparação e comparação.
- **Fase 5 — Medição e documentação (`ULO-09`..`ULO-10`)**.

## 5. Critérios de Aceite

1. `tools/sim/lighting_shader_check.py` compara os shaders reais com os da `main`: raios idênticos e imagem igual até erro de arredondamento nas fases 1 a 3.
2. Testes do workspace verdes, `spirv-val` sem erro novo.
3. `0 VUIDs` com sincronização e `untracked_frees = 0`.
4. Captura Tracy por fase no replay novo; fase sem ganho medido é retirada.
