---
id: REF-ASSETS-CONFIG-EVENTS
titulo: "Referência: voxel_assets + config + events + debug_paths"
tipo: docs
ultima_atualizacao: 2026-11-29
---

# Referência — assets, config, eventos e caminhos de debug

Você chegou à referência dos quatro módulos de suporte. Se esta é sua primeira visita, a ordem recomendada é [[visao-geral]] → [[sistema-suporte]] → [[sistema-edicao-eventos]]: os dois documentos de Sistema contam a narrativa (por que blocos são dados, por que seis números do INI dimensionam a GPU, por que existe um bus único de input). Aqui você encontra o contrato de cada struct e procedure — o que assinar, o que é fatal, quais invariantes valem. Quando um conceito já foi apresentado na narrativa, linkamos em vez de repetir.

Os quatro módulos rodam **antes da janela** (assets, config, debug paths) ou **na borda do frame** (bus de eventos). Os dados de blocos vêm de um JSON (`voxel_assets.odin`), o dimensionamento de um INI (`config.odin`), input e comandos passam por uma única porta (`events.odin`), e artefatos de depuração seguem uma convenção (`debug_paths.odin`). Todos são do package `engine`; thread e sincronização são indicados por procedimento.

---

## Assets JSON (`src/engine/voxel_assets.odin`)

O que é um bloco não está em Odin — está em `assets/blocks.json` (constante `ASSETS_DEFAULT_PATH`), que define `meshes`, `textures` e `blocks`. A narrativa do porquê (dados vs. código, fallback built-in, stb_image, mipmaps CPU e sampler configurável) está em [[sistema-suporte]]; aqui é o contrato de parse e validação. Spec [[VS-12-assets-json|VS-12]], decisões [[ADR-A1-assets-json|ADR-A1]], [[ADR-T5-texturas-stb-face|ADR-T5]] e [[ADR-T6-mipmaps-texturas-blocos|ADR-T6]]; complementos em [[VS-14-plantas-alpha-test-spawn|VS-14]] (`solid`), [[VS-19-fisica-solver-mirror|VS-19]] (física CPU-side), [[VS-21-texturas-nearest-flip-stb-faces|VS-21]] (decode stb + 6 faces) e [[VS-29-mipmaps-texturas-blocos|VS-29]] (cadeia de mips e `[textures]`).

### Constantes

| Constante | Valor | Papel |
| --- | --- | --- |
| `VERTEX_POOL_CAPACITY` / `TRIANGLE_POOL_CAPACITY` / `UV_POOL_CAPACITY` | 1024 | Pools fixos de templates (buffers GPU criados em `voxel_gpu_init`; estourar é fatal). |
| `MAX_ASSET_TEXTURE_DIM` | 256 | Teto de dimensão por PNG. |
| `PHYSICS_FLAG_BLOCKING` / `_HITTABLE` / `_CLIMBABLE` / `_LIQUID` | 1 / 2 / 4 / 8 | Bitmask da tabela física; 4 e 8 reservados (líquidos/escaláveis fora de escopo). |
| `PHYSICS_DEFAULT_FRICTION` / `_RESTITUTION` | 0.6 / 0.0 | Defaults documentados (REQ-PHY-01). |

### Structs

Antes das structs, dois conceitos que você precisa ter em mente (o resto vem da narrativa):

- O **registry** é o `BlockDefinition` std430 — o buffer uniforme-like (layout `std430`, 48 bytes por bloco) que a GPU lê para saber malha/UV/texturas de cada id. Ele é construído aqui, no startup, e é read-only daí em diante. A física nunca entra nele (invariante VS-19, abaixo).
- A **tabela física** `voxel_physics` é irmã do registry, mas vive só na CPU.

Com isso:

