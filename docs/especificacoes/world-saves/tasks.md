# world-saves — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-3ukqaq`
- **Atualizado em**: 2026-12-26
- **Próximo passo**: clicar em `Salvar mundo` no jogo (`WSV-07`); o restante está conferido
- **Decidido pelo Ruan (2026-12-26)**: os mundos ficam dentro de cada perfil
- **Bloqueios e achados**:
  - Conferido no PC em 9eed7ac: blocos, personagem, mobs, queda durante a gravação, recuperação, torre à distância, `untracked_frees=0`, 0 VUIDs, launcher e Lixeira.
  - Uma edição perto do mar ativa páginas de água em volta; a captura agora ignora as que são iguais às geradas (`is_generated_state`), que antes faziam o save crescer a cada abertura.
  - Medido com Tracy (build de desenvolvimento, 0.1.131 contra 0.1.130): quadro médio +0,7%, dentro da variação; captura na thread principal até 0,86 ms; mundo com 1 milhão de blocos alterados grava 2,39 MB em até 0,2 s e abre em 5,0 s, sem RAM extra mensurável. 0 VUIDs e `untracked_frees=0`.
  - `save_capture_fluids` ocupa a thread de líquidos por até 0,13 s quando há muitas páginas de mar ativas, sem afetar o quadro.
  - `service_completions` subiu de 179 para 240 ms somados em 30 s de captura, sem efeito nos quadros. Depois da medição, a busca por estruturas criadas em jogo passou a ser indexada por chunk; a zona não foi medida de novo.
  - `--previous-idmap` nunca funcionou: o `json.parse` do Odin lia os números como float. Corrigido com `parse_integers`.
  - O `.vpack` não traz a soma de verificação dos mods; o launcher grava a lista de mods no mundo antes de iniciar o jogo e a engine a preserva.
  - Antes, nenhuma alteração de bloco sobrevivia ao descarregamento do chunk: `streaming_unload_chunk` libera o slot e a geração refaz o terreno original. Corrigido em `WSV-05` e conferido no jogo.
  - O estágio de carimbo de estruturas já aceita blocos arbitrários por chunk, inclusive ar, e pode receber as alterações sem shader novo.
  - `ensure_cell_instance` recria a estrutura inteira a partir do modelo; sem as alterações, ela reapareceria completa no registro mesmo quebrada no mundo.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` e, nas telas, `tools/vox-mod-studio/AGENTS.md`.
- Os testes usam o prefixo citado em cada task. No Linux, trocar `vox test <filtro>` por `cargo test -p <crate> <filtro>`.

---

## Fase 1 — Formato e núcleo

- [x] **WSV-01 — Criar `vox-save` com manifesto e regiões**
  - **Depende de**: —
  - **Escopo**: `crates/vox-save` no workspace; tipos do manifesto, paletas de nomes que só crescem, codificação das seções por região com CRC32, seção desconhecida preservada, `format_version`.
  - **Validação**: `vox test save_format`, cobrindo ida e volta de todas as seções, seção desconhecida, versão futura e arquivo truncado.

- [x] **WSV-02 — Gravar com confirmação atômica, recuperação e trava**
  - **Depende de**: `WSV-01`
  - **Escopo**: gravar só regiões alteradas, sincronizar com o disco, trocar manifestos, limpar regiões sem referência, recuar para `world.previous.json` e `session.lock`.
  - **Validação**: `vox test save_commit`, interrompendo a gravação em cada etapa e corrompendo manifesto e região; o mundo sempre abre em uma das duas gravações.

- [x] **WSV-03 — Listar, criar e apagar mundos no núcleo do launcher**
  - **Depende de**: `WSV-02`
  - **Escopo**: `WorldStore` em `vox-launcher-core`; pasta com nome seguro e único; semente por número, texto ou sorteio; envio à Lixeira atrás de um trait, para teste; exclusão de perfil pela Lixeira; mundo ilegível listado com o motivo; `--save` em `game_arguments`.
  - **Validação**: `vox test launcher_world`.

- [x] **WSV-04 — Manter os IDs de bloco entre montagens**
  - **Depende de**: —
  - **Escopo**: `assemble_pack` passa `--previous-idmap` com o `game.idmap.json` do perfil, quando existe; o `vox-pack` reserva IDs de blocos ausentes, que hoje podem ser reaproveitados, e os mantém no mapa de saída.
  - **Validação**: `vox test launcher_pack` com o `vox-pack` real: remover um mod, montar, adicionar outro e recolocar o primeiro mantém todos os IDs.

---

## Fase 2 — Blocos e personagem

- [x] **WSV-05 — Manter as alterações de blocos ao descarregar chunks**
  - **Depende de**: —
  - **Escopo**: `WorldEditStore` em `world_edits.rs`, na worker; registro na confirmação da GPU; aplicação antes das estruturas em `build_full_batch_stamps`, mesmo sem estruturas no pacote; `tools/sim/edit_sim.py` com descarregar e recarregar.
  - **Validação**: `vox test world_edits`; `python tools/sim/edit_sim.py`; no PC, construir e cavar, afastar-se, voltar e conferir.

- [x] **WSV-06 — Abrir um mundo com `--save`**
  - **Depende de**: `WSV-02`, `WSV-05`
  - **Escopo**: flag em `cli.rs` e conflito com `--replay`; trava; semente aplicada antes de `VoxelGpu`; paletas de nomes para IDs do pacote; alterações entregues à worker antes do primeiro chunk; conteúdo ausente preservado; falha de leitura sai com código diferente de `0`.
  - **Validação**: `vox test save_load`; no PC, duas sementes geram terrenos diferentes.

- [ ] **WSV-07 — Gravar em segundo plano**
  - **Depende de**: `WSV-06`
  - **Escopo**: captura por thread dona, thread `world_save`, gravação automática, `Salvar mundo` no menu com estado e erro, gravação ao sair antes de `stop_workers` e do encerramento rápido, `[save] autosave_minutes` no catálogo, zones e plots Tracy.
  - **Validação**: `vox test save_capture`, incluindo edições em fila e pedidos simultâneos; `vox test settings_catalog`.

- [x] **WSV-08 — Salvar personagem e relógio**
  - **Depende de**: `WSV-07`
  - **Escopo**: campos `player` e `simulation` do manifesto; restauração em `spawn_player`, sem cair antes de o chão carregar; ticks por chunk e `MobSpawnerState`.
  - **Validação**: `vox test save_player`; no PC, sair dentro de uma caverna e voltar ao mesmo ponto.

---

## Fase 3 — Launcher

- [x] **WSV-09 — Criar e carregar mundos no launcher**
  - **Depende de**: `WSV-03`, `WSV-08`
  - **Escopo**: aba `Mundos` como primeira do perfil; `Novo mundo…`; seleção lembrada em `launcher.json`; `Jogar` com o mundo selecionado; aviso de mods ausentes ou diferentes; releitura ao fechar o jogo.
  - **Validação**: `vox test launcher_worlds_screen`; `vox-launcher --smoke-test`; roteiro manual de criar dois mundos e alternar entre eles.

- [x] **WSV-10 — Apagar mundos no launcher**
  - **Depende de**: `WSV-09`
  - **Escopo**: confirmação com o nome; bloqueio com o mundo aberto; diálogo de excluir perfil com a quantidade de mundos.
  - **Validação**: `vox test launcher_worlds_screen`; no PC, apagar e restaurar um mundo pela Lixeira.

---

## Fase 4 — Mundo vivo

- [x] **WSV-11 — Salvar componentes de blocos**
  - **Depende de**: `WSV-07`
  - **Escopo**: separar a captura de `dehydrate_chunk` da remoção; unir ativos e dormentes; descartar registro de bloco que mudou; preservar componente desconhecido.
  - **Validação**: `vox test save_voxel_entities`, com componente nativo, de mod e de tamanho diferente.

- [x] **WSV-12 — Salvar estruturas**
  - **Depende de**: `WSV-11`
  - **Escopo**: `DormantStructureStore`; alterações aplicadas em `ensure_cell_instance` sem eventos; registro e reativação de estruturas criadas durante o jogo; mutações pendentes incluídas nos blocos.
  - **Validação**: `vox test save_structures`: estrutura gerada e parcialmente quebrada, e estrutura criada durante o jogo, voltam com os mesmos blocos no registro.

- [x] **WSV-13 — Salvar mobs**
  - **Depende de**: `WSV-11`
  - **Escopo**: captura por `dormant_record` sem remover a entidade; espécie por nome; mobs iniciais não são criados de novo.
  - **Validação**: `vox test save_mobs`; carregar duas vezes seguidas mantém a quantidade.

- [x] **WSV-14 — Salvar líquidos**
  - **Depende de**: `WSV-07`
  - **Escopo**: comando de captura em `FluidBridge`; páginas ativas, dormentes e drenadas; restauração antes do primeiro passo; `edited_chunks` a partir das alterações; corpos rotulados de novo; seção preservada com líquidos desligados.
  - **Validação**: `vox test save_fluids`: a massa total é igual antes e depois, e um lago drenado continua drenado.

---

## Fase 5 — Fechamento

- [x] **WSV-15 — Mostrar construções à distância**
  - **Depende de**: `WSV-05`
  - **Escopo**: blocos opacos do `WorldEditStore` em `build_coarse_batch_stamps`, com a regra de `is_coarse_opaque_full_cube`; `tools/sim/lod_coarse_sim.py`.
  - **Validação**: `vox test world_edits_coarse`; `python tools/sim/lod_coarse_sim.py`; no PC, ver uma torre além do raio full.

- [x] **WSV-16 — Validar no Windows e atualizar a documentação**
  - **Depende de**: `WSV-10`, `WSV-12`, `WSV-13`, `WSV-14`, `WSV-15`
  - **Escopo**: critérios de aceite; medir captura, gravação, leitura, RAM e disco com 1 milhão de blocos alterados; ADR do formato de save; `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md` e `--save` no `AGENTS.md`.
  - **Validação**: `vox test`; `vox test --tracy`; `vox perf -OutputName world_saves` com `0 VUIDs` e `untracked_frees = 0`; comparação com a versão anterior.
