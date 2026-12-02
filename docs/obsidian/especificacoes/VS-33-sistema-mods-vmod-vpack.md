---
id: VS-33
titulo: Sistema de mods com namespaces, pacotes .vmod e compilação AOT .vpack
tipo: especificacao
status_spec: aprovada
status_implementacao: concluida
status_validacao: verificada
depende_de: [VS-12, VS-21, VS-22, VS-29, VS-31, VS-32]
bloqueada_por: []
requisitos: [REQ-MOD-01, REQ-MOD-02, REQ-MOD-03, REQ-MOD-04, REQ-MOD-05, REQ-MOD-06, REQ-MOD-07]
ultima_atualizacao: 2026-12-02
---

# VS-33 — Sistema de mods com namespaces, pacotes `.vmod` e compilação AOT `.vpack`

## Objetivo

Tornar a Vox Engine extensível por pacotes modulares com namespaces (`mod_id:recurso`), simplificar a autoria de blocos/malhas/biomas/emissores, introduzir compilação Ahead-of-Time em dois estágios (`vox-mod` → `.vmod` e `vox-pack` → `.vpack`) com atribuição dinâmica de IDs de bloco, e eliminar limites fixos de capacidade em CPU/GPU no runtime da engine.

## Rastreabilidade

- Decisão arquitetural: [[ADR-A2-sistema-mods-vmod-vpack|ADR-A2]] (aceita em 2026-12-02).
- Backlog atendido: `BLK-16` (desacoplar worldgen de IDs fixos) e parcela de `BLK-17` (pacotes/mods com dependências e formato binário).
- Requisitos:
  - `REQ-MOD-01`: Agrupamento de recursos em mods com namespace `mod_id:nome` e declaração de dependências.
  - `REQ-MOD-02`: Formato de autoria simplificado em diretório por mod (`mod.json` + `blocks/`, `overrides/`, `biomes/`, `emitters/`, `meshes/`, `textures/`), sem IDs numéricos manuais, com malhas built-in (`builtin:cube`, `builtin:cross`, `builtin:inset_cube`), shorthands de textura e descoberta automática de arquivos.
  - `REQ-MOD-03`: Ferramenta CLI `vox-mod` (Odin) para validar e empacotar um mod em um único arquivo binário `.vmod` com integridade CRC32.
  - `REQ-MOD-04`: Ferramenta CLI `vox-pack` (Odin) para compilar uma lista ordenada de `.vmod`s em `.vpack`, resolvendo dependências, overrides explícitos (`patch`/`replace`), colisões acidentais (erro fatal), atribuição dinâmica e determinística de IDs (`1..65535`, slot `0` = `core:air`, com suporte opcional a `--previous-idmap`), deduplicação e geração AOT de mipmaps `VS-29`.
  - `REQ-MOD-05`: Runtime da engine carregando exclusivamente `.vpack` (zero JSON, zero `stb_image`, zero mipmap gen CPU) com slices CPU e buffers Vulkan dimensionados dinamicamente pelo header do `.vpack` e paridade Tracy VRAM (`untracked_frees = 0`).
  - `REQ-MOD-06`: Desacoplamento de `worldgen.slang` do ID fixo `4` via campo `plant_block_id` em `BiomeDefinition` (48 B preservados).
  - `REQ-MOD-07`: Migração integral de `assets/` para `mods/core/` integrada ao build (`run.bat`, `run_tracy.bat`), seção `[assets]` em `vox.ini` e flag `--pack <caminho>`.

## Escopo

- Pacote compartilhado `src/vpack/` com tipos GPU-ready, formatos binários `.vmod`/`.vpack`, geradores de malha built-in, leitor `.vmesh` e gerador de mipmaps `VS-29`.
- Ferramentas `tools/vox_mod/` (`vox-mod.exe`) e `tools/vox_pack/` (`vox-pack.exe`).
- Migração do conteúdo atual para `mods/core/` (16 blocos, 5 biomas, texturas e `.vmesh`).
- Atualização de `worldgen.slang`, `gpu_types.slang`, `voxel_assets.odin`, `voxel_biomes.odin`, `voxel_gpu.odin`, `voxel_gpu_uploads.odin`, `config.odin`, `gameplay.odin`, `ui_hud.odin`, `bin/vox.ini`, `run.bat` e `run_tracy.bat`.
- Instrumentação Tracy no carregamento do `.vpack` (`vpack_load`, `vpack_validate`, `vpack_unpack`).

## Não escopo

- Shaders customizáveis de geração de terreno por bioma/mod (`BLK-43`).
- Ferramenta gráfica (GUI) para edição de blocos de `.vmod` (`BLK-44`).
- Hot-reload de `.vpack` em runtime sem reiniciar a engine.
- Compressão de disco (LZ4/Zstd) dentro do `.vpack` (reservado via campo `flags` no header).

## Dependências

- `VS-12`, `VS-21`, `VS-22`, `VS-29`, `VS-31`, `VS-32` (implementadas).
- `ADR-A2` (aceita em 2026-12-02).

## Interfaces e recursos