- `PhysicsDefinition :: struct { flags: u32, friction: f32, restitution: f32 }` — uma linha da tabela física **exclusivamente CPU-side** `voxel_physics` (indexada por block id, paralela ao registry std430). Invariante VS-19: nenhuma propriedade física vai ao shader; `BlockDefinition` permanece 48 B. Quem lê é o solver e o raycast ([[sistema-mirror-fisica]]).
- `VoxelAssets :: struct` — o estado global `voxel_assets`: `loaded` (false = fallback built-in), `templates` (`[]MeshTemplate`, slot 0 = AR na posição 0 — invariante 2), `vertices`/`triangles`/`uvs` (pools formatados; triângulos packed com cull tag nos bits 24–26), `registry` (`[BLOCK_REGISTRY_CAPACITY]BlockDefinition`), `block_names` (por id; `""` quando o id não tem bloco), `texture_pixels`/`texture_width`/`texture_height`/`texture_layers` (RGBA8 único, w·h·4·layers na ordem de definição), `texture_mip_chain: Texture_Mip_Chain` (cadeia CPU nível-major gerada em `src/engine/texture_mips.odin` para upload e paridade nos caminhos JSON e built-in, liberada no teardown por `texture_mip_chain_destroy`), `layer_of` (mapa nome→camada, privado ao build) e os contadores VS-21 `stats_textures_decoded`/`stats_texture_bytes`/`stats_decode_ms`.
- Structs de parse (espelham o schema do JSON, tags explícitas): `assets_json_mesh { name, vertices: [][3]f64, triangles: [][3]i64, cull_tags: []i64, uvs: [][2]f64 }`; `assets_json_texture { name, path }`; `assets_json_block { id: i64, name, mesh, transparent: bool, solid: Maybe(bool), physics: json.Value, texture: json.Value }` — `physics` e `texture` são `json.Value` porque o parse é manual (dois formatos de textura; validação campo a campo de física); `assets_json_doc` junta as três coleções.
- `asset_tex_dim :: struct { name, width, height }` — dimensões por textura, para o relatório de divergência.

### `assets_load :: proc()` — thread main, pré-janela

Esta é a procedure que `main` chama antes de qualquer janela existir — a porta única por onde os dados do JSON viram estado do motor. Sequência (REQ-AST-06): lê `blocks.json`; **ausente → warning + fallback built-in** (`physics_init_builtin`, `loaded = false`) — paridade semântica com o caminho do JSON, contada em [[sistema-suporte]]; JSON inválido → `assets_fatal`. Válido → `assets_build_meshes` → `assets_build_textures` → `assets_build_blocks`, `loaded = true`, e log-resumo (malhas/texturas/blocos + contadores VS-21 e `decode_ms` da zone `assets_texture_decode`). **Contrato**: qualquer erro de validação é fatal (`assets_fatal` → `log.errorf` + `os.exit(1)`) com mensagem citando objeto e campo; nenhuma janela GLFW existe nesse ponto, então o erro sai limpo no terminal. Não há concorrência — `voxel_assets`/`voxel_physics` são preenchidos aqui e lidos depois como read-only (síncrono por construção).

### Build de malhas, texturas e blocos (privados, thread main)

Os três builders rodam em sequência dentro de `assets_load`, cada um preenchendo uma fatia do estado global:

