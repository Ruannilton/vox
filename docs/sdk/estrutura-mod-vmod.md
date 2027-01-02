# Estrutura de Pastas de um Mod e Formatos Binários `.vmod` / `.vmesh`

Este guia explica tudo o que você precisa para criar, organizar, compilar e empacotar um mod do **Vox Engine** **sem depender do Vox Mod Studio**, além de detalhar os formatos binários `.vmod` e `.vmesh`.

> Para tutoriais passo a passo de código (ECS em Rust/C, Estruturas procedurais e Worldgen em Slang), abra também [docs/sdk/index.html](index.html) no navegador.

---

## 1. Estrutura de Pastas de um Mod

Um mod é uma pasta comum contendo um arquivo obrigatório (`mod.json`) e subpastas opcionais separadas por tipo de recurso:

```text
meu_mod/
├── mod.json                     # Manifesto obrigatório (id, version, dependencies, block_order, worldgen)
├── blocks/                      # Definições de blocos (*.json)
├── overrides/                   # Modificações explícitas em recursos de outros mods (*.json)
├── biomes/                      # Definições de biomas (*.json)
├── vegetation/                  # Espécies de vegetação (*.json)
├── emitters/                    # Perfis reutilizáveis de luz (*.json)
├── fluids/                      # Líquidos (*.json)
├── structures/                  # Estruturas estáticas ou procedurais (*.json)
├── meshes/                      # Malhas customizadas (*.json) e MagicaVoxel (*.vmesh)
├── textures/                    # Texturas dos blocos (*.png, 1..=256 px)
├── mobs/                        # Definições de espécies de mobs (*.json)
│   ├── rigs/                    # Rigs declarativos (*.rig.json)
│   └── models/                  # Modelos Blockbench (*.bbmodel)
├── ecs/                         # Componentes (*.component.json), sistemas (*.system.json), fontes e binário ECS
│   ├── components/
│   └── systems/
├── scripts/                     # Scripts e binários de estruturas (*.rs, *.c, *.h, *.wasm)
├── wasm/                        # Pasta alternativa para *.wasm de estruturas (mesmo tipo de scripts/*.wasm)
└── worldgen/                    # Shaders Slang (*.slang) e grafos de ruído
    └── graphs/                  # Grafos de ruído compiláveis (*.vgraph.json)
```

### Regras gerais
- **Apenas `mod.json` é obrigatório**: todas as outras pastas são opcionais.
- **Coleta recursiva**: dentro de cada pasta acima, subpastas são percorridas recursivamente e ordenadas lexicograficamente usando `/` (ex.: `textures/pedras/granito.png`).
- **Arquivos extras são ignorados**: `README.md`, `Cargo.toml`, `target/`, `.git/`, etc. não entram no `.vmod`.
- **Namespace (`mod_id:nome`)**: todo recurso novo recebe o prefixo `<mod_id>:`. Não use `:` no `name` de blocos/estruturas novos (para alterar outro mod, use `overrides/`), não defina `"id"` numérico manual em blocos e nunca tente substituir o slot `0` (`core:air`).

### Mapeamento Pasta → `VmodEntryKind` → Nome Canônico

