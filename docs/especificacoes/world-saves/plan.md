# world-saves — Plano

## 1. Objetivo

O jogador cria mundos no Vox Launcher, joga, fecha e volta para encontrar tudo como deixou: construções, personagem, máquinas e mods, estruturas, mobs e água. O launcher cria, carrega e apaga mundos.

## 2. Escopo

- **Launcher**: aba `Mundos` em cada perfil, para criar (nome e semente), carregar e apagar.
- **Semente por mundo** (`BLK-69`), no lugar da semente fixa do pacote.
- **Conteúdo salvo** (`BLK-22`): blocos alterados, personagem, relógio da simulação, componentes ECS de blocos, estruturas, mobs e líquidos.
- **Quando grava**: a cada 5 minutos (configurável, `0` desliga), pelo botão `Salvar mundo` do menu e ao sair.
- **Segurança**: uma queda durante a gravação não corrompe o mundo; a versão anterior fica guardada.
- **Correção incluída**: hoje um bloco alterado volta ao original quando o jogador se afasta e o chunk é descarregado. O registro de alterações que alimenta o save também corrige isso, com ou sem save.

### Não escopo

Vai para `docs/tracking/backlog.md`:

- Buracos em terreno gerado vistos de longe, no LOD coarse (feito em `distant-terrain-fixes`). Blocos colocados aparecem.
- Renomear, duplicar, exportar e miniatura de mundos (`BLK-72`).
- Ler regiões do disco sob demanda (`BLK-73`). O save inteiro fica na RAM, como já ficam os registros dormentes.

Também ficam fora: explosões, buscas e rotas em andamento, que recomeçam ao carregar, e memória interna de módulos WASM. Mods persistem estado por componentes.

## 3. Contratos e Arquitetura

### Módulos

| Módulo | Papel |
| --- | --- |
| `crates/vox-save` (novo) | Formato em disco, leitura, gravação atômica, recuperação e trava. Sem engine, Vulkan ou GPUI |
| `crates/vox-launcher-core` | `WorldStore`: listar, criar e apagar; `--save` nos argumentos do jogo; `--previous-idmap` na montagem |
| `tools/vox-launcher` | Aba `Mundos` e diálogos |
| `crates/vox-engine` | `world_edits.rs` (alterações por chunk) e `world_save.rs` (captura, restauração e thread de gravação) |
| `crates/vox-app` | `--save <pasta>`, menu, gravação automática e ao sair |
| `crates/vox-config` | `[save] autosave_minutes`, com descritor no catálogo |

### Arquivos

```
bin/profiles/<slug>/saves/<mundo>/
  world.json              manifesto: único ponto de confirmação
  world.previous.json     manifesto da gravação anterior
  regions/<x>.<y>.<z>.<revisão>.vxr
  session.lock
```

```json
{
  "format_version": 1,
  "name": "Minha ilha",
  "seed": 48213,
  "created_at": 1798286400,
  "last_saved_at": 1798290600,
  "played_seconds": 4200,
  "mods": [{ "id": "core", "version": "1.0.0", "payload_crc32": 123456 }],
  "palettes": { "blocks": ["core:stone"], "mobs": [], "structures": [], "fluids": [] },
  "simulation": null,
  "player": null,
  "regions": [{ "coordinate": [0, 0, 0], "file": "0.0.0.7.vxr", "crc32": 987654 }]
}
```

- O launcher cria o mundo só com o manifesto; `simulation` e `player` nulos significam mundo ainda não aberto.
- Cada região cobre 16³ chunks. O arquivo tem cabeçalho com versão e seções por tipo (`VoxelEdits`, `VoxelEntities`, `StructureStates`, `Mobs`, `Fluids`, `ChunkTicks`). Uma seção desconhecida é ignorada na leitura e preservada na regravação.
- Blocos, espécies, estruturas e líquidos são gravados por índice nas paletas de nomes do manifesto. As paletas só crescem. IDs do `.vpack` nunca vão para o disco.
- `format_version` maior que a conhecida é recusada sem alterar arquivos. Versões antigas são convertidas na leitura.

### Gravação

1. As partes são capturadas sem parar o jogo: main (ECS), depois worker de voxels e worker de líquidos. Cada dona copia só referências (`Arc` por chunk, copiado ao alterar). A regra 12 é mantida.
2. A captura dos blocos inclui as edições ainda em fila, pendentes, preparadas, em voo na GPU ou em `pending_chunk_mutations`.
3. A thread `world_save` codifica as regiões, grava em arquivos novos só as que mudaram e força a escrita em disco.
4. `world.json` atual vira `world.previous.json` e o novo entra por `rename`.
5. Regiões sem referência nos dois manifestos são apagadas.

- Uma gravação por vez; pedidos durante outra viram um só pedido seguinte.
- Falha mantém o save anterior e aparece no jogo. Ao sair, o jogo espera a gravação antes do encerramento rápido; se ela falhar, sai com código diferente de `0`.
- Na leitura, manifesto ou região inválidos fazem o jogo usar `world.previous.json` e avisar. Se os dois falharem, o mundo não abre e nada é alterado. Falha passageira de leitura e versão futura recusam a abertura, sem recuar.
- `session.lock` é uma trava do sistema de arquivos: impede abrir ou apagar o mesmo mundo duas vezes e some sozinha se o jogo cair.

### Blocos alterados

```rust
pub(crate) struct WorldEditStore {
    chunks: HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
}
```