- `assets_build_meshes(doc)` — validação **espelhada**: reaplica as mesmas regras de `validate_template`/`validate_template_uvs` (módulo de templates) com nome do objeto e índice na mensagem, para que um JSON inválido seja rejeitado aqui e não lá. Checa capacidade de templates (`MESH_TEMPLATE_CAPACITY`), nome não vazio/único, vértices e triângulos não vazios, tetos `MAX_TEMPLATE_VERTICES`/`MAX_TEMPLATE_TRIANGLES`, vértices em `[0,1]³`, UVs (se presentes) em número igual ao de vértices e em `[0,1]²`, índices de triângulo dentro do range, `cull_tags` (se presentes) em número igual e valor 0..5 ou `CULL_FACE_NEVER`, e **pior caso de triângulos** (`compute_worst_case_tris`, culling direcional) ≤ `MAX_TEMPLATE_TRIANGLES` — o orçamento do mesh shader (regra nº 5) começa a valer aqui. Formatação (REQ-AST-02): appends nos pools com checagem de capacidade (1024), triângulos packed via `pack_template_triangle`, flag `TEMPLATE_FLAG_HAS_FLUSH_FACES` se alguma face tem tag ≤ 5, `uv_offset` por malha (`NO_TEMPLATE_UV_OFFSET` quando sem UVs). Slot 0 = AR (`uv_offset = NO_TEMPLATE_UV_OFFSET`) é reservado antes do loop.
- `assets_build_textures(doc, json_path)` — zone-reentrante: mede `decode_start` para `stats_decode_ms`. Por textura: nome único/não vazio, path não vazio, arquivo relativo ao diretório do JSON; decode via `stbi.load_from_memory` (força 4 canais → **RGBA8**) + **`flip_rows` explícito** pós-decode (VS-21, REQ-TEX-01/02 — nem o decoder antigo nem o upload invertiam linhas), dimensões válidas ≤ 256, contadores de decode. Depois do loop: **dimensões uniformes** entre todas as PNGs, senão fatal listando `nome WxH` de cada uma — o atlas exige camadas iguais. Resultado: `texture_pixels` (uma layer por textura, ordem de definição), `layer_of` e dims comuns. Por que em memória: `stbi.image_free` no buffer do decoder; a cópia flipada vai para `pixels`. O que a GPU faz com isso (sampler, bindings) está em [[sistema-suporte]] e [[ref-voxel-gpu]].
- `assets_build_blocks(doc)` — por bloco: nome não vazio, **id 1..255** (0 reservado a AR — invariante 2), id único (mapa `seen` cita o bloco anterior), `mesh` resolvido por nome no índice de templates (1-based), textura via `assets_parse_texture_faces`, flags `TRANSPARENT`/`NON_SOLID` (VS-14), escrita no `registry[id]` + `block_names[id]`, e física via `assets_parse_physics` com default do tipo (blocking = solidez, hittable = true). Bloco id 1 (grama) loga as 6 camadas de `albedo_faces` para conferência VS-21. **Contrato worldgen** (REQ-PLT-05): os blocos **1..4 devem existir** — ausência é fatal listando os ids, porque o worldgen os gera por id fixo. **Invariantes físicos** (log.assert): id 0 (AR) nunca bloqueia nem é atingível; se o id 4 for NON_SOLID, é não-bloqueante e atingível.

### Parse manual e helpers (privados)

- `assets_parse_texture_faces(ctx, value, layer_of) -> [6]u32` — VS-21 (REQ-TEX-04), a normalização string→objeto apresentada em [[sistema-suporte]]: **string não vazia** vira o objeto com as 6 faces iguais; **objeto** deve ter exatamente as chaves `top/bottom/front/back/left/right` (faltante ou não-string → fatal); ordena para `albedo_faces[6]` na ordem `FACE_NORMALS` (+X,−X,+Y,−Y,+Z,−Z) via `TEXTURE_FACE_TO_SLOT`; cada face resolvida contra `layer_of` (textura não encontrada → fatal citando a face).
- `assets_parse_physics(ctx, value, default_flags) -> PhysicsDefinition` — objeto opcional validado **campo a campo**, citando o bloco: `blocking`/`hittable` (bool), `friction` (número ≥ 0), `restitution` (número ∈ [0,1]); chave desconhecida → fatal listando as conhecidas.
- `flip_rows(pixels, width, height)` — inverte linhas de um buffer RGBA8 trocando y com height−1−y; idempotente em dupla aplicação.
- `physics_init_builtin` — fallback sem arquivo: ids 1..3 bloqueantes + atingíveis, planta (4) não-bloqueante + atingível, fricção/restituição nos defaults.
- Consultas físicas (contextless, chamadas do solver/raycast): `block_is_solid(id)` (com assets: flag NON_SOLID; sem assets: regra built-in ids 1..3 sólidos, 4 não), `block_is_blocking(id)`, `block_is_hittable(id)` — bitmask sobre `voxel_physics`.
- Utilitários de mensagem: `fmt_mesh_where` (contexto `malha[i]`/`malha 'nome'`), `json_number` (f64|i64), `variant_type_name` (nome PT do tipo JSON), `assets_fatal` (log + `os.exit(1)`), `face_names_face` (camada→nome, para o log da grama).

- `"emitters"`, `"emission"`, `"cast_shadows"` e `"light"` (VS-31, ADR-L2): `assets/blocks.json` aceita seção opcional `"emitters"` (objetos reutilizáveis nomeados com `type = point|spot|directional|aura`, `color`, `intensity`, `range`, `offset`, `direction`, `inner_angle`, `outer_angle`, `source_radius`, `softness`, `half_width`, `half_height`, `extents`, `aura_shape = box|ellipsoid`, `cast_shadows`, `local_rotation`, `flicker`/`flicker_hz`/`pulse`/`pulse_hz`) e, por bloco, `"emission": [r,g,b]`, `"cast_shadows": bool` (`BLOCK_DEFINITION_FLAG_CAST_SHADOWS` bit 2) e `"light": "<nome>" | { ... }` (preenchendo `LightEmitterDefinition` 80 B e `BlockDefinition.emitter_def_index` @40; id 0 reservado). Atualizados `tocha` (`id: 15`, Point + flicker) e adicionado `cristal` (`id: 16`, Aura box, transparente sem sombra). Espelho offline atualizado em `tools/sim/assets_check.py`.