| Pasta / Arquivo | Extensão | `VmodEntryKind` | Nome canônico derivado |
| :--- | :--- | :--- | :--- |
| `mod.json` | `.json` | `0` (`Manifest`) | Define `mod_id` e `mod_version` |
| `blocks/` | `.json` | `1` (`BlockJson`) | `<mod_id>:<block.name>` |
| `overrides/` | `.json` | `2` (`OverrideJson`) | Alvo declarado em `"override": "ns:nome"` |
| `biomes/` | `.json` | `3` (`BiomeJson`) | `<mod_id>:<biome.name>` |
| `emitters/` | `.json` | `4` (`EmitterJson`) | `<mod_id>:<emitter.name>` |
| `meshes/` | `.json` | `5` (`MeshJson`) | `<mod_id>:<mesh.name>` (ou caminho relativo) |
| `meshes/` | `.vmesh` | `6` (`MeshVmesh`) | `<mod_id>:<stem>` e `<mod_id>:meshes/...` |
| `textures/` | `.png` | `7` (`TexturePng`) | `<mod_id>:<stem>` e `<mod_id>:textures/...` |
| `structures/` | `.json` | `8` (`StructureJson`) | `<mod_id>:<structure.name>` |
| `scripts/` ou `wasm/` | `.wasm` | `9` (`WasmModule`) | `<mod_id>:<stem>` (handler de estrutura) |
| `scripts/` | `.rs`, `.c`, `.h` | `10` (`ScriptSource`) | Código-fonte preservado para inspeção/Studio |
| `worldgen/` | `.slang` | `11` (`WorldgenSlang`) | Módulo `mod_<mod_id>_<stem>` |
| `worldgen/graphs/` | `.vgraph.json` | `12` (`WorldgenGraph`) | `<mod_id>:<stem>` |
| `ecs/` | `.wasm` | `13` (`EcsWasmModule`) | Módulo ECS `<stem>` do mod `mod_id` |
| `ecs/` | `.rs`, `.c`, `.h` | `14` (`EcsScriptSource`) | Código-fonte ECS preservado para inspeção/Studio |
| `mobs/` | `.json` | `15` (`MobJson`) | `<mod_id>:<mob.name>` |
| `mobs/rigs/` | `.rig.json` | `16` (`MobRigJson`) | `<mod_id>:<stem>` |
| `mobs/models/` | `.bbmodel` | `17` (`BlockbenchModel`) | `<mod_id>:<stem>` |
| `ecs/components/` | `.component.json` | `18` (`EcsComponentJson`) | Schema visual de componente ECS |
| `ecs/systems/` | `.system.json` | `19` (`EcsSystemJson`) | Schema visual de sistema ECS |
| `fluids/` | `.json` | `20` (`FluidJson`) | `<mod_id>:<fluid.name>` |
| `vegetation/` | `.json` | `21` (`VegetationJson`) | `<mod_id>:<name>` |

---

## 2. Esquemas dos Arquivos

### `mod.json`
- `id` *(obrigatório)*: `1..=64` caracteres `[a-z0-9_]`, diferente de `"builtin"`.
- `version` *(obrigatório)*: string não vazia.
- `name` *(opcional)*: nome legível do mod.
- `dependencies` *(opcional)*: `string[]` com os `id`s dos mods necessários.
- `block_order` *(opcional)*: `string[]` fixando a ordem determinística de atribuição de IDs de bloco.
- `worldgen` *(opcional)*: `pipeline`, `default_biome_generator`, `terrain_graph`, `erosion_graph`, `temperature_graph`, `humidity_graph`, `sea_level`, `lapse_rate`, `height_scale`, `cliff_slope_threshold`, `seed`, `distortion_strength`, `transition_threshold`, `temperature_frequency`, `humidity_frequency`, `world_offset`.

### `blocks/*.json`
Aceita um objeto único, um array `[...]` ou `{"blocks": [...]}`.
- `name` *(obrigatório, sem `:`)*
- `mesh` *(obrigatório)*: `"builtin:cube"`, `"builtin:cross"`, `{"builtin": "inset_cube", "inset": 0.0625}` (`inset` em `[0, 0.5)`) ou nome/caminho de malha `.json` / `.vmesh`.
- `texture` *(obrigatório)*: string única ou objeto com `all`, `sides`, `top`, `bottom`, `front`, `back`, `left`, `right`.
  - **Textura animada**: no lugar do nome do PNG, no bloco todo ou em qualquer face, usar um objeto. Exemplo: `"texture": {"sheet": "fogo", "columns": 4, "rows": 2, "frame_ms": 110}`.
    - `sheet` *(obrigatório)*: PNG com os quadros, lidos da esquerda para a direita e de cima para baixo. O limite de `256×256` vale para a folha inteira; o tamanho do quadro segue a regra das demais texturas.
    - `columns`, `rows`: divisão da folha. Sem os dois, ela é uma tira de quadros quadrados; com só um, o outro vale `1`.
    - `frames` *(padrão `columns × rows`)*: de `2` a `64`. Use quando sobram espaços no fim da folha.
    - `frame_ms` *(padrão `100`)*: tempo de cada quadro, de `10` a `20470`, em passos de `10`.
    - `mode` *(padrão `"loop"`)*: `"ping_pong"` vai até o último quadro e volta.
    - `blend` *(padrão `false`)*: mistura um quadro com o próximo, para brilhos e líquidos lentos.
- `transparent`, `translucent`, `opacity`, `roughness`, `cast_shadows`, `solid`, `dynamic_light`, `tags` (opcionais).
- `cull_neighbors` *(padrão `!transparent && solid`; `false` trata o bloco como ar no culling de faces vizinhas, sem afetar colisão)*, `render_inner_faces` *(padrão `false`; emite faces traseiras, ex.: grades e vidros)*, `cull_same_block` *(padrão `false`; suprime a face entre dois blocos iguais)*.
- `foliage` *(opcional)*: objeto com três chaves booleanas, todas `false` por padrão.
  - `tufts`: cada face visível ganha um ramo de folhas maior que o bloco. Só em cubo inteiro, sem `render_inner_faces`. A textura é o desenho de um ramo com contorno transparente e miolo opaco (a faixa de 28% a 72% cobre a face do bloco). Usar com `cull_neighbors: true`, que esconde as folhas de dentro da copa.
  - `scatter`: giro, deslocamento de até `0,18` bloco e escala de `0,85` a `1,15` por posição. Não usar em plantas que empilham, como cana e cipó.
  - `soft_light`: inclina a normal da folhagem para cima, para suavizar o contraste entre os planos.
