# state-journal — Plano

## 1. Objetivo

Com `vox run --journal`, a build de debug grava em binário toda mudança de estado do jogo (um arquivo por jogador, mob, entidade, estrutura, chunk e buffer de VRAM), e `vox journal` converte a gravação para texto: mudanças campo a campo, linha do tempo entre arquivos e estado completo em qualquer tick.

## 2. Escopo

- Crate `vox-journal`: formato, escritor em thread própria, leitor e conversor, sem dependência da engine.
- Captura na engine, só com `debug_assertions`: ECS (por tick fixo), worker de chunks, worker de fluidos, estruturas, eventos (entrada, edição, ciclo de vida) e VRAM.
- Flags `--journal`, `--journal-dir <pasta>` e `--journal-vram-mib <n>`; comando `vox journal`.

### Não escopo

- Imagens e buffers de tela (render targets, reservatórios, pool transitório): mudam por inteiro a cada quadro e não são estado do mundo.
- Reproduzir o jogo a partir do journal; a reprodução continua sendo `--replay`.
- Consulta em tempo real (feature da web API).

## 3. Contratos e Arquitetura

### Módulos

- `crates/vox-journal/src/`: `lib.rs`, `model.rs`, `format.rs`, `writer.rs`, `separate.rs`, `reader.rs`, `report.rs`, `main.rs` (binário `vox-journal`).
- `crates/vox-engine/src/debug/mod.rs` e `debug/journal/` (`mod.rs`, `fields.rs`, `ecs_capture.rs`, `world_capture.rs`, `fluid_capture.rs`, `vram_capture.rs`).
- Pontos de chamada, cada um com `#[cfg(debug_assertions)]`: `cli.rs`, `ecs.rs`, `voxel_worker.rs`, `voxel_fluid_worker.rs`, `voxel_edit.rs`, `vulkan/buffer.rs`, `vox-app/voxapp.rs`, `vox_app_config.rs`.
- `tools/vox_cli`: comando `journal`.

### Modelo (`vox-journal`)

Cada sujeito é um conjunto de campos nomeados. O escritor compara cada campo com o último valor e grava só a diferença; o leitor reaplica as diferenças e por isso conhece o valor anterior, o novo e o estado completo em qualquer tick.

```rust
pub enum SubjectKind { Session, Game, Player, Mob, Entity, Structure, Chunk, Vram }
pub struct SubjectId { pub kind: SubjectKind, pub name: String }
pub enum JournalSource { Main, VoxelWorker, FluidWorker, Gpu }
pub enum ElementKind { U8, U16, U32, U64, I8, I32, F32, BlockId, Hex32 }
pub enum ArrayLayout { Linear, ChunkVoxels }
pub struct JournalArray { pub element: ElementKind, pub components: u8, pub layout: ArrayLayout, pub bytes: Vec<u8> }
pub struct ArrayWindow { pub element: ElementKind, pub total_bytes: u64, pub offset: u64, pub bytes: Vec<u8> }
pub enum JournalValue { Bool(bool), Unsigned(u64), Signed(i64), Float(f32), Double(f64), Text(String), IntegerVector([i32; 3]), FloatVector([f32; 3]), Array(JournalArray), Window(ArrayWindow) }
pub type JournalFields = Vec<(Cow<'static, str>, JournalValue)>;
pub enum JournalChange { Update(JournalFields), Event { name: Cow<'static, str>, fields: JournalFields }, ClearFields { prefix: Cow<'static, str> }, Removed }
pub struct JournalOptions { pub directory: PathBuf, pub queue_budget_bytes: usize, pub flush_interval: Duration }
impl JournalWriter {
    pub fn start(options: JournalOptions) -> io::Result<Self>;
    pub fn submit(&self, subject: SubjectId, source: JournalSource, tick: u64, change: JournalChange);
    pub fn finish(&self) -> JournalSummary;
}
```

