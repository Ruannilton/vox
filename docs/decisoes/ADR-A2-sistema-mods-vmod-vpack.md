---
id: ADR-A2
titulo: Arquitetura de mods com namespaces, pacotes .vmod e compilação AOT .vpack
tipo: decisao
status: aceita
specs_afetadas: [VS-12, VS-21, VS-22, VS-29, VS-31, VS-33]
ultima_atualizacao: 2026-12-02
---

# ADR-A2 — Arquitetura de mods com namespaces, pacotes `.vmod` e compilação AOT `.vpack`

## Contexto

A implementação atual de assets (`VS-12` / `ADR-A1`, `VS-21`, `VS-22`, `VS-29`, `VS-31`) carrega `assets/blocks.json`, `assets/biomes.json`, texturas PNG e modelos `.vmesh` diretamente no startup da engine:
- Limites fixos em código (`BLOCK_REGISTRY_CAPACITY = 256`, `MESH_TEMPLATE_CAPACITY = 256`, `ALBEDO_PALETTE_LAYERS = 256`, `MAX_BIOMES = 16`, `LIGHT_EMITTER_CAPACITY = 256` e pools estáticos de geometria) obrigam recompilação da engine para expandir conteúdo, embora o formato de chunk/mirror já suporte até 65.535 IDs (`u16` e `BLOCK_PRESENCE_WORDS = 2048`).
- IDs de blocos são definidos manualmente no JSON e acoplados em código/shader (`block_id = 4` hardcoded em `worldgen.slang`, exigência de IDs `1..4` em `voxel_assets.odin`), inviabilizando composição segura de múltiplos mods sem colisão de IDs.
- Descritores são verbosos (`blocks.json` > 1.000 linhas com vértices/UVs inline de cubos, registro separado de texturas e 6 faces obrigatórias).
- Todo startup repete parsing JSON, decodificação PNG via `stb_image`, flip Y, validação de `.vmesh`/sparse e geração completa da cadeia de mipmaps CPU (`VS-29`).

## Requisitos relacionados

- `VS-33`: Sistema de mods com namespaces, descritores simplificados, compiladores `vox-mod`/`.vmod` e `vox-pack`/`.vpack`, atribuição dinâmica de IDs e buffers GPU dimensionados pelo `.vpack`.
- Fechamento de `BLK-16` (desacoplar worldgen de IDs fixos) e parcela de `BLK-17` (pacotes/mods com dependências e formato binário).

## Opções

### Opção A — Pipeline AOT em 2 estágios (`.vmod` + `.vpack`) com ferramentas em Odin (Escolhida)

- **Autoria**: diretório por mod (`mod.json` + `blocks/`, `overrides/`, `biomes/`, `emitters/`, `meshes/`, `textures/`) com JSON simplificado (shorthands de textura, malhas built-in, descoberta automática de arquivos, sem IDs numéricos).
- **Namespaces e overrides**: todo recurso tem ID canônico `mod_id:nome`; alterações em recursos de outro mod usam override explícito (`patch` ou `replace`) respeitando ordem de carga; colisões acidentais falham na compilação do `.vpack`.
- **Ferramenta 1 (`vox-mod`)**: valida e empacota o diretório-fonte em um único `.vmod` distribuível (mantendo PNGs originais + descritores validados + `.vmesh`, facilitando compartilhamento e futura edição GUI `BLK-44`).
- **Ferramenta 2 (`vox-pack`)**: recebe lista ordenada de `.vmod`s, resolve dependências e overrides, atribui IDs de bloco dinamicamente (`1..65535`, slot `0` = `core:air`), deduplica recursos, decodifica PNGs, aplica flip Y, gera mipmaps `VS-29` AOT e grava `.vpack` binário pronto para upload Vulkan.
- **Implementação das ferramentas**: Odin, compartilhando o pacote `src/vpack/` com `src/engine/` (garantia de layout binário/GPU bit-idêntico em tempo de compilação e reuso direto de `stb_image` e `texture_mip_chain_generate`).
- **Runtime**: loader JSON legado removido; conteúdo atual migrado para `mods/core/`; buffers CPU e Vulkan dimensionados dinamicamente pelo cabeçalho do `.vpack`.

### Opção B — Manter loader JSON em runtime com descoberta de pastas de mods

- Evita ferramentas de compilação, mas mantém custo de parsing/PNG/mipmaps no startup, validações tardias apenas na abertura do jogo e maior complexidade no runtime.

### Opção C — Ferramentas em Python com `struct.pack`

- Prototipagem rápida, mas duplica layouts de structs GPU, lógica de validação `.vmesh` v3 e algoritmo de mipmaps com preservação de alpha (`VS-29`), aumentando risco de divergência silenciosa.

## Decisão

**Aceita a Opção A** (2026-12-02): pipeline AOT em dois estágios (`.vmod` + `.vpack`) com ferramentas CLI em Odin (`tools/vox_mod/` e `tools/vox_pack/`) compartilhando `src/vpack/` com `src/engine/`, namespaces `mod_id:recurso`, override explícito, atribuição dinâmica de IDs no `.vpack`, migração do conteúdo atual para `mods/core/` e remoção do loader JSON legado da engine.

## Consequências

- **Positivas**: startup drasticamente mais rápido (zero JSON/PNG/mipgen em runtime), detecção antecipada de erros de mod antes de abrir o jogo, composição segura de múltiplos mods sem conflito de IDs, remoção de todos os tetos artificiais de 256 blocos/malhas/texturas/emissores e 16 biomas, e fechamento de `BLK-16`.
- **Custos / trade-offs**: `run.bat`/`run_tracy.bat` passam a executar `vox-mod` e `vox-pack` antes de iniciar `vox.exe`; `.vpack` é maior em disco que PNGs crus por conter mipmaps RGBA8 pré-calculados (compressão opcional pode ser adicionada via flag no header futuramente).
- **Trabalho futuro registrado no backlog**: `BLK-43` (shaders customizáveis de geração de terreno por bioma) e `BLK-44` (ferramenta GUI para criar/editar blocos de um `.vmod`).

## Histórico

- 2026-12-02 — Decisão registrada e aceita pelo mantenedor junto ao plano da `VS-33`.