- **Modelos de planta**: uma malha `.json` pode passar do bloco até raio horizontal `0,88` a partir do centro e altura de `-0,25` a `1,4`.
- **Tamanho das texturas**: texturas de tamanhos diferentes convivem no mesmo pacote quando o maior é múltiplo inteiro do menor. As menores são ampliadas repetindo pixels, e o pacote inteiro passa a ocupar a memória do tamanho maior.
- `emission`: `[r, g, b]` (`>= 0`).
- `light`: nome de emissor em `emitters/` ou objeto inline (`type`: `point|spot|directional|aura`, `color`, `intensity`, `range`, `offset`, `direction`, `cast_shadows`, `flicker`, `flicker_hz`, `pulse`, `pulse_hz`, `dynamic`).
- `physics`: `blocking`, `hittable`, `friction` (`>= 0`), `restitution` (`[0, 1]`).

### `overrides/*.json`
- `override` *(obrigatório)*: `"namespace:nome"` de um bloco, bioma ou estrutura de um mod anterior.
- `mode` *(opcional)*: `"patch"` (padrão — merge recursivo) ou `"replace"` (substituição completa).

### `biomes/*.json`
- `name`, `climate` (`temperature` e `humidity` em `[-1, 1]`), `base_height`, `ideal_height`, `height_weight` (`>= 0`).
- `surface_block`, `subsurface_block`, `deep_block`, `subsurface_depth`, `plant_block`.
- `layers`: `[{"type": "simplex"|"perlin"|"cellular", "op": "add"|"subtract", "amplitude": 12.0, "frequency": 0.01, "octaves": 1..8}]`.
- `structures`: `[{"structure": "ns:nome", "chance_per_mille": 0..1000, "min_terrain_y": 1, "max_terrain_y": 32767}]`.
- `generator`, `custom_params` (`float[]`).
- `underground` (`true` para bioma de caverna) e `depth` (`{"min", "max"}` em blocos abaixo do chão, de `0` a `160`).

### `vegetation/*.json`

Um arquivo por espécie. Diz onde a planta nasce e como ela convive com as outras. Só `name` e `block` (ou `structure`) são obrigatórios.

| Campo | O que faz | Padrão |
| --- | --- | --- |
| `block` ou `structure` | o que nasce: um bloco ou uma estrutura do mod | — |
| `height` | `{min, max}`: quantos blocos empilhar, de 1 a 8 (só com `block`) | 1 |
| `tags` | nomes de grupo usados por `avoid` e `near` | `[]` |
| `biomes` | biomas onde nasce; vazio vale para todos | `[]` |
| `soil` | blocos de chão aceitos, por nome ou `#tag` | todos |
| `altitude`, `slope`, `temperature`, `humidity` | faixas `{min, max}`; cada lado é opcional | sem limite |
| `water_distance` | faixa de distância até a água, de 0 a 32 blocos | sem limite |
| `water_depth` | faixa `{min, max, emerge}` de blocos de água acima do chão; sem o campo, a planta só nasce em terra seca | terra seca |
| `density` | chance por coluna, de 0 a 1 | 0.1 |
| `spacing` | distância mínima entre plantas da mesma espécie, de 1 a 32 | 1 |
| `group` | manchas: `radius` é o tamanho, `distance` o espaço entre centros, `outside` a fração da densidade fora delas | sem manchas |
| `avoid` | não nasce a menos de `radius` blocos de uma `species` ou `tag` | `[]` |
| `near` | só nasce a até `radius` blocos de uma `species` ou `tag` de `priority` maior | `[]` |
| `priority` | quem fica com o lugar numa disputa; empate vai a sorteio com chance igual | 100 em `structure`, 0 em `block` |

Junco em grupos na beira da água:

```json
{
  "name": "junco",
  "block": "junco",
  "height": { "min": 1, "max": 3 },
  "biomes": ["core:prado_florido"],
  "soil": ["#soil", "core:sand"],
  "water_distance": { "max": 3 },
  "density": 0.35,
  "group": { "radius": 12, "distance": 32, "outside": 0.05 }
}
```