- `components` agrupa elementos por célula (ex.: `flow_xz` = 2 `I8`). `ChunkVoxels`: índice `y|z<<5|x<<10`. `BlockId` é `u16` e o conversor mostra o nome do bloco.
- `submit` pode ser chamado de qualquer thread. Atribui, sob o mesmo lock da fila, `sequence` (global, crescente) e `micros` desde o início. A fila é limitada em bytes: cheia, quem chama espera. Nada é descartado. Depois de `finish`, `submit` é ignorado.
- `finish` é idempotente, drena a fila, grava tudo e encerra a thread. `Drop` chama `finish`.
- Erro de E/S: registrar uma vez em `JournalSummary::error` e parar de gravar, sem derrubar o jogo nem bloquear `submit`.

### Formato em disco

- Pasta `bin/debug/<versão>/journal/<AAAAMMDD_HHMMSS>/` com `session.vjl`, `game.vjl`, `player.vjl`, e `mobs/`, `entities/`, `structures/`, `chunks/`, `vram/` com `<nome>.vjl`.
- Durante a gravação há um arquivo por tipo de sujeito (`chunks.vjl`, `vram.vjl`, `mobs.vjl`…). `finish` os separa em um arquivo por sujeito (`separate_subjects`) e apaga cada agrupado só depois de separá-lo por inteiro. O leitor aceita as duas formas; se existirem `<tipo>.vjl` e a pasta `<tipo>/`, vale o agrupado.
- Cabeçalho do arquivo: `VOXJRNL\0`, versão `u32` (2). Depois, segmentos `[número do sujeito u32][tamanho u32][crc32 dos 8 bytes anteriores]` seguidos do conteúdo. O primeiro segmento de cada número começa com o tipo do sujeito `u8` e o nome. O conteúdo de um sujeito, na ordem dos segmentos, é uma sequência de registros `[tipo u8][tamanho u32][corpo][crc32 u32]`, little-endian, inteiros do corpo em varint quando compensar.
- Registros: definição de campo (id, nome, tipo do valor, elemento, componentes, layout), mudança, evento, limpeza por prefixo, remoção. Mudança/evento/limpeza/remoção carregam `sequence`, `tick`, `micros`, `source`.
- Arrays são divididos em blocos de 64 bytes. O escritor guarda só um hash de 64 bits por bloco e grava os blocos alterados como faixas, cada uma bruta ou "repetida" (um padrão e a contagem). Um array novo parte de zeros. `Window` atualiza só a sua faixa; o `offset` e o tamanho são múltiplos de 64, exceto no fim do buffer.
- Escalares iguais ao último valor (comparação bit a bit para `f32`/`f64`) não são gravados. Uma atualização sem diferença não gera registro.
- `ClearFields` descarta os campos com o prefixo. `Removed` descarta campos, hashes e tabela de campos; o sujeito pode voltar depois e continua no mesmo arquivo.
- Os arquivos ficam abertos e são escritos a cada `flush_interval` (250 ms) ou 32 MiB pendentes, para que um travamento perca no máximo esse intervalo. O leitor aceita arquivo truncado: para no último registro íntegro e avisa.

### Conversor (`vox-journal`)

- `list <pasta>`: sujeitos, registros, primeiro e último tick, tamanho.
- `text <pasta|arquivo> [filtros] [--output <pasta>]`: um `.txt` por sujeito, ou saída padrão.
- `timeline <pasta> [filtros] [--output <arquivo>]`: todos os sujeitos em ordem de `sequence`.
- `state <pasta> --tick <n> [filtros]`: estado completo de cada sujeito no fim do tick `n`.
- `separate <pasta>`: separa por sujeito uma gravação que não foi encerrada.
- Filtros: `--subject <texto>` (repetível; compara com `tipo/nome`), `--field <texto>`, `--from-tick`, `--to-tick`, `--max-cells <n>` (padrão 64 por campo e registro; `0` = tudo).
- Exemplo de linha: `tick 1204 +20.113452s #88213 chunk/3_-1_7 [voxel_worker] mirror.blocks (97,-20,230): core:stone → core:air`. Campo novo mostra só o valor. Array novo mostra um resumo (quantidade por valor) em vez de cada célula, salvo com `--max-cells 0`. Posições de `ChunkVoxels` são coordenadas do mundo, derivadas do nome do chunk.
- `text`, `timeline` e `state` leem os arquivos em sequência, sem carregar a gravação inteira na memória.