---

## Config INI (`src/engine/config.odin`)

Este módulo responde a uma pergunta simples com uma resposta trabalhada: "quantos buffers de que tamanho?". A narrativa (seis parâmetros, derivações por esferas, validação de máquina) está em [[sistema-suporte]]; aqui, o contrato por procedure. Spec [[VS-08-config-ini-provisionamento|VS-08]], decisão [[ADR-C1-config-ini-provisionamento|ADR-C1]]; limite de formato em [[VS-09-visible-index-16-bits|VS-09]]. O `Config` global é carregado/validado **antes de `CreateEngine`** (erro fatal sai sem janela); a validação de máquina roda **após `create_vma_allocator`**.

Antes das tabelas, uma mini-introdução do que "INI" é aqui: um arquivo de texto com as seções `[streaming]`, `[compute]`, `[sync]`, `[lod]`, `[lighting]`, `[textures]` e `[occlusion]` e pares `chave=valor`, lido uma única vez no startup — não é relido em runtime (exceto toggle em memória via tecla de debug como `F4` para Hi-Z).

### Constantes e estado

- `CONFIG_DEFAULT_PATH = "vox.ini"`; `MIRROR_PAGE_FACTOR_NUM/DEN = 3/2` (folga do pool de páginas do mirror); `CONFIG_BUDGET_MARGIN_NUM/DEN = 9/10` (margem de segurança do budget device-local).
- Constantes `[textures]` (VS-29): `TEXTURE_ANISOTROPY_MIN = 1`, `TEXTURE_ANISOTROPY_MAX = 16`, `TEXTURE_LOD_BIAS_MIN = -2.0`, `TEXTURE_LOD_BIAS_MAX = 2.0`, `TEXTURE_MAX_MIP_LEVELS_MAX = 9`.
- `Texture_Filter_Mode :: enum { TRILINEAR, NEAREST_MIP_LINEAR, NEAREST }` — modos de minificação/mipmap da seção `[textures]`.
- `config: Config` — o global efetivo. `config_path: string` — override pela flag `--config` (VS-07, parse em `events_init`).

### `Config :: struct`

Cada campo diz de onde vem: parâmetros do INI e o resto **derivado** deles (a conta exata por trás de cada derivação está na narrativa de [[sistema-suporte]]):

| Campo | Origem | Papel |
| --- | --- | --- |
| `radius_vision/generation/unload/simulation` | parâmetros (`[streaming]`) | Raios de streaming em chunks. |
| `shadow_distance`, `path_tracing_radius`, `light_max_jobs_per_frame`, `lighting_direct_restir`, `legacy_block_light`, `max_light_instances` | parâmetros (`[streaming]` / `[lighting]`, VS-31) | Alcance de sombras (`shadow_distance` entra em `desired_full_vision`), GI, orçamento de relight legado, ReSTIR DI (`F3`), gating de `light_pool` (`false` omite `light_pool`/`light_jobs`) e teto `64..65536` de `LightInstance`. |
| `lod_radius_full/coarse/coarse_unload`, `lod_transition_ms`, `lod_hysteresis_half_chunks` | parâmetros (`[lod]`) | Parâmetros do LOD coarse (VS-27). |
| `chunks_per_batch`, `batches_in_flight`, `frames_in_flight` | parâmetros (`[compute]` / `[sync]`) | Batching de compute e frames em voo. |
| `texture_mipmaps` (`true`), `texture_filter` (`.TRILINEAR`), `texture_anisotropy` (`8`), `texture_lod_bias` (`0.0`), `texture_max_mip_levels` (`0`) | parâmetros (`[textures]`, VS-29) | Geração de mips CPU e parâmetros do sampler (`create_block_texture_sampler`). |
| `occlusion_hiz` (`true`) | parâmetro (`[occlusion] hiz`, VS-30) | Habilita oclusão hierárquica por Hi-Z em duas fases (alternável em runtime por **F4**). |
| `visible_capacity` | derivado | `\|esfera(full_radius_vision)\|` — chunks visíveis simultâneos. |
| `resident_slots` | derivado | `⌈\|esfera(full_radius_unload)\| × 1,05⌉` — slots residentes (retenção CAGED + transitório de aposentadoria B1). |
| `scratch_chunks` | derivado | `batches_in_flight × chunks_per_batch`. |
| `mirror_pages` | derivado | `⌈max(\|esfera(simulation)\|, 27) × 1,5⌉`. |
| `mirror_ring_slots` | derivado | `max(64, próxima potência de 2 ≥ scratch_chunks)`. |
| `work_item_capacity` | derivado | `min(visible_capacity × BRICKS_PER_CHUNK, WORK_ITEM_CAPACITY_LIMIT)`; o coarse usa `coarse_work_item_capacity` e `COARSE_WORK_ITEM_CAPACITY_LIMIT`. |
| `work_queue_slot_words` | derivado | `WORK_QUEUE_STATE_WORDS + work_item_capacity`. |
| `provisioned_device_bytes` | validação de máquina | Bytes device somados em `config_validate_machine` (inclui cadeia de mipmaps do albedo e recursos Hi-Z `hiz_bytes`). |