Cogumelo que nasce perto de árvores e longe de outro cogumelo:

```json
{
  "name": "cogumelo_vermelho",
  "block": "cogumelo_vermelho",
  "density": 0.03,
  "spacing": 3,
  "near": [{ "tag": "arvore", "radius": 5 }],
  "avoid": [{ "species": "cogumelo_marrom", "radius": 3 }]
}
```

Alga que nasce no fundo do mar, entre 4 e 48 blocos de profundidade:

```json
{
  "name": "alga",
  "block": "alga",
  "height": { "min": 3, "max": 8 },
  "biomes": ["core:oceano"],
  "water_depth": { "min": 4, "max": 48 },
  "density": 0.25,
  "group": { "radius": 18, "distance": 44, "outside": 0.01 }
}
```

Como `water_depth` funciona:

- `min` vale 1 quando omitido, então `"water_depth": {}` aceita qualquer lugar submerso. `max` omitido não tem limite.
- `min: 0` aceita também terra seca. Serve para plantas de margem, como juncos.
- Por padrão a pilha de `height` para na superfície da água. Com `"emerge": true` ela pode sair da água; só vale com `block`.
- Uma `structure` não é cortada: escolha um `min` maior que a altura dela.
- Use blocos com `"solid": false`, para a água continuar ocupando o lugar da planta.
- A profundidade é a da água gerada com o mundo. Água colocada ou retirada pelo jogador não muda onde as plantas nascem.

Nomes de bloco, estrutura, bioma e espécie sem `:` são do próprio mod. Tags não têm dono: `arvore` vale para as árvores de todos os mods.

A aba `Vegetação` do Vox Mod Studio edita estes campos e mostra, em um mapa visto de cima, onde cada espécie nasce e por que não nasce no resto.

As plantas são colocadas depois que o terreno fica pronto. O mesmo mundo tem sempre as mesmas plantas, em qualquer ordem de exploração. Biomas ainda aceitam `structures` e `plant_block`, úteis para construções; para plantas, prefira esta pasta. Mais exemplos em `mods/core/vegetation/`.

### `structures/*.json`
- `kind: "static"`: `size: [x,y,z]` (máx. `[32, 64, 32]`), `palette`, e exatamente um entre `layers_y` ou `voxels`.
- `kind: "procedural"`: `max_extents: [x,y,z]` (máx. `[32, 64, 32]`), `handler` (obrigatório), `palette`, `params`.
- `kind: "wfc"`: monta masmorras, cidades e cenários encaixando peças (Wave Function Collapse). Área máxima `[128, 64, 128]` voxels.

| Campo | Conteúdo |
| --- | --- |
| `piece_size`, `grid` | tamanho de cada peça em voxels e quantidade de peças por eixo; a área é o produto dos dois (máx. 4096 peças) |
| `pieces[].structure` | estrutura estática do mod com exatamente `piece_size`; sem o campo, a posição fica livre e o terreno não muda |
| `pieces[].faces` | um rótulo por lado (`east`, `west`, `up`, `down`, `south`, `north`); duas peças ficam vizinhas quando os lados que se tocam têm o mesmo rótulo |
| `pieces[].weight`, `min_count`, `max_count`, `layers` | frequência, quantidades e andares permitidos (`[primeiro, último]`, a partir de 0) |
| `pieces[].terrain` | `"free"` (padrão) ignora o relevo; `"buried"` só usa a peça onde ela cabe inteira abaixo do chão, com ao menos 1 voxel de cobertura; `"surface"` só onde o piso fica no nível do chão (diferença de até 1 voxel) e fora da água, como a entrada de uma masmorra |
| `pieces[].allow_rotation` | usa a peça nas 4 rotações; exige `piece_size` com `x = z` |
| `border` | lista de rótulos aceitos em cada lado da área; vazia aceita qualquer um |
| `passages` | rótulos por onde se anda; partes sem ligação com a área principal são descartadas |
| `oriented` | rótulos de `up`/`down` que só encaixam com a mesma rotação, como as metades de uma escada |
| `carve_air` | `true` transforma em ar o espaço vazio das peças, para masmorras dentro do terreno |
| `max_attempts` | tentativas antes de desistir da semente (1 a 64, padrão 16) |

  No bioma, uma área com mais de 32 voxels em `x` ou `z` é sorteada uma vez por região de `256 × 256` blocos: `chance_per_mille` vale por região, não por célula de 16. Exemplo completo em `mods/core/structures/masmorra.json`.
