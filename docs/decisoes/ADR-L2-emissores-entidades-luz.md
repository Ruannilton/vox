---
id: ADR-L2
titulo: Emissão unificada de luz por entidades e luzes de área (Aura)
tipo: decisao
status: aceita
specs_afetadas:
  - VS-23
  - VS-24
  - VS-26
  - VS-27
  - VS-31
ultima_atualizacao: 2026-11-29
---

# ADR-L2 — Emissão unificada de luz por entidades e luzes de área (Aura)

## Contexto

A engine de iluminação atual (`VS-23`, `VS-24`, `VS-26`) possui limitações estruturais que impedem escalar para um sandbox voxel com emissores variados (blocos hoje; mobs, NPCs e partículas no futuro):

1. **Teto rígido de 2 luzes dinâmicas**: `LightGlobals` (`src/assets/shaders/common.slang`) suporta no máximo 2 point lights isotrópicas, avaliadas linearmente por pixel em `shade_surface` (`src/assets/shaders/lighting.slang`) sem respeitar `shadow_max_distance` e sem culling espacial.
2. **`light_pool` restrito a blocos estáticos**: o flood-fill 3D RGB (`src/assets/shaders/light.slang`, 4 bits/canal, raio 15 Manhattan, 15 passes com 15 barreiras) não suporta entidades móveis, direção (`Spot`/`Directional`), sombras reais, HDR nem oclusão por geometria `vmesh`/`HEAVY`.
3. **Emissão não conectada ao data-driven**: `BlockDefinition` (80 B) tem apenas `float3 emission_color`, que não é populado pelo parser de `assets/blocks.json` (`src/engine/voxel_assets.odin`) e não separa auto-emissão visual da superfície de emissão de luz no ambiente (tipo, offset, raio, direção, cone, extensão de aura, flicker).
4. **GI sem NEE e invisível a entidades**: `rt_trace` (`src/assets/shaders/rt.slang`) faz 1 spp difuso cego; fontes pequenas têm ângulo sólido mínimo e entidades dinâmicas não existem no `occupancy_pool`.
5. **Bugs e lacunas de visibilidade em `trace_occluded`**:
   - Vmeshes marcados com `BLOCK_DEFINITION_FLAG_TRANSPARENT` (ex.: `poppy`, `dandelion`, futuros vidros/cristais) são testados em `shadow_candidate` sem checar a flag de transparência, bloqueando a luz como opacos.
   - `trace_occluded` ignora apenas `own_voxel` (receptor), causando auto-oclusão quando a luz nasce dentro de um voxel com geometria (ex.: chama da tocha em `torch.vmesh` ou interior de um cristal).
   - `config_derive_and_validate` (`src/engine/config.odin`) não inclui `shadow_distance` no cálculo de `desired_full_vision` sob LOD (`VS-27`).

Precisamos decidir a arquitetura unificada GPU-driven e data-driven para:
- Representação unificada de emissores (`Point`, `Spot`, `Directional`, `Aura`) para blocos, mobs, NPCs e partículas;
- Descoberta/coleta de blocos emissores sem varredura CPU;
- Avaliação escalável para quantidade arbitrária de luzes em sandbox com projeção de sombra no range e passagem por transparência;
- Modelagem física de luzes do tipo **Aura** (emissão suave pela extensão/volume do objeto com sombra real);
- Relação com `light_pool` (VS-23) e `rt_trace` (VS-24).

## Requisitos relacionados

- Emissão unificada de entidades: blocos (hoje), mobs, NPCs e partículas (futuro).
- Tipos suportados: **Point 360°** (tocha/fogueira, offset local, flicker), **Spot** (cônica), **Directional** e **Aura** (suave/difusa emanando da extensão/volume do objeto, com sombra real e passagem por objetos transparentes).
- Escala sandbox sem teto arbitrário pequeno de instâncias; sombra condicionada ao range de renderização de sombra.
- Data-driven via `assets/blocks.json` pré-processado em buffer GPU; entidades futuras submetem instâncias compatíveis por frame.
- Specs afetadas: `VS-23`, `VS-24`, `VS-26`, `VS-27` e nova spec `VS-31`.

## Opções

### Opção A — Clustered / World-Grid Light Lists + Avaliação Direta

Cada célula da grade espacial (ou cluster frustum) lista as `LightInstance`s influentes; no composite, o shader itera todas as luzes da célula do pixel e dispara `trace_occluded` por luz dentro do range de sombra.

- **Vantagens**: determinístico (zero ruído, zero reuso temporal, zero ghosting), baixa VRAM extra (~2–4 MiB), implementação mais simples.
- **Desvantagens**: custo $O(N_{\text{célula}})$ de `trace_occluded` por pixel — em um sandbox onde o jogador coloca dezenas/centenas de tochas ou um lago de cristais próximos, o tempo de frame colapsa. Além disso, **Aura com sombra suave real** exigiria múltiplos shadow rays por aura por pixel, inviabilizando o orçamento em GPUs de entrada/médio porte (RTX 3050 Laptop 1080p).
- **Impactos**: não atende bem à exigência de escala sandbox ilimitada + Aura com sombra suave.

