# biome-tint — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-lobe0s` (as quatro features na mesma branch, a pedido do Ruan)
- **Atualizado em**: 2026-12-27
- **Próximo passo**: falta compilar e testar o código já juntado com a `main` 0.1.168 (com o Ruan), conferir no jogo e medir (Tracy, `0 VUIDs`, custo de GPU)
- **Bloqueios e achados**: Código completo. Tons são multiplicadores de 0 a 2 (1 = neutro), no `.vpack` v15. Pipeline de geração próprio de um mod (sem paridade na CPU) fica sem tom por bioma.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Formato

- [ ] **BTN-01 — Ler `atmosphere` e `biome_tint`**
  - **Depende de**: —
  - **Escopo**: Empacotador Odin, `vox-vpack`, `BlockDefinition` em Rust e em Slang.
  - **Validação**: `python tools/sim/pack_sim.py` e `vox test vpack`: ida e volta e pacote antigo.

## Fase 2 — Mapa

- [ ] **BTN-02 — Gerar o mapa de biomas em segundo plano**
  - **Depende de**: `BTN-01`
  - **Escopo**: `voxel_biome_map.rs`: thread, grade toroidal, faixas incrementais, mistura e zona Tracy `biome_map_build`.
  - **Validação**: `vox test voxel_biome_map` e simulação `tools/sim/biome_map_sim.py` de caminhada e teleporte.

- [ ] **BTN-03 — Enviar o mapa à GPU**
  - **Depende de**: `BTN-02`
  - **Escopo**: Staging por quadro em voo, limite de texels por quadro, liberação na timeline e paridade de VRAM.
  - **Validação**: `--validation --full-teardown`: `0 VUIDs` e `untracked_frees = 0`.

## Fase 3 — Desenho

- [ ] **BTN-04 — Aplicar o tom em todos os caminhos**
  - **Depende de**: `BTN-03`
  - **Escopo**: `lib/biome_tint.slang` nos shaders listados no plano.
  - **Validação**: `spirv-val --target-env vulkan1.4`; captura com o mesmo tom no limite entre full e coarse.

- [ ] **BTN-05 — Aplicar os tons de céu e água**
  - **Depende de**: `BTN-04`
  - **Escopo**: Mistura dos biomas em volta da câmera no `SkyState` e em `fluid_render.slang`.
  - **Validação**: Caminhada entre 3 biomas sem degrau de cor.

## Fase 4 — Autoria

- [ ] **BTN-06 — Editar no Mod Studio**
  - **Depende de**: `BTN-01`
  - **Escopo**: Campos de cor na aba Biomas e tom na aba Blocos, seguindo `tools/vox-mod-studio/AGENTS.md`.
  - **Validação**: Abrir, salvar e reabrir o `core` sem perda.

- [ ] **BTN-07 — Dar atmosfera aos biomas do `core`**
  - **Depende de**: `BTN-04`, `BTN-05`
  - **Escopo**: Valores em `mods/core/biomes/`, textura de `grama` em tom neutro e máscara lateral.
  - **Validação**: Capturas de todos os biomas aprovadas pelo Ruan.

## Fase 5 — Fechamento

- [ ] **BTN-08 — Medir no PC e documentar**
  - **Depende de**: `BTN-06`, `BTN-07`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName biome-tint` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