- Comuns: `anchor_offset`, `random_yaw`, `events` (`on_spawn`, `on_broken`, `on_replaced`, `on_tick` com `tick_interval_ms > 0`).

### `mobs/*.json`
- `name` *(obrigatório, sem `:`)*, `rig` (nome do `.rig.json` ou `.bbmodel`), `base_color_hex` (opcional).
- `animation_map`: mapa opcional `idle`, `wander`/`walk`, `graze`, `flee`, `run`, `attack`, `swim`, `drink`, `sleep`, `death` → nome do clipe no rig/modelo.
- `components`: mapa de componentes iniciais anexados ao mob (ex.: `vox:mob_movement_config`, `vox:mob_herbivore_ai` ou componentes próprios do mod).
- `habitat`: `land` (padrão), `water` ou `amphibious`.
- `spawn`: lista de regras de nascimento. Basta uma servir; sem a lista, a espécie não nasce sozinha. Campo desconhecido é erro.

  | Campo | Padrão | Limites |
  | --- | --- | --- |
  | `layer` | `surface` (`water` se `habitat` for `water`) | `surface`, `cave`, `water` |
  | `biomes` | qualquer | nomes de biomas |
  | `soil` | qualquer | blocos ou `#tag` |
  | `altitude` | qualquer | `{"min", "max"}` inteiros |
  | `water_distance` | qualquer | `{"min", "max"}` a partir de `0`; a busca alcança `32` |
  | `time_of_day` | o dia todo | `{"from", "to"}` em `[0, 1]`, os dois obrigatórios; `from > to` atravessa a meia-noite |
  | `group` | `1` | `{"min", "max"}` de `1` a `32` |
  | `weight` | `10` | maior que `0` |
  | `max_per_area` | `8` | de `1` a `256` |
  | `area_radius` | `96` | maior que `0` |

- `lifecycle`: `baby_scale` (padrão `0.5`), `adult_after_seconds` e `max_age_seconds`.
- `reproduction`: `min_satiety`, `partner_radius`, `cooldown_seconds`, `litter` (`{"min", "max"}`), `max_per_area` e `area_radius`.

### `textures/*.png` e `meshes/*`
- `textures/*.png`: PNG válido `1..=256 × 1..=256`. Todas as texturas referenciadas por blocos no mesmo `.vpack` devem ter **a mesma dimensão**.
- `meshes/*.json`: `name`, `vertices` em `[0,1]³`, `triangles`, `cull_tags` (`0..=5` para faces `+X, -X, +Y, -Y, +Z, -Z` ou `7` = `CULL_FACE_NEVER`), `uvs` em `[0,1]²`.
- `meshes/*.vmesh`: convertido de `.vox` via `tools\vox2vmesh\vox2vmesh.exe`.

---

## 3. Fluxo Completo sem Vox Mod Studio (CLI)

1. **Compilar `.wasm`** (quando houver scripts):
   - **ECS Rust**: `cargo build --target wasm32-unknown-unknown --release` → copiar `.wasm` para `ecs/<nome>.wasm`.
   - **ECS C**: `clang --target=wasm32-unknown-unknown -nostdlib -O2 -I .\sdk\c -Wl,--no-entry -o mods\meu_mod\ecs\meu_ecs.wasm mods\meu_mod\ecs\meu_ecs.c`
   - **Estrutura Rust**: `rustc --edition 2021 --target wasm32-unknown-unknown --crate-type cdylib -C opt-level=2 mods\meu_mod\scripts\cacto.rs -o mods\meu_mod\scripts\cacto.wasm`
   - **Estrutura C**: `clang --target=wasm32-unknown-unknown -nostdlib -Wl,--no-entry -Wl,--export-dynamic -Wl,--allow-undefined -O2 -I .\sdk\c mods\meu_mod\scripts\cacto.c -o mods\meu_mod\scripts\cacto.wasm`
2. **Empacotar e inspecionar `.vmod`**:
   ```powershell
   .\bin\vox-mod.exe .\mods\meu_mod -o .\bin\mods\meu_mod.vmod
   .\bin\vox-mod.exe --inspect .\bin\mods\meu_mod.vmod
   ```
3. **Empacotar `game.vpack`**:
   ```powershell
   .\bin\vox-pack.exe .\bin\mods\core.vmod .\bin\mods\meu_mod.vmod -o .\bin\game.vpack --previous-idmap .\bin\game.idmap.json --idmap-out .\bin\game.idmap.json
   ```