### Procedures

- `config_load :: proc()` — thread main, pré-janela; quem `main` chama para transformar o INI no global `config`. Defaults incluem `[textures]` (`mipmaps=true`, `filter=trilinear`, `anisotropy=8`, `lod_bias=0.0`, `max_mip_levels=0`) e `[occlusion]` (`hiz=true`); INI ausente → warning + defaults; presente → `config_parse_ini`; depois `config_derive_and_validate`, publica em `config` e loga. Erros fatais (`config_fatal` → exit 1) **antes de qualquer janela**.
- `config_parse_ini(text, path, cfg)` (privado) — parse estrito: comentários `;` (linha inteira ou inline), seção `[nome]` malformada → fatal com `arquivo:linha`; seções fora de `streaming`/`compute`/`sync`/`lod`/`lighting`/`textures`/`occlusion` emitem warning e são ignoradas; linha sem `=` → fatal; chave desconhecida → warn (em `[occlusion]`, qualquer chave diferente de `hiz` é erro fatal citando `[occlusion]`); valor malformado → fatal com arquivo:linha citando seção/chave. Em `[textures]` aceita `mipmaps` (`true|false`), `filter` (`trilinear|nearest_mip_linear|nearest`), `anisotropy` (`u32`), `lod_bias` (`f32`) e `max_mip_levels` (`u32`); em `[occlusion]` aceita `hiz` (`true|false`, via `parse_bool_value`).
- `config_derive_and_validate(cfg)` (privado) — além das regras de streaming/LOD/iluminação (`vision ∈ 1..25`, `simulation ≥ 1`, `generation ≥ vision`, `generation < unload`, `chunks_per_batch ∈ 1..64`, `batches_in_flight ∈ 1..8`, `frames_in_flight ∈ 2..MAX_FRAMES_IN_FLIGHT`), valida `[textures]`: `anisotropy ∈ 1..16`, `lod_bias ∈ -2.0..2.0` e `max_mip_levels ∈ 0..9` (qualquer violação é fatal citando `[textures]` e a chave).
- `texture_mip_chain_level_count(width, height, max_mip_levels, mipmaps_enabled) -> u32` — contextless; retorna `1` se `!mipmaps_enabled`, senão `min(floor(log2(max(w,h))) + 1, max_mip_levels)` (quando `max_mip_levels > 0`).
- `texture_mip_chain_total_bytes(width, height, layers, mip_levels) -> u64` — contextless; soma `max(1, w >> k) * max(1, h >> k) * layers * 4` para `k = 0 ..< mip_levels`.
- `config_validate_machine :: proc()` — thread main, **após `create_vma_allocator`**, antes de qualquer provisionamento; o "a GPU aguenta?" da narrativa. Soma `config_device_bytes_required` — incluindo os bytes da cadeia de mipmaps do albedo (`texture_mip_chain_level_count` + `texture_mip_chain_total_bytes`, usando as dimensões do JSON quando `voxel_assets.loaded` ou `ALBEDO_PALETTE_LAYER_SIZE × ALBEDO_PALETTE_LAYERS` no built-in) e os bytes do Hi-Z (`hiz_pyramid` `R32_SFLOAT` em meia resolução + mips e os 6 buffers de rejeitados `full`/`coarse`/`heavy` × `frames_in_flight`) — e compara com o **budget device-local do VMA × 0,9** (deduplicado por `heapIndex`). Excesso → fatal com sugestão. OK → log `validação de máquina OK`.
- `config_log_effective` (privado) — log dos parâmetros efetivos (incluindo `[textures]` e `[occlusion]: hiz={}`) e capacidades derivadas.
- `ConfigSummary() -> string` — resumo de uma linha para o AppInfo do Tracy (VS-15, REQ-TRC-04), para que cada captura carregue o contexto do run ([[sistema-suporte]]).
- Helpers privados: `texture_filter_name(filter)` (contextless), `sphere_count(radius)` e `next_power_of_two(v)` (contextless), `config_fatal`.