- **`.vmod` (VMOD v1)**: header fixo + TOC de entradas + payload com CRC32. Contém manifesto, descritores JSON validados, `.vmesh` binários e PNGs originais.
- **`.vpack` (VPCK v1)**: header fixo com contagens exatas e tabela de 20 seções alinhadas a 16 bytes + CRC32. Contém manifests, tabela de nomes `namespace:name`, arrays contíguos GPU-ready (`BlockDefinition`, `PhysicsDefinition`, `MeshTemplate`, `HeavyTemplate`, `TemplateMeshlet`, vértices/cores/triângulos/UVs, pools sparse 32³, `LightEmitterDefinition`, `BiomeGlobals`/`BiomeDefinition`/`BiomeNoiseLayer`) e cadeia completa de mipmaps RGBA8 já com flip Y.
- **Limites de formato**:
  - `block_count <= 65536` (slot `0` = `core:air`, IDs `1..65535`; alinhado com `u16` do mirror e `BLOCK_PRESENCE_WORDS = 2048`).
  - `texture_layers <= VkPhysicalDeviceLimits.maxImageArrayLayers`.
  - Dimensão uniforme das texturas `<= 256×256` (validada no `vox-pack`).
- **CLI / Config**:
  - `bin/vox.ini`: `[assets] pack=game.vpack`
  - `vox.exe --pack <caminho>`

## Cenários

### Cenário de sucesso

- **Dado** `mods/core/` e um mod adicional `mods/extra/` que adiciona novos blocos e aplica override explícito em `core:grass`.
- **Quando** executamos `vox-mod` em cada mod, `vox-pack` na ordem `[core.vmod, extra.vmod]` e iniciamos `vox.exe --pack ...`.
- **Então** todos os blocos recebem IDs únicos sem conflito, `core:grass` reflete o override, o `.vpack` carrega sem parsing JSON nem decodificação PNG, todos os biomas/plantas/luzes funcionam e o teardown fecha com `0 VUIDs` e `untracked_frees = 0`.

### Falhas e concorrência

- Colisão de `namespace:name` sem override explícito → `vox-pack` encerra com código != 0 e mensagem indicando os dois mods conflitantes.
- Override apontando para recurso inexistente ou dependência ausente → `vox-pack` encerra com código != 0.
- `.vpack` corrompido (CRC32/magic/versão/seção fora dos limites) → `vox.exe` encerra com erro fatal antes de criar janela/recursos Vulkan.
- `texture_layers` excedendo `maxImageArrayLayers` da GPU → erro fatal claro na inicialização Vulkan.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-33-AC-01 | `src/vpack` passa testes unitários de roundtrip `.vmod`/`.vpack`, CRC32, overrides (`patch`/`replace`), rejeição de colisões e >300 blocos sem teto de 256 | `odin test ./src/vpack` | Verificada: `odin test ./src/vpack` 3/3 verdes (inclui roundtrip de 320 blocos e detecção CRC32) |
| VS-33-AC-02 | `mods/core/` compila com `vox-mod` → `core.vmod` e `vox-pack` → `game.vpack` com 0 erros e gera `idmap.json` determinístico | Execução CLI `vox-mod` + `vox-pack` | Verificada: `bin/mods/core.vmod` (42 entradas, 168 KB) → `bin/game.vpack` (184 KB; 16 blocos, 5 malhas, 17 texturas 16×16 com 5 mips, 2 emissores, 5 biomas) + `bin/game.idmap.json` |
| VS-33-AC-03 | `worldgen.slang` usa `biome.plant_block_id` (sem ID `4` hardcoded) e todos os `.spv` passam `spirv-val` | `slangc` + `spirv-val` | Verificada: 10/10 `.spv` válidos em `spirv-val --target-env vulkan1.4` |
| VS-33-AC-04 | Engine carrega `.vpack` sem JSON/`stb_image`/mipgen em runtime, dimensiona buffers GPU dinamicamente e passa `odin test ./src/engine` (default e Tracy) | `odin test ./src/engine` + build | Verificada: `odin test ./src/engine` 4/4 e `-define:TRACY_ENABLE=true` 4/4; `vox.exe` default e Tracy limpos |
| VS-33-AC-05 | Mod externo de teste (novo bloco + override em `core:grass`) funciona end-to-end no `.vpack` e colisão acidental falha no `vox-pack` | Teste automatizado CLI | Verificada: mod `extra` com 300 blocos novos (total 316 blocos > 256) + override `patch` em `core:grama` + deduplicação de textura aprovados; colisão acidental rejeitada com exit code != 0 |
| VS-33-AC-06 | Replay `--exit-after-replay --full-teardown` fecha com `0 VUIDs`, `0 warnings` e `untracked_frees = 0` em todos os pools | Execução `vox.exe` com validation | Verificada: `EXIT_CODE=0`, `0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0`, `DEBUG TEXTURE PARITY OK` em 5/5 mips |
| VS-33-AC-07 | Captura Tracy `VS-33_sistema_mods_vmod_vpack.tracy` valida zones `vpack_*`, redução no tempo de startup e ausência de regressão de frame time | `run_perf_capture.ps1` + comparação | Verificada: `bin/debug/0.1.57/tracy/VS-33_sistema_mods_vmod_vpack.tracy` (4.322 frames, 141/141 eventos, 24/24 edits); `.vpack` carregado em 0,57–1,53 ms, `assets_texture_mip_generate` eliminado (0 ms), `assets_texture_vpack_upload` -22,7% (1,51 ms vs 1,95 ms) |

## Tarefas de implementação

Ver roteiro detalhado em [[VS-33-sistema-mods-vmod-vpack-tasks|VS-33 Tasks]].

## Histórico

- 2026-12-02 — Especificação criada e aprovada após aceite do plano e da `ADR-A2`.