4. **Executar**: rodar `.\vox.exe` dentro de `bin\`.

---

## 4. Formato Binário `.vmod`

Container sem compressão, **little-endian**, **alinhado a 16 bytes** na seção de dados (`crates/vox-vpack/src/vmod.rs`):

```text
[0x00 .. 0x50]           Cabeçalho Fixo (80 bytes)
[0x50 .. 0x50 + N*48]    Tabela de Conteúdo — TOC (entry_count × 48 bytes)
[.. data_offset]         Padding com zeros até múltiplo de 16 bytes
[data_offset .. EOF]     Bloco de Dados: mod_id (16B) | mod_version (16B) | (path (16B) + data (16B)) × N
```

### Cabeçalho (80 bytes)

| Offset | Tamanho | Tipo | Campo | Descrição |
| :--- | :--- | :--- | :--- | :--- |
| `0x00` | 4 B | `[u8; 4]` | `magic` | `"VMOD"` (`56 4D 4F 44`) |
| `0x04` | 4 B | `u32` | `version` | `1` |
| `0x08` | 4 B | `u32` | `flags` | `0` |
| `0x0C` | 4 B | `u32` | `payload_crc32` | CRC32 (IEEE) de `bytes[80..total_size]` |
| `0x10` | 8 B | `u64` | `mod_id_offset` | Offset absoluto de `mod_id` (UTF-8) |
| `0x18` | 8 B | `u64` | `mod_id_length` | Tamanho em bytes de `mod_id` |
| `0x20` | 8 B | `u64` | `mod_version_offset` | Offset absoluto de `mod_version` (UTF-8) |
| `0x28` | 8 B | `u64` | `mod_version_length` | Tamanho em bytes de `mod_version` |
| `0x30` | 8 B | `u64` | `entry_count` | Quantidade de entradas na TOC |
| `0x38` | 8 B | `u64` | `toc_offset` | `80` |
| `0x40` | 8 B | `u64` | `data_offset` | `align_up_16(80 + entry_count * 48)` |
| `0x48` | 8 B | `u64` | `total_size` | Tamanho total do arquivo em bytes |

### Registro da TOC (48 bytes)

| Offset | Tamanho | Tipo | Campo | Descrição |
| :--- | :--- | :--- | :--- | :--- |
| `+0x00` | 4 B | `u32` | `kind` | `VmodEntryKind` (`0..=21`) |
| `+0x04` | 4 B | `u32` | `reserved` | `0` |
| `+0x08` | 8 B | `u64` | `path_offset` | Offset absoluto do caminho lógico UTF-8 |
| `+0x10` | 8 B | `u64` | `path_length` | Tamanho em bytes do caminho lógico |
| `+0x18` | 8 B | `u64` | `data_offset` | Offset absoluto dos bytes do arquivo |
| `+0x20` | 8 B | `u64` | `data_size` | Tamanho em bytes do arquivo |
| `+0x28` | 8 B | `u64` | `content_hash` | FNV-1a 64-bit de `data` (`basis=0xCBF29CE484222325`, `prime=0x100000001B3`) |

---

## 5. Formato Binário `.vmesh`

O `.vmesh` é o formato binário de malhas voxelizadas do Vox Engine, compatível com o layout `std430` da GPU (Vulkan 1.4 / `EXT_mesh_shader`). Ele é gerado a partir de arquivos `.vox` (MagicaVoxel) via `tools\vox2vmesh\vox2vmesh.exe` e pode ser inspecionado com `tools\vox2vmesh\vmesh_inspect.exe`.

- **Sem compressão**, **little-endian** (`u32`, `f32`, `u8`).
- **Versões suportadas**: `2` (geometria por LODs e meshlets) e `3` (adiciona a seção **Sparse Voxel 32³** para ray tracing / GI).
- **Orçamento por meshlet**: até `64` vértices e `126` triângulos (`vox2vmesh` empacota até `124` por ser múltiplo de 4 exigido pelo `meshoptimizer`).
- **Sem atlas PNG**: cada vértice carrega sua cor `RGBA8` diretamente no pool `colors`.

### Comandos CLI
```powershell
.\tools\vox2vmesh\vox2vmesh.exe modelo.vox .\mods\meu_mod\meshes\modelo 3
.\tools\vox2vmesh\vmesh_inspect.exe .\mods\meu_mod\meshes\modelo.vmesh --verbose
```

### Layout Sequencial do Arquivo

```text
[0x00 .. 0x20]                         VmeshHeader (32 bytes)
[0x20 .. +lod_count*16]                HeavyTemplate[lod_count] (16 B cada)
[.. +meshlet_count*48]                 TemplateMeshlet[meshlet_count] (48 B cada)
[.. +vertex_count*16]                  vertices: [f32; 4][vertex_count] (16 B cada)
[.. +vertex_count*4]                   colors: u32[vertex_count] (RGBA8, 4 B cada)
[.. +triangle_count*4]                 triangles: u32[triangle_count] (4 B cada)
[Somente v3 — 37.920 bytes fixos]      Seção Sparse Voxel 32³:
                                         SparseVoxelHeader (32 B)
                                         bitmask: u32[1024] (4.096 B)
                                         palette: u32[256] (1.024 B)
                                         color_indices: u8[32768] (32.768 B)