**Sincronização**: todo o módulo é single-threaded por construção — escrita só em `config_load`/`config_validate_machine` (main, pré-loop); a worker e a GPU leem `config` como read-only depois.

---

## Bus de eventos (`src/engine/events.odin`)

Este é o módulo da única porta de input/comandos — apresentado com sua narrativa (produção contextless, dreno por frame, gravação JSONL, replay best-effort) em [[sistema-edicao-eventos]]. Aqui ficam o catálogo de tipos/payloads e o contrato de cada procedure. Spec [[VS-07-eventos-input-replay|VS-07]], decisão [[ADR-I1-bus-eventos-input-replay|ADR-I1]]; consumidor do journal E1: [[VS-03-edicao-e1|VS-03]]. Detalhes de `edit_update`/`edit_ring_write`: [[ref-edit-mirror]] e [[sistema-edicao-eventos]].

### Tipos e payloads

`EventType :: enum` — 13 tipos: **input** `KeyPress`, `KeyRelease`, `MouseMove`, `MouseButton`, `CloseRequested`; **comando** `TeleportTo`, `LookAt`, `AddBlock`, `RemoveBlock`, `Wait`, `ToggleTelemetry`, `TelemetrySnapshot`. `Event = { t: f64, type: EventType, payload: EventPayload }` — `t` em segundos desde o início da aplicação (`glfw.GetTime() − t0`).

| Payload | Campos | Usado por |
| --- | --- | --- |
| `KeyPayload` | `key`, `scancode: i32`, `duration: f64` (< 0 = ausente) | KeyPress/KeyRelease — `duration ≥ 0` agenda release sintetizado |
| `MouseMovePayload` | `dx, dy: f32` | MouseMove (delta, não posição absoluta) |
| `MouseButtonPayload` | `button: i32`, `press: bool` | MouseButton |
| `Vec3fPayload` | `v: [3]f32` | TeleportTo (`position`), LookAt (`target`) |
| `Vec3iPayload` | `v: [3]i32`, `block_id: u32` | AddBlock/RemoveBlock |
| `WaitPayload` | `seconds: f64` | Wait — segura o cursor de replay |
| `struct {}` | — | CloseRequested, ToggleTelemetry, TelemetrySnapshot |

`EventPayload :: union` reúne os sete. `json_event` (privado) é a forma JSONL com campos `Maybe` por tipo — um schema único para todas as linhas.

### Estado global `events`

`EVENT_QUEUE_CAPACITY = 4096`. O estado global agrupa: `t0`; a **fila anel** (`queue`, `head`/`tail`, `overflow_count`, `overflow_warned`); o **estado de teclas derivado** (`pressed: map[i32]bool`, `scheduled_release: map[i32]f64`); `handlers: map[EventType]proc(Event)`; o bloco de **gravação** (`record_enabled`, `record_path`, `record_file`); e o bloco de **replay** (`replay_path`, `replay_events` ordenado por `t`, `replay_cursor`, `replay_hold_until`, `replay_dispatched`, `replay_skipped`, `replay_finished`, `replay_finish_time`, `exit_after_replay`). `full_teardown: bool` é global separado (flag `--full-teardown`).

### Init, flags e teardown (thread main, pré-janela)

