# debug-web-api — Plano

## 1. Objetivo

Com o jogo aberto em build de debug, testes e ferramentas consultam o estado em tempo real por HTTP em `http://127.0.0.1:8690/`, com respostas em JSON.

## 2. Escopo

- Servidor HTTP somente leitura, ativo por padrão na build de debug e ausente da build de release.
- Consultas de estado da engine, configuração, jogador, chunks, bloco por posição, estruturas (árvores incluídas) e mobs.
- Flags `--debug-api-port <porta>` e `--no-debug-api`.

### Não escopo

- Alterar o mundo pela API (edição, teleporte, spawn): `BLK-19`.
- Histórico de mudanças de estado: feature do journal (`debug/journal/`, `crates/vox-journal`).
- Conteúdo de VRAM.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `crates/vox-engine/src/debug/` (`mod.rs`, `state.rs`, `api/{mod,http,mailbox,routes,main_queries,world_queries}.rs`), `cli.rs`, `lib.rs`, `voxel_engine.rs`, `voxel_worker.rs`, `crates/vox-app/src/voxapp.rs`, `voxapp/events.rs`.
- **Compilação**: todo o módulo `debug`, as flags e os pontos de chamada ficam sob `#[cfg(debug_assertions)]`. Nenhuma dependência nova: `std::net` + `serde_json`.
- **Ownership (regra 12)**: a thread do servidor nunca lê estado do jogo. Ela deposita a consulta em um `QueryMailbox` e espera a resposta por até 2 s. A thread principal responde sobre ECS, config e quadro; a `voxel_worker` responde sobre chunks, mirror, estruturas, fluidos e edições.
- **`QueryMailbox<Query>`**: `ask(query, timeout) -> Result<ApiReply, ApiError>` do lado do servidor; `service(|&Query| -> ApiReply)` do lado do dono. Sem consulta pendente, `service` custa uma leitura atômica. Consulta cujo solicitante desistiu é descartada sem ser respondida.
- **`ApiReply`**: `Result<serde_json::Value, ApiError>`; `ApiError { status: u16, message: String }`, serializado como `{"error": "..."}`.
- **Extensão**: nova consulta = um item na tabela `ROUTES` (caminho, descrição, parâmetros, função que monta a consulta) + uma variante em `MainQuery` ou `WorldQuery`. `GET /` lista a tabela.
- **Rede**: escuta apenas em `127.0.0.1`; aceita só `GET`; recusa com 403 requisição cujo `Host` não seja `127.0.0.1` ou `localhost`; não envia cabeçalhos CORS; cabeçalho limitado a 8 KiB e 1 s de leitura. Porta ocupada gera aviso no log e o jogo segue sem a API.

### Rotas

| Rota | Dono | Conteúdo |
| --- | --- | --- |
| `/` | servidor | lista de rotas, parâmetros e descrições |
| `/api/status` | principal | versão, tempo aberto, quadro, tick, tempo do último quadro, tempo de GPU, contagem de entidades, resumo do último snapshot, memória |
| `/api/config` | principal | opções por seção, preset e valores efetivos derivados |
| `/api/player` | principal | posição, rotação, direção, chunk, velocidade, no chão, bloco selecionado, bloco mirado |
| `/api/mobs?species&limit&offset` | principal | total, contagem por espécie e lista |
| `/api/world` | worker | revisão, câmera, slots, filas de geração, lotes em voo, mirror, edições, estruturas |
| `/api/chunks?state&limit&offset` | worker | contagem por estado e lista |
| `/api/chunk?x&y&z` | worker | um chunk pela coordenada de chunk |
| `/api/block?x&y&z&load` | worker | bloco e fluido na posição do mundo, chunk que a contém |
| `/api/structures?name&handler&tag&limit&offset` | worker | total, contagem por nome e por handler, lista |

- `limit` padrão 100, máximo 1000; `limit=0` devolve só as contagens. Contagens e `total` consideram os filtros, nunca o `limit`.
- Listas têm ordem estável: chunks por coordenada, estruturas por índice, mobs por id.
- `/api/block` responde 200 com `available: false` e `reason` (`chunk_not_loaded`, `chunk_generating`, `not_in_mirror`) quando o bloco não é conhecido na CPU. Chunk `Empty` é ar e responde `available: true`. `load=true` pede o chunk ao mirror pela mesma fila dos raycasts, espera até 2 s e segura a página por 3 s (`MirrorPins`), para `mirror_update_bubble` não a soltar por estar fora do raio de simulação; sem ele a consulta não altera o jogo.
- Árvores: `/api/structures?handler=procedural_tree&limit=0`. O handler casa pelo nome completo ou pelo sufixo depois de `:`. Só existem instâncias em chunks carregados em detalhe completo; árvores vistas apenas no LOD coarse não contam.

## 4. Fases

- **Fase 1 — Base (`DWA-01`..`DWA-03`)**: HTTP, mailbox e servidor testados por socket real.
- **Fase 2 — Consultas (`DWA-04`..`DWA-06`)**: respostas da worker e da thread principal, integração e flags.
- **Fase 3 — Fechamento (`DWA-07`..`DWA-08`)**: documentação e validação no jogo.

## 5. Critérios de Aceite

1. Testes unitários verdes com 0 warnings em debug e `cargo check --release` com 0 warnings.
2. O binário de release não contém o texto `/api/chunks`.
3. No jogo: todas as rotas respondem, `0 VUIDs` e `untracked_frees = 0`.
4. Captura Tracy sem regressão com a API ociosa.