```

### Cabeçalho `VmeshHeader` (32 bytes)

| Offset | Tamanho | Tipo | Campo | Descrição |
| :--- | :--- | :--- | :--- | :--- |
| `0x00` | 4 B | `[u8; 4]` | `magic` | `"VMSH"` (`56 4D 53 48`) |
| `0x04` | 4 B | `u32` | `version` | `2` ou `3` |
| `0x08` | 4 B | `u32` | `lod_count` | Quantidade de níveis de LOD (`HeavyTemplate`) |
| `0x0C` | 4 B | `u32` | `meshlet_count` | Quantidade total de `TemplateMeshlet`s |
| `0x10` | 4 B | `u32` | `vertex_count` | Quantidade total de vértices nos pools `vertices` e `colors` |
| `0x14` | 4 B | `u32` | `triangle_count` | Quantidade total de triângulos empacotados |
| `0x18` | 4 B | `u32` | `flags` | Máscara `TEMPLATE_FLAG_*` |
| `0x1C` | 4 B | `u32` | `reserved` | `0` |

#### Flags (`TEMPLATE_FLAG_*`)
- `0x01` (`1 << 0`): `HAS_FLUSH_FACES` — possui triângulos rentes às faces do cubo unitário.
- `0x02` (`1 << 1`): `HEAVY` — usa cadeia de meshlets (`HeavyTemplate`).
- `0x04` (`1 << 2`): `FULL_CUBE` — geometria preenche completamente o voxel (bloco sólido).
- `0x08` (`1 << 3`): `VMESH` — marcada pelo `vox-pack` ao incorporar o template no `.vpack`.
- `0x10` (`1 << 4`): `SPARSE_PRESENT` — obrigatória na versão `3` (indica seção sparse 32³ ao final).

### `HeavyTemplate` (16 bytes por LOD)

| Offset | Tamanho | Tipo | Campo | Descrição |
| :--- | :--- | :--- | :--- | :--- |
| `+0x00` | 4 B | `u32` | `meshlet_base` | Índice inicial em `TemplateMeshlet[]` |
| `+0x04` | 4 B | `u32` | `meshlet_count` | Quantidade de meshlets deste LOD |
| `+0x08` | 4 B | `u32` | `lod_info` | `bits 0..15` = índice do LOD; `bits 16..31` = total de LODs |
| `+0x0C` | 4 B | `f32` | `lod_error` | Erro de simplificação do LOD |

### `TemplateMeshlet` (48 bytes por meshlet)

| Offset | Tamanho | Tipo | Campo | Descrição |
| :--- | :--- | :--- | :--- | :--- |
| `+0x00` | 4 B | `u32` | `vertex_offset` | Índice inicial em `vertices[]` e `colors[]` |
| `+0x04` | 4 B | `u32` | `vertex_count` | Vértices locais do meshlet (`<= 64`) |
| `+0x08` | 4 B | `u32` | `triangle_offset` | Índice inicial em `triangles[]` |
| `+0x0C` | 4 B | `u32` | `triangle_count` | Triângulos do meshlet (`<= 126`) |
| `+0x10` | 4 B | `u32` | `uv_offset` | `0xFFFFFFFF` (`NO_TEMPLATE_UV_OFFSET`) |
| `+0x14` | 4 B | `u32` | `cull_mask` | Bits `0..5` = faces `+X,-X,+Y,-Y,+Z,-Z`; bit 6 (`0x40`) = `NEVER` |
| `+0x18` | 12 B | `[f32; 3]` | `center` | Centro da esfera envolvente no espaço local `[0, 1]³` |
| `+0x24` | 4 B | `f32` | `radius` | Raio da esfera envolvente |
| `+0x28` | 4 B | `u32` | `cone_axis_s8` | Eixo do cone de normal em `i8` nos bytes `0..2` (`val / 127.0`) |
| `+0x2C` | 4 B | `f32` | `cone_cutoff` | Cosseno de corte (`>= 1.0` desativa cone culling) |

### Pools de Geometria (`vertices`, `colors`, `triangles`)
- **`vertices`**: `[x, y, z, 0.0]` (`[f32; 4]`), coordenadas locais em `[0, 1]³` (Y-up).
- **`colors`**: `u32` RGBA8 empacotado: `R | (G << 8) | (B << 16) | (A << 24)`.
- **`triangles`**: `u32` empacotado por triângulo:
  - `bits 0..7`: `i0` (índice local ao meshlet, `0..vertex_count-1`)
  - `bits 8..15`: `i1`
  - `bits 16..23`: `i2`
  - `bits 24..26`: `cull_face` (`0..=5` para `+X, -X, +Y, -Y, +Z, -Z` ou `7` = `CULL_FACE_NEVER`)

### Seção Sparse Voxel 32³ (somente v3 — 37.920 bytes fixos)

1. **`SparseVoxelHeader` (32 bytes)**:
   - `grid_dimension` (`u32`, sempre `32`)
   - `source_size_x`, `source_size_y`, `source_size_z` (`u32`, dimensões Y-up originais)
   - `palette_count` (`u32`, `1..=256` cores usadas)
   - `occupied_count` (`u32`, `1..=32768` células ocupadas)
   - `reserved_0`, `reserved_1` (`u32`, `0`)
2. **`bitmask: u32[1024]` (4.096 bytes)**: grade `32 × 32 × 32` x-contígua com `linear = x + 32 * (z + 32 * y)`. A célula está ocupada se `(bitmask[linear >> 5] >> (linear & 31)) & 1 == 1`. A soma de bits ligados (`popcount`) deve ser igual a `occupied_count`.
3. **`palette: u32[256]` (1.024 bytes)**: cores `RGBA8` da paleta.
4. **`color_indices: u8[32768]` (32.768 bytes)**: índice de cor (`< palette_count`) para cada célula ocupada.

### Exemplo: Leitor & Validador mínimo em Python

```python
import struct, sys