### Opção B — ReSTIR DI Global (sem Grid Espacial) sobre G-Buffer + SVGF

Mantém um buffer plano `light_instances[]` e aplica ReSTIR DI (RIS com candidatos globais uniformes + reuso temporal/espacial + denoiser à-trous) aproveitando o G-buffer MRT e a infraestrutura temporal da `VS-24`.

- **Vantagens**: $O(1)$ shadow rays por pixel independente da quantidade de luzes; suporta Aura (amostragem de superfície/volume no reservatório) com penumbra suave natural.
- **Desvantagens**: sem estrutura espacial, candidatos iniciais sorteados globalmente desperdiçam amostras em luzes fora de alcance (alta variância inicial e atraso de convergência em cenas grandes); não resolve NEE para `rt_trace` (GI) sem uma estrutura de busca espacial; quebra visualmente quando o pipeline temporal está desligado.
- **Impactos**: pior qualidade inicial e desconectado do path tracer da `VS-24`.

### Opção C (Recomendada) — Híbrido GPU-Driven: Modelo Unificado + Bitmask por Slot (B1) + World-Space Light Grid 3D + ReSTIR DI + NEE no RT

Combina descoberta 100% GPU-driven, aceleração espacial em world-space e amostragem $O(1)$ com fallback determinístico:

1. **Modelo de dados unificado (data-driven)**:
   - `BlockDefinition` mantém **80 B**: `padding_2 @ 40` vira `emitter_def_index` (`0` = não emissor); `emission_color @ 48` permanece apenas como auto-emissão visual da superfície.
   - `LightEmitterDefinition` (**80 B**, Set 0 binding 40): parâmetros estáticos vindos de `assets/blocks.json` (`color`, `intensity`, `local_offset`, `range`, `direction`, `type_and_flags`, `shape_params`, `anim_params` para flicker/pulso).
   - `LightInstance` (**64 B**, 1 cache line, Set 3): formato único de runtime para blocos expandidos na GPU, tocha do jogador (`F6`), mobs/NPCs (staging por frame) e futuras partículas GPU (append atômico em compute).
2. **Descoberta GPU-driven acoplada ao slot B1**:
   - `chunk_emitter_masks` (**33 uint32/slot = 132 B/slot**, Set 0 binding 41; ~1,0–3,3 MiB total): 1 bit por brick (`1024` bits) + 1 word sumário. Mantido sem pass extra dentro de `pack_chunk` e do loop de `dirty_bricks` já existente em `apply_voxel_edits`, reciclando automaticamente com o `storage_slot_index` (B1/VS-10).
   - `light_collect_emitters` (compute por frame): varre o `chunk_grid` no range ativo, descarta >95% dos chunks em 1 load pelo sumário, expande apenas bricks emissivos para `light_instances[]` com flicker avaliado via `time_seconds`, e opcionalmente coalesce bricks densos de `AURA` (ex.: lava/cristais contíguos) em 1 AABB agregada por brick.
3. **World-Space Light Grid 3D + ReSTIR DI + NEE**:
   - **World-Space Light Grid 3D** (células `8×8×8 u` ao redor da câmera): construída em 2 passes compute (`grid_count` + prefix-sum + `grid_scatter`) sobre `light_instances[]`.
   - **Sol**: permanece 100% determinístico no composite (`trace_occluded` direto, zero ruído), respeitando `shadow_max_distance`.
   - **Luzes locais (`Point`, `Spot`, `Directional`, `Aura`)**: resolvidas em compute via **ReSTIR DI guiado pela World-Space Light Grid** (reservatórios compactos de `16 B/pixel` ping-pong + filtro à-trous demodulado por albedo). Por reavaliar posição/cor/flicker e visibilidade do frame corrente no reservatório, evita ghosting em mobs e flicker, e degenera para $p=1$ (zero ruído) quando há 1 luz pontual na célula. Fallback determinístico Top-$K$ (sem temporal) permanece disponível via config.
   - **Aura com sombra suave real**: sorteia ponto $Q$ sobre a superfície/volume visível (caixa ou elipsoide `half_extents`) com suavização de borda (`edge_softness`), disparando `trace_occluded` com `ignore_emitter_voxel` — gerando penumbra física real convergida pelo ReSTIR DI + à-trous com $O(1)$ raios/pixel.
   - **NEE no `rt_trace` (GI)**: o path tracer de 1 bounce consulta a mesma World-Space Light Grid no hit secundário e sorteia 1 luz local, fazendo blocos emissivos e entidades contribuírem para a GI difusa.
   - **`light_pool` (VS-23)**: substituído dentro do range pela iluminação direta real + NEE; mantido apenas opcionalmente atrás de flag de transição (`[lighting] legacy_block_light=false`) até o fechamento da validação da `VS-31`, sendo então elegível para remoção (economia de 40–100+ MiB de VRAM e eliminação dos 15 passes de `light_propagate`).