- `events_init :: proc()` — a primeira procedure do módulo a rodar; aloca mapas/handlers e faz o **parse de flags**: `--record <caminho>` (fixa destino; exige argumento), `--no-record` (desliga), `--replay <caminho>` (carrega replay), `--exit-after-replay`, `--full-teardown` (seta o global), `--config <caminho>` (alimenta `config_path` do módulo de config). Conflito `--no-record` + `--record`: `--record` vence (warn). Se há replay, `events_load_replay` roda aqui — **fatal antes da janela** se o arquivo estiver ausente/ilegível ou com JSON inválido na primeira linha (REQ-EVT-08).
- `events_set_t0 :: proc()` — fim do init, **antes do primeiro `PollEvents`** (REQ-EVT-07): fixa `t0 = glfw.GetTime()` e abre o recorder se habilitado. Invariante: callbacks são registrados antes, mas nenhum evento é processado antes de `t0` existir — é por isso que `t` nunca fica negativo.
- `events_destroy :: proc()` — flush + close do arquivo de gravação; libera mapas e `replay_events`.

### Produtores (contextless — callbacks GLFW e cursor de replay)

`events_push_now(type, payload)` e `events_push(e)` são `proc "contextless"`: sem context de runtime, sem alocação, sem log — só empurram na fila anel. O porquê desse desenho está em [[sistema-edicao-eventos]]. `events_push` detecta overflow (anel cheio): descarta e conta (`overflow_count`); o warning é único por sessão, emitido no dreno. `events_emit(type, payload)` é a variante com context para emissão fora de callback (cursor de replay, handlers). `events_now()` (contextless) = `glfw.GetTime() − events.t0`. **Sincronização**: produtores rodam na thread do GLFW; o dreno na thread main; a fila anel é o único ponto de comunicação e a invariante é produtor-simples/consumidor-simples por frame (nenhum lock — thread única de produtores).

### Dreno e estado derivado (thread main, 1×/frame)

- `events_drain :: proc()` — o único ponto por frame onde eventos viram ação; zone Tracy `drain` (VS-16). Antes de drenar: (1) vence `scheduled_release` — `KeyPress{duration}` gera um `KeyRelease` sintetizado no tempo corrente; (2) warn único de overflow. No loop: pop do anel → `events_record_line` (JSONL) → `events_apply_key_state` → handler registrado, se houver. **A ordem importa**: gravação e estado de teclas acontecem para todo evento, mesmo sem handler.
- `events_apply_key_state` (privado) — mantém `pressed` e `scheduled_release`; última escrita vence (re-press marca novo release); `KeyRelease` limpa o agendamento. É o que substituiu o polling `glfw.GetKey`.
- `events_register(types, handler)` — um handler por tipo (sobrescreve).
- `events_is_pressed(key) -> bool` — leitura do conjunto de teclas pressionadas (usada por `update_camera_movement` em `main`).

### Gravação JSONL (thread main)

Default **ligada**: cada evento drenado vira uma linha (`events_record_line`), escrita e flushed — JSONL não tem trailer, então crash não corrompe o arquivo. A narrativa do formato e o porquê estão em [[sistema-edicao-eventos]]. `events_recorder_open` (chamado de `events_set_t0`): destino default `bin/debug/<VERSION_STRING>/events/events_YYYYMMDD_HHMMSS.jsonl` (diretórios de `debug_paths_init`); `--record` fixa o caminho. Falha ao abrir → gravação desligada com erro (não fatal). Timestamps com 6 casas; `key_name` via `glfw.GetKeyName`. Gravar durante replay usa o tempo da sessão corrente — invariante "`t` = quando foi emitido".

### Replay (cursor por frame, thread main)

- `events_replay_feed(now)` — zone `replay_cursor`; chamado no loop **antes** do dreno. Empurra na fila os eventos com `t ≤ now`, com timestamp da sessão corrente. **`Wait`** (REQ-EVT-05): ao despachar um Wait, `replay_hold_until = t_emitido + seconds`; nada com `t` anterior ao hold sai antes de o **relógio da sessão** passar desse instante (o app continua renderizando). Fim do stream: marca `replay_finished`, loga o sumário (`despachados`, `pulados(linhas)`, `ignorados(aguardando)`, `duração`).
- `events_load_replay(path)` (privado) — valida e carrega antes da janela: linha vazia ignorada; primeira linha de conteúdo inválida → fatal; demais linhas inválidas ou tipo desconhecido → skip com warn + contagem em `replay_skipped`. `events_parse_line` converte JSON → `Event` por tipo (ex.: `MouseButton.action` deve ser `"press"`/`"release"`; `AddBlock.block_id` ∈ 1..65535; `Wait.seconds ≥ 0`). Depois: **ordenação por `t`** (insertion sort — arquivos já vêm quase ordenados).
- `events_replay_is_finished()` / `events_should_exit_after_replay()` — sinais consumidos pelo loop de `main` (`--exit-after-replay` fecha a aplicação para pipelines de captura).
- Utilitários privados: `event_type_from_name`/`event_type_name` (tabela de nomes), `events_key_name`, `events_timestamp_string`, `events_try_open` (cria diretórios do caminho).