raw = open(sys.argv[1], "rb").read()
magic, ver, lod_n, meshlet_n, vert_n, tri_n, flags, _ = struct.unpack_from("<4sIIIIIII", raw, 0)
assert magic == b"VMSH" and ver in (2, 3), f"Header inválido: {magic} v{ver}"

off = 32
lods = [struct.unpack_from("<IIIf", raw, off + i * 16) for i in range(lod_n)]
off += lod_n * 16
meshlets = [struct.unpack_from("<IIIIII3ffIf", raw, off + i * 48) for i in range(meshlet_n)]
off += meshlet_n * 48
off += vert_n * 16  # vertices ([f32; 4])
off += vert_n * 4   # colors (u32)
off += tri_n * 4    # triangles (u32)

if ver == 3:
    assert (flags & 0x10) != 0, "v3 exige SPARSE_PRESENT"
    gdim, sx, sy, sz, pal_n, occ_n, _, _ = struct.unpack_from("<8I", raw, off)
    bitmask = struct.unpack_from("<1024I", raw, off + 32)
    assert gdim == 32 and sum(w.bit_count() for w in bitmask) == occ_n
    off += 32 + 4096 + 1024 + 32768

assert off == len(raw), f"Tamanho divergente: lido {off}, arquivo {len(raw)}"
print(f"VMSH v{ver}: {lod_n} LODs, {meshlet_n} meshlets, {vert_n} verts, {tri_n} tris")
```


## Adaptação ao terreno e proteção contra a natureza

Campos opcionais no JSON de estruturas `static`, `procedural` e `wfc`:

```json
{
  "carve_air": true,
  "weathering": false,
  "terrain_fit": { "mode": "foundation", "max_fill": 6, "max_cut": 4, "margin": 3, "foundation_block": "core:cobblestone" },
  "roads": { "enabled": true, "width": 3, "max_slope": 1, "exits": ["north", "east"], "block": "core:gravel", "bridge_block": "core:planks", "biome_blocks": { "core:deserto": "core:sand" } }
}
```

- `terrain_fit.mode`: `none`, `foundation` (preenche até o piso) ou `level` (preenche e corta). Limites: `max_fill` e `max_cut` até 32, `margin` até 16.
- `roads`: `width` de 1 a 9, `max_slope` de 1 a 4. Os caminhos entre áreas vizinhas ainda não são gerados (pendente).
- `carve_air`: limpa o espaço interno da estrutura. Em áreas WFC vale o `carve_air` das regras.
- `weathering`: a estrutura é tratada como ruína e a natureza pode cobri-la.
- Em um bloco, `"overgrows": ["tag_ou_bloco"]` permite que ele cresça sobre blocos de construção ou de estrutura protegidos.
