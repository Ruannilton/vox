# engine-quick-wins — Plano

## 1. Objetivo

Reduzir o tempo de abertura depois de mudanças no worldgen (22,5 s de ligação medidos na 0.1.108), o custo da validação do Vulkan no uso diário (24% a 36% dos quadros no percurso de teste) e a travada do teleporte (41 a 50 ms na sincronização do ECS), sem mudar nada do que os mods usam.

## 2. Escopo

- Ligação do worldgen com um `slangc` por ponto de entrada, em paralelo e com `-O1`, e cache por ponto de entrada.
- Validação do Vulkan ativada só pela opção `--validation`, mantida nas capturas e na suíte E2E.
- Busca de mobs feita uma vez por lote de chunks descarregados.

### Não escopo

- Demais itens do relatório de otimização (rastreio de RAM, cache dos geradores WASM, pico de GPU depois do teleporte).
- Mudanças em ABI WASM, `.vmod`, `.vpack` ou no contrato Slang do worldgen.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `crates/vox-engine/src/{slang_linker.rs,voxel_gpu.rs,voxel_gpu_pipelines.rs,cli.rs,ecs.rs,mob.rs,vulkan/context.rs}`, `crates/vox-app/src/voxapp/engine_state.rs`, `tests/e2e_vs34/common.py`, `.agents/skills/vox-performance-analysis/`.
- **Estruturas, componentes e interfaces**:
  - `WorldgenEntryPoint` (`Columns2d`, `GenerateVoxels`, `LodGenerate`, `ProbeColumns`), com o arquivo Slang de origem e o nome do ponto de entrada.
  - `WorldgenLinkOutput::spirv_modules`: SPIR-V de cada `WorldgenEntryPoint`, no lugar de `spirv_bytes`.
  - Cache: `bin/cache/worldgen/worldgen_<hash>_<ponto de entrada>.spv`; só o que faltar é compilado.
  - `CliOptions::validation: bool` (`--validation`) e parâmetro correspondente em `GpuContext::create`.
  - `MobChunkIndex`: mobs por chunk, montado com uma consulta quando o lote tem chunk descarregado e atualizado conforme o lote cria mobs.
- **Invariantes e limites**:
  - O linker continua sendo executado na abertura, porque os mods trazem geradores Slang próprios.
  - `VOX_SHADER_DEBUG=1` continua usando `-g2 -O0`.
  - A ordem de eventos de chunk vista pelos mods (`MESSAGE_CHUNK_UNLOADED`, `MESSAGE_CHUNK_LOADED`) não muda.
  - Um chunk descarregado e carregado no mesmo lote guarda e devolve os mobs como antes.
  - `VK_LOADER_LAYERS_DISABLE` continua valendo mesmo com `--validation`.

## 4. Fases

- **Fase 1 — Implementação (`QWN-01`..`QWN-03`)**: as três mudanças, com testes unitários.
- **Fase 2 — Validação e documentação (`QWN-04`..`QWN-05`)**: testes, medições e documentação.

## 5. Critérios de Aceite

1. `cargo test --workspace` (com e sem `--features tracy`) verde com 0 warnings.
2. Cada SPIR-V do worldgen aprovado por `spirv-val --target-env vulkan1.4`.
3. Terreno gerado com `-O1` idêntico ao gerado com `-O3`.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy com a sincronização do ECS no teleporte menor que os 41 a 50 ms anteriores.
