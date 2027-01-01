# streaming-hitch-and-vram — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: claude/project-thread-1jn1al
- **Atualizado em**: 2027-01-01 04:30
- **Próximo passo**: CI da SHV-11 e repetir no PC o replay de terra e a escavação depois do teleporte
- **Bloqueios e achados**: na comparação, a água parada virava páginas densas em cadeia. Ao passar de 192 das 256 páginas, o descarte e a recarga acordavam tudo de novo, e cada simulação passava de 80 ms. A `main` tem o mesmo defeito; a carga antecipada do terreno o faz aparecer antes. Pico das filas: 11,1% do teto no full, 3,8% no coarse. `--validation` não liga a validação de sincronização (usar `VK_LAYER_VALIDATE_SYNC=1`)

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Build e testes só no GitHub Actions; no PC do Ruan, só a build da comparação.

---

## Fase 1 — Terreno antes da água

- [x] **SHV-01 — Dar uma vaga própria à escavação**
  - **Depende de**: —
  - **Escopo**: `voxel_hydrology_stream.rs` e `voxel_river_terraces.rs`: estágios independentes, prioridade por distância, descarte pela câmera atual.
  - **Validação**: testes `hydrology_` no CI, incluindo escavação concluída com a água de outro bloco em curso.

- [x] **SHV-02 — Subir a prioridade dos planos de estruturas grandes**
  - **Depende de**: —
  - **Escopo**: `voxel_large_areas.rs`: `Simulation` nos dois envios.
  - **Validação**: testes de `voxel_large_areas` no CI.

## Fase 2 — Geração sem cópia espalhada

- [x] **SHV-03 — Simular a cópia e os atalhos**
  - **Depende de**: —
  - **Escopo**: `tools/sim/mirror_export_sim.py`.
  - **Validação**: `python tools/sim/mirror_export_sim.py`.

- [x] **SHV-04 — Mover a cópia do mirror para `export_mirror`**
  - **Depende de**: `SHV-03`
  - **Escopo**: `voxel.slang`, `worldgen_chunk.slang`, `worldgen_underground.slang`; pipeline em `voxel_gpu*.rs`; passe, barreiras e zona `ExportMirror` em `voxel_worker.rs`.
  - **Validação**: shaders compilados no CI; no PC, `--validate-surface-readback` e 0 VUIDs.

- [x] **SHV-05 — Sair cedo em minérios e decoração**
  - **Depende de**: `SHV-03`
  - **Escopo**: `worldgen_underground.slang`.
  - **Validação**: simulador; no PC, chunks iguais aos da `main`.

## Fase 3 — VRAM

- [x] **SHV-06 — Remover `special_voxel_records`**
  - **Depende de**: —
  - **Escopo**: shaders, `voxel_types.rs`, `voxel_gpu*.rs`, `render_graph_bridge`, `config.rs`, simulador e documentação.
  - **Validação**: nenhuma referência no código; CI verde.

- [x] **SHV-07 — Medir o uso das filas de desenho**
  - **Depende de**: —
  - **Escopo**: leitura dos contadores por quadro, plots `work_items_full` e `work_items_coarse`, aviso único no log.
  - **Validação**: plots na captura Tracy.

- [x] **SHV-08 — Pôr teto nas filas**
  - **Depende de**: `SHV-07`
  - **Escopo**: `config.rs`, `constants.slang`, `culling.slang`, `render.slang`, `lod.slang`, `voxel_hiz.rs`.
  - **Validação**: teste de configuração no CI; pico medido até metade do teto.

## Fase 4 — Fechamento

- [x] **SHV-09 — Atualizar a documentação**
  - **Depende de**: `SHV-08`
  - **Escopo**: especificação raiz, backlog, arquitetura, manual técnico e referências do `docs/obsidian`.
  - **Validação**: links e nomes conferidos por busca.

- [ ] **SHV-10 — Comparar com a `main` 0.1.265 no PC**
  - **Depende de**: `SHV-08`
  - **Escopo**: capturas alternadas das duas versões, com os mesmos replays e configurações.
  - **Validação**: critérios 3 e 4 do plano.

- [ ] **SHV-11 — Manter parada a água que já está em equilíbrio**
  - **Depende de**: `SHV-01`
  - **Escopo**: `voxel_fluid.rs`, `voxel_fluid_worker.rs`, `voxel_worker.rs`: vizinho não carregado lido da água gerada ou adormecida, recarga sem acordar, edição que não muda a solidez não avisa a água.
  - **Validação**: testes de `voxel_fluid` no CI; no PC, passo de fluido do replay de terra no nível da `main` e vala cheia depois do teleporte.