4. **Transparência e range de sombra**:
   - `trace_occluded` e `trace_ray` checam `(def.flags & BLOCK_DEFINITION_FLAG_TRANSPARENT) == 0u` antes de intersectar `vmesh`/`HEAVY`, adicionam `ignore_emitter_voxel` para eliminar auto-oclusão da fonte, e aplicam guarda dupla de `shadow_max_distance` (distância câmera→superfície com fade suave nos últimos 10–15% + clamp `t_max` do raio).
   - Separação opcional de `BLOCK_DEFINITION_FLAG_CUTOUT` (bit 2) para plantas/grades alpha-test, preservando `TRANSPARENT` para materiais atravessados pela luz (vidro, cristal, água).
   - `desired_full_vision` em `config.odin` passa a incluir `shadow_distance`.

- **Vantagens**: escala $O(1)$ em raios/pixel para centenas/milhares de luzes; unifica blocos e entidades dinâmicas na mesma pipeline; suporta `Point`, `Spot`, `Directional` e `Aura` com penumbra física; alimenta NEE na GI (`VS-24`) usando a mesma grade espacial; 100% GPU-driven sem readback nem varredura CPU; respeita B1/E1/VS-10.
- **Desvantagens**: maior complexidade de shaders (passes de coleta, grid 3D, ReSTIR DI e filtro direto) e consumo adicional de VRAM em tela (~80–100 MiB em 1080p para reservatórios ping-pong e targets `RGBA16F`, parcialmente compensado pela futura aposentadoria de `light_pool`).
- **Impactos**: Set 0 passa de 40 para 42 bindings (`light_emitter_definitions` @ 40, `chunk_emitter_masks` @ 41); introduz **Set 3** (`lightDescriptorSetLayout`, aproveitando o mínimo garantido de 4 bound descriptor sets do Vulkan core sem colidir com `VS-26` no Set 1); `PushConstants` permanece inalterado em 92 B.

## Decisão

**Aceita — Opção C** (Híbrido GPU-Driven: Modelo Unificado + Bitmask por Slot B1 + World-Space Light Grid 3D + ReSTIR DI + NEE no RT).

Consolidação operacional:

1. **`light_pool` (`VS-23`)**: desativado por padrão via `[lighting] legacy_block_light = false` (sem alocar `light_pool` nem despachar `light_seed`/`light_propagate` quando `false`), permanecendo apenas como fallback de transição durante a validação da `VS-31` e elegível para remoção após o fechamento.
2. **Transparência vs Cutout**: `BLOCK_DEFINITION_FLAG_TRANSPARENT` (bit 0) permanece compatível com `VS-14` (alpha-test no fragment e passagem da luz em `trace_occluded`/`trace_ray`), adicionando `BLOCK_DEFINITION_FLAG_CAST_SHADOWS` (bit 2, JSON `"cast_shadows": true|false`) para que blocos recortados (`transparent: true`, como cactos ou grades) possam opcionalmente projetar sombra sem impedir que cristais/vidros/plantas leves deixem a luz atravessar por padrão.

## Consequências

- **Specs e implementação**: a aprovação desta ADR desbloqueia a criação da spec **`VS-31 — Iluminação Unificada por Entidades Emissoras e Luzes de Área`** e seu arquivo de tarefas (`VS-31-tasks.md`), dividida em fases verificáveis com simulações em `tools/sim/` e capturas Tracy:
  - **F0**: Contratos (`LightEmitterDefinition`, `LightInstance`), parser de `"light"` em `assets/blocks.json`, correções de `TRANSPARENT`, `ignore_emitter_voxel`, `shadow_max_distance` e `config.odin`.
  - **F1**: `chunk_emitter_masks` (`pack_chunk` + `apply_voxel_edits`), `light_collect_emitters` e World-Space Light Grid 3D.
  - **F2**: Solver direto ReSTIR DI + filtro à-trous + fallback determinístico + API de submissão de entidades dinâmicas (migrando a tocha `F6`).
  - **F3**: Luz `Aura` com amostragem de superfície/volume + NEE no `rt_trace` + avaliação final de remoção do `light_pool`.
- **Memória e validação**: `config_device_bytes_required` (`config.odin`) deve contabilizar os buffers de Set 0/Set 3 (especialmente os ~95 MiB dependentes de tela em 1080p) e validar `maxBoundDescriptorSets >= 4`.
- **Orçamento de GPU (RTX 3050 Laptop 1080p)**: monitorar via Tracy o custo combinado de ReSTIR DI + GI; se necessário, o ReSTIR DI suporta execução em meia resolução com upsample bilateral sem mudar o modelo de dados nem a World-Space Light Grid.
- **Backlog**: fecha a parcela de emissão data-driven via `assets/blocks.json` (`BLK-13`) e emenda `VS-23`, `VS-24`, `VS-26` e `VS-27`.

## Histórico

- 2026-11-29 — Decisão registrada como pendente com análise comparativa das opções A, B e C (recomendação: Opção C).
- 2026-11-29 — Opção C aceita pelo mantenedor; desbloqueada a elaboração da especificação VS-31 e de seu plano de tarefas.