### Captura (engine)

`debug::journal::active() -> Option<&'static JournalSession>` (`OnceLock`); sem `--journal` o custo é uma leitura. O tick global fica num `AtomicU64` escrito pela thread principal; as workers carimbam com ele.

- **Sessão** (uma vez): versão, linha de comando, replay e gravação de eventos em uso, `Config` por campo (linhas do `Debug`), nomes de blocos `block_name.<id>`, espécies e estruturas.
- **ECS** (depois de `fixed_schedule.run`, por tick): jogador (`PlayerController`, transformações, câmera), mobs (todos os componentes `Mob*`), entidades de voxel, entidades de estrutura; componentes de mods pelos bytes do `ComponentRegistry`. Sujeito que sumiu gera `Removed`. `game`: bloco selecionado, alvo, contadores do `GameplayManager`, teclas, spawner.
- **Eventos**: entradas do `EventBus` em `game`; `WorldLifecycleEvent` no chunk, estrutura correspondente, com o nome da causa; pedido de edição (`request_voxel_edit_with_cause`) no chunk.
- **Chunks** (worker, uma vez por tick novo): `record.*` (estado, slot, geração, vizinhos, visível) de `active_chunks` e `mirror.*` (`edit_seq`, estado, `blocks`, `heights`, `pending`) quando `edit_seq`, estado ou página mudam. O chunk descarregado gera `Removed`; página de mirror liberada gera `ClearFields("mirror.")`.
- **Fluidos** (worker de fluidos, a cada volta com `dirty_chunks` não vazio, antes de `take_dirty_chunks` e de forma independente da publicação): `fluid.storage`, `fluid.id`, `fluid.mass`, `fluid.flow`, `fluid.active_bricks`.
- **Estruturas** (por tick novo, sob o lock de `multiblock`): cabeçalho de cada instância ativa; instância desativada ou com outra geração gera `Removed`.
- **VRAM** (por quadro): todo `GpuBuffer` de residência padrão entra num registro ao ser criado e sai em `destroy`; com o journal ligado, ganha `TRANSFER_SRC`. No fim do command buffer do quadro: barreira de memória, `cmd_copy_buffer` para um staging do frame em voo e barreira para leitura do host. Depois do fence daquele quadro, os bytes viram `Window` com o tick em que foram copiados. Ordem de cópia dentro do orçamento (`--journal-vram-mib`, padrão 64, `0` desliga): faixas dos slots editados ou recém-gerados, buffers de até 1 MiB inteiros, e uma janela rotativa pelos demais. Nome do buffer: campo da struct, por `name_buffers!`; sem nome, `arquivo_linha` via `#[track_caller]`.

### Invariantes

- Regra 12: cada thread lê só o que é dela; o journal só recebe cópias.
- Regra 14: staging criado e destruído por `GpuBuffer`; `untracked_frees = 0` com `--full-teardown`.
- Nenhuma chamada a `submit` sob o lock que a thread do escritor use (ela não usa locks da engine).
- Build release: sem flags, sem módulo e sem uso adicional de VRAM.

## 4. Fases

- **Fase 1 — Formato e conversor (`JRN-01`..`JRN-04`)**: crate `vox-journal` testado de ponta a ponta sem engine.
- **Fase 2 — Captura de CPU (`JRN-05`..`JRN-08`)**: sessão, ECS, eventos, chunks, fluidos e estruturas.
- **Fase 3 — VRAM (`JRN-09`..`JRN-10`)**: cópia, leitura e nomes, com 0 VUIDs.
- **Fase 4 — Fechamento (`JRN-11`..`JRN-12`)**: execução real, documentação e medições.

## 5. Critérios de Aceite

1. Quebrar um bloco ao lado de água produz, na linha do tempo, a entrada do jogador, o pedido de edição, a mudança do bloco no chunk e a vazão da água, em ordem.
2. O estado reconstruído pelo leitor em um tick é igual ao enviado ao escritor.
3. Testes verdes, 0 avisos, `cargo check --release` sem o módulo de journal.
4. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` com `--journal --full-teardown`.
5. Sem `--journal`, nenhuma diferença mensurável de tempo de quadro.