### Ponte com o journal E1

Os mundos se encontram num único lugar. Os comandos `AddBlock`/`RemoveBlock` desaguam no handler de `main`, que chama `ve_request_voxel_edit` (intake do journal — a narrativa completa está em [[sistema-edicao-eventos]]). Do outro lado, o **flush E1** roda na worker: `edit_update(ve, frame_index)` (`voxel_edit.odin:225`, chamada do laço da worker em `voxel_worker.odin:239`) faz feedback → retry de EMPTYs → flush devido (`EDIT_FLUSH_INTERVAL_MS` + `force_next_flush`); a main consome o resultado em `edit_ring_write` por frame.

Uma palavra sobre o **staging**, já que aqui é onde ele é consumido: é o pacote intermediário de edições que a worker deixa pronto (via `flush_voxel_edits`) e a main copia para o ring host-visible do frame em `edit_ring_write`. Ele existe para separar "quais edições entram" (dono: a worker, dona do mapa de chunks) de "quando o ring é gravado" (dono: a main, dona do ciclo de frames) — e vale por uma única cópia: depois de consumido, é limpo. Contrato completo: [[ref-edit-mirror]].

---

## Caminhos de debug (`src/engine/debug_paths.odin`)

Todo mundo precisa saber para onde ir o log, a telemetria, os JSONL de eventos e as captures Tracy — e a resposta é uma só: `bin/debug/<version>/`, com `<version>` = `VERSION_STRING` (ex.: `0.1.25`, `src/version.odin`). Essa convenção (e por que ela torna capturas comparáveis entre builds) está em [[sistema-suporte]].

- `debug_paths_init(version)` — thread main, **primeira coisa em `main`** (antes do logger): cria `debug/<version>/` e as subpastas `telemetry/`, `events/`, `tracy/`, e define os globais `debug_log_path` (`debug/<version>/log.txt`), `telemetry_output_directory`, `events_output_directory`, `tracy_output_directory` (com `debug/` como prefixo — o binário roda com cwd `bin/`, daí o caminho efetivo `bin/debug/...`).
- **Contrato**: `os.make_directory` em diretório existente retorna erro ignorado (idempotente); nenhum dos caminhos é configurável — a convenção é única para todos os consumidores (telemetria, recorder de eventos, Tracy, log). Não há sincronização: escrita uma vez no startup, leitura read-only depois.

---

## Leitura sugerida

Se você chegou aqui direto, volte à narrativa: [[sistema-suporte]] (o porquê de assets/config/Tracy) e [[sistema-edicao-eventos]] (o bus e o journal E1). Macro: [[visao-geral]] (pipeline de um frame). Vizinhos de referência: [[ref-main]] (callbacks e handlers em `main`), [[ref-voxel-gpu]] (consumo de templates/texturas/capacidades — incluindo o registry std430, a cadeia de mips e o sampler construídos a partir destes dados), [[ref-voxel-types]] (structs de contrato). Genealogia: specs [[VS-07-eventos-input-replay|VS-07]], [[VS-08-config-ini-provisionamento|VS-08]], [[VS-12-assets-json|VS-12]], [[VS-21-texturas-nearest-flip-stb-faces|VS-21]], [[VS-29-mipmaps-texturas-blocos|VS-29]], [[VS-30-oclusao-hiz|VS-30]]; decisões [[ADR-A1-assets-json|ADR-A1]], [[ADR-C1-config-ini-provisionamento|ADR-C1]], [[ADR-I1-bus-eventos-input-replay|ADR-I1]], [[ADR-T5-texturas-stb-face|ADR-T5]], [[ADR-T6-mipmaps-texturas-blocos|ADR-T6]], [[ADR-HIZ1-oclusao-hiz-two-phase|ADR-HIZ1]].