- Pertence à worker. Guarda o último bloco de cada voxel alterado, por qualquer causa.
- Registra quando a GPU confirma a edição, na ordem de envio; edição rejeitada ou sem efeito não entra.
- Ao gerar um chunk, as alterações entram pelo estágio `stamp_chunk_voxels`, antes das estruturas, porque a primeira escrita prevalece. Não há mudança de shader: o índice é o de `pack_voxel_edit` e a capacidade de 32.768 por chunk já existe.
- O retorno antecipado de `build_full_batch_stamps` e `build_coarse_batch_stamps` sem estruturas deixa de impedir as alterações.
- No LOD coarse, blocos opacos colocados usam a mesma regra dos carimbos de estruturas.

### Restauração

| Parte | Como volta |
| --- | --- |
| Semente | Substitui `biomes.globals.semente` ao carregar os assets, antes de criar `VoxelGpu` |
| Personagem | Posição, rotação, bloco e mob selecionados; fica parado até o chão carregar, como hoje |
| Relógio | `SimulationClock`, tempo decorrido, ticks por chunk e `MobSpawnerState`. O tempo com o jogo fechado não conta |
| Blocos com componentes | Preenche `DormantVoxelStore`; registro cujo bloco não corresponde mais é descartado |
| Estruturas | Preenche `DormantStructureStore`; ao recriar a instância, as alterações do registro são aplicadas aos blocos dela sem disparar eventos. Estruturas criadas durante o jogo guardam definição, âncora, rotação e semente |
| Mobs | Preenche `DormantEntityStore` |
| Líquidos | Preenche `DormantFluidStore` sem `body_id`; os corpos são rotulados de novo. Os blocos sólidos alterados entram em `FluidSolidSources` |

- A captura de entidades ativas usa as mesmas funções da dehidratação, separadas da remoção da entidade.
- Com `fluids_enabled = false`, a seção de líquidos existente é preservada.

### Mudança de mods

- Cada mundo pertence a um perfil. O pacote do perfil é montado com `--previous-idmap`, para manter os IDs dentro de componentes de mods.
- Antes de carregar, o launcher compara os mods do mundo com os do perfil e avisa o que falta ou mudou de versão. O jogador pode continuar.
- Conteúdo de um mod ausente fica guardado e não aparece; volta se o mod voltar. Um bloco ausente vira ar até o jogador alterar aquela posição.
- Componente com tamanho diferente do registrado é guardado sem ser aplicado.
- Se um mod muda a geração do terreno, a parte não alterada do mundo muda junto. O aviso diz isso.

### Launcher

| Ação | Comportamento |
| --- | --- |
| `Mundos` | Primeira aba do perfil: nome, última vez jogado, tempo de jogo, semente e avisos |
| `Novo mundo…` | Nome obrigatório; semente opcional. Número é usado direto, texto vira número, vazio sorteia |
| `Jogar` | Abre o mundo selecionado. Sem nenhum mundo, abre `Novo mundo…` |
| `Apagar` | Pede confirmação com o nome e envia a pasta à Lixeira do Windows. Bloqueado com o mundo aberto |
| Excluir perfil | Passa a informar quantos mundos serão apagados e também usa a Lixeira |
| Duplicar perfil | Não copia os mundos |

- `vox.exe` sem `--save` continua como hoje, sem gravar nada. `--save` com `--replay` é erro, para a repetição não alterar um mundo.

### Invariantes

- `vox-save` e `vox-launcher-core` não dependem de `vox-engine`, `ash` ou GPUI.
- Anti-ABA, timelines e slots de ring não mudam (regras 4 e 5).
- Capturar um save custa no máximo 2 ms em cada thread do jogo.
- Zones Tracy: `save_capture_ecs`, `save_capture_world`, `save_capture_fluids`, `save_encode`, `save_write`, `save_load`; plots de chunks alterados e bytes gravados.

## 4. Fases

- **Fase 1 — Formato e núcleo (`WSV-01`..`WSV-04`)**: disco, recuperação, lista de mundos e IDs estáveis. Testável na nuvem.
- **Fase 2 — Blocos e personagem (`WSV-05`..`WSV-08`)**: alterações sobrevivem ao afastamento e ao fechamento do jogo.
- **Fase 3 — Launcher (`WSV-09`..`WSV-10`)**: criar, carregar e apagar. Primeira versão utilizável.
- **Fase 4 — Mundo vivo (`WSV-11`..`WSV-14`)**: componentes, estruturas, mobs e líquidos.
- **Fase 5 — Fechamento (`WSV-15`..`WSV-16`)**: distância, desempenho, validação no Windows e documentação.

## 5. Critérios de Aceite

1. `vox test` e `vox test --tracy` verdes, com 0 warnings.
2. Construir, afastar-se além do raio de descarga e voltar mostra a construção intacta.
3. Construir, sair e carregar restaura blocos, posição, componentes, estruturas quebradas, mobs e água.
4. Encerrar o processo à força em qualquer etapa da gravação deixa um mundo que abre na gravação atual ou na anterior.
5. Dois mundos com sementes diferentes no mesmo perfil têm terrenos diferentes e não se misturam.
6. Remover e recolocar um mod não perde os blocos dele.
7. Criar, carregar e apagar funcionam no launcher; o mundo apagado está na Lixeira.
8. Captura Tracy com gravação automática sem quadro acima do pior quadro da mesma cena sem gravação, além dos 2 ms de captura.
9. `0 VUIDs` e `untracked_frees = 0` com `--full-teardown`.
