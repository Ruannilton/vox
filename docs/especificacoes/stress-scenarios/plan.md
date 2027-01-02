# stress-scenarios — Plano

## 1. Objetivo

Um conjunto de cenários prontos para conferir mecânicas gráficas e para levar cada sistema até o limite e além dele. Um comando roda as cenas e diz até onde cada sistema aguenta, o que ficou caro primeiro e como ele se comporta quando passa do teto.

Item `BLK-138` do backlog. Usa os cenários de [`bounded-scenarios`](../bounded-scenarios/plan.md) e a medição de [`profiling-suite`](../profiling-suite/plan.md).

## 2. Escopo

- **Mod `bench`**: cenas gráficas, de estresse e combinadas, geradas por código e fora do pacote distribuído.
- **Níveis de carga**: cada cena de estresse roda em 25%, 50%, 100% e 150% do teto do sistema.
- **Contadores de saturação**: quanto de cada teto está em uso e quanto foi recusado ou adiado.
- **Comando `vox stress`**: roda as cenas, para com segurança e grava um relatório.
- **Imagem**: `--capture-image` salva o quadro para conferir as cenas gráficas e comparar duas versões.

### Não escopo

- Corrigir os gargalos ou defeitos encontrados: cada um vira item do backlog.
- Rodar as cenas no GitHub Actions, que não tem GPU. Lá ficam só os geradores e testes de CPU.
- Cena isolada do terreno: o mundo continua infinito. A cena de controle mede o custo do fundo; o isolamento completo vem com `BLK-136`.

## 3. Contratos e Arquitetura

### Cenas gráficas

Conferem se a imagem está certa. São pequenas, com câmera parada, hora fixa e pontos de vista com nome.

| Cena | O que mostra |
| --- | --- |
| `visual_materiais` | Todos os tipos de bloco: opaco, recortado, translúcido, emissor, modelo, animado e girado |
| `visual_luz` | Sala fechada, fresta, tocha atrás de quina, sombra do sol em quatro horas do dia |
| `visual_agua` | Água parada, queda, patamar, água vista de baixo e atrás de vidro |
| `visual_transparencia` | Camadas de vidro colorido, folhas e água sobrepostas |
| `visual_distancia` | Mesma torre no detalhe máximo, na transição e no terreno distante, com neblina |
| `visual_divisas` | Blocos, luz e água atravessando divisas de chunk nos três eixos |
| `visual_mobs` | Mobs parados e animados, na luz e na sombra |

### Cenas de estresse

Cada uma carrega um sistema e mantém os outros no mínimo. Os tetos abaixo são os da `main` `0423e83`; o gerador lê os valores atuais do código ou da configuração, nunca uma cópia.

| Cena | Sistema | Carga | Teto hoje |
| --- | --- | --- | --- |
| `stress_faces` | Montagem de terreno | Blocos alternados em 3D, pior caso de faces | 1.048.576 itens na fila de desenho |
| `stress_modelos` | Blocos com modelo | Campo de plantas e meshes detalhadas | 131.072 itens na fila `heavy` |
| `stress_oclusao` | Hi-Z | Muralhas vazadas com muita geometria atrás | Mesmo da fila de desenho |
| `stress_translucidos` | Translúcidos | 32 camadas de vidro e folhas na tela inteira | Capacidade das listas de translúcidos |
| `stress_luzes` | Luz direta e global | Emissores em salas separadas e em um salão aberto | 16.384 luzes, configurável; 1.024 de entidades |
| `stress_luz_muda` | Recalcular luz | Emissores ligando e desligando a cada passo | 1.024 trabalhos por envio |
| `stress_subvoxels` | Blocos com subvoxels | Formas diferentes e em grande número | 4.096 formas; 32.768 instâncias |
| `stress_paleta` | Paleta do chunk | Chunks com 200, 255 e 300 blocos diferentes | 255 por chunk; acima disso, somente leitura |
| `stress_edicao` | Edição de blocos | Trocar blocos em muitos chunks no mesmo passo | 4.096 edições e 256 chunks por envio; 1.024 por chunk |
| `stress_explosoes` | Explosões | Detonações em cadeia | 512 edições por passo |
| `stress_streaming` | Geração e descarte | Teleportes e corrida em linha reta | Slots residentes da configuração |
| `stress_fluidos` | Água | Reservatório rompido sobre uma escadaria larga | 256 páginas densas, configurável |
| `stress_mobs` | IA, rotas e desenho | Multidão em labirinto, depois em campo aberto | 256 ativos no nascimento natural; 1.024 desenhados |
| `stress_particulas` | Partículas | Emissores na frente da câmera | 32.768 partículas |
| `stress_som` | Áudio | Fontes simultâneas com eco | 64 vozes |
| `stress_mods` | Scripts WASM | Sistemas no limite de comandos e de instruções | 4.096 comandos e 1.024 edições por passo |
| `stress_ticks` | Regras de blocos | Crescimento e propagação em toda a área | 32 chunks e 256 eventos por passo |
| `combinado` | Interferência | Água, mobs, luzes e edição a 50% ao mesmo tempo | — |
| `controle` | Custo do fundo | O mesmo lugar, sem carga | — |

- Para cada cena de estresse há uma pergunta registrada no arquivo dela, por exemplo: "ao passar de 4.096 edições, o restante é adiado sem perder nenhuma?".
- A cena de carga pura de GPU ocupa a tela inteira; a de CPU fica fora da vista sempre que possível, para separar os dois custos.

### Como a carga é criada

- **Parada**: blocos no `.vscn`, um arquivo por nível. `tools/vox-stress-content`, binário Rust sem a engine, gera tudo a partir de uma semente. Os `.vscn` não entram no Git.
- **Viva**: um módulo ECS em Rust no próprio mod cria mobs, partículas, sons, edições, explosões e água pelas funções do SDK que já existem. Assim o teste usa os mesmos caminhos de um mod real.
- O JSON do cenário ganha `params`, um mapa de nome para inteiro, lido no SDK por `scenario_param`. É assim que a cena recebe o nível. Serve para qualquer mod.
- Onde o SDK corta a carga antes do teto da engine, a cena usa vários módulos ou vários passos; se ainda assim não chegar, o relatório diz que o teto não foi alcançado.

### Contadores de saturação

```rust
pub(crate) struct LimitUsage {
    pub(crate) name: &'static str,
    pub(crate) peak: u64,
    pub(crate) capacity: u64,
    pub(crate) rejected: u64,
    pub(crate) deferred: u64,
}
```

- Novo `limit_usage.rs`: cada sistema da tabela registra seu uso. As filas de desenho já têm uso e estouro em `voxel_queue_usage.rs`; os demais hoje cortam ou recusam sem um contador comum.
- Publicado como plots do Tracy, na rota `/api/limits` da API de debug e no resumo de `--bench`.
- Atualização por contadores atômicos ou valores já lidos: nenhuma leitura nova da GPU que espere o quadro.

### `vox stress`

```
vox stress [cena ...] [--group visual|stress|all] [--levels 25,50,100,150] [--repeat n]
vox stress compare <relatório base> <relatório atual>
```

1. Gera o conteúdo que falta e monta um pacote próprio, sem tocar em `bin/game.vpack`.
2. Roda um processo do jogo por cena e nível, com `--scenario`, `--replay`, `--bench` e um `.ini` fixo.
3. Cada cena passa por aquecimento, carga, pico e **recuperação**: a carga para e o sistema precisa voltar ao custo do início.
4. Grava `bin/debug/<versão>/stress/<data>/` com `report.json`, `report.md`, imagens e logs.

**Paradas de segurança**: o próximo nível da cena não roda se a média passar de 250 ms por quadro, se a VRAM passar de 95% do orçamento, se o jogo fechar com erro ou se não responder em 60 s. O comando encerra só o processo que abriu. Uma placa que fica tempo demais em um só quadro pode derrubar o driver; por isso os níveis sobem aos poucos e 150% nunca roda antes de 100%.

### Relatório

Para cada cena e nível:

- Quadro médio, p95, p99 e pior, descontando a cena de controle; os cinco passes de GPU mais caros.
- Uso do teto, recusas e adiamentos; pico de RAM e VRAM; tempo até voltar ao normal.
- **Comportamento no excesso**: `adia`, `recusa com aviso`, `degrada a imagem`, `perde sem aviso`, `trava` ou `cai`.

Os três primeiros são aceitáveis. Os outros viram item do backlog com a cena que os reproduz. O `compare` só cruza relatórios da mesma placa, resolução e configuração, e avisa quando a temperatura limitou a GPU.

### Imagem

- `--capture-image <pasta>` salva em PNG o quadro final a cada `Marker` do replay com prefixo `image:`. Com a flag, o som e a interface ficam desligados.
- A comparação é entre duas versões no mesmo PC: a luz tem ruído, então cada ponto de vista usa a média de vários quadros e uma tolerância definida com duas rodadas da mesma versão. Diferença não reprova sozinha: o relatório mostra as duas imagens para o Ruan decidir.

### Invariantes e limites

- Sem as flags novas, o jogo normal só paga os contadores: no máximo 0,05 ms por quadro.
- Nenhum teto é alterado para a cena passar. Mudar tetos é decisão separada, com base no relatório.
- Cenas e replays são determinísticos no que pedem; a ordem de conclusão da GPU pode variar. Cada medida usa a mediana de `--repeat` rodadas, 3 por padrão.
- Regra 14: `untracked_frees = 0` em todas as cenas com `--full-teardown`.

## 4. Fases

- **Fase 1 — Base (`STS-01`..`STS-04`)**: contadores, parâmetros, gerador e comando, com `controle` e `stress_edicao` de ponta a ponta. Gate: a mesma cena repetida varia menos de 5%.
- **Fase 2 — Gráficos (`STS-05`..`STS-07`)**: captura de imagem, cenas gráficas e estresse de render.
- **Fase 3 — Mundo e simulação (`STS-08`..`STS-09`)**: edição, streaming, água, mobs, som, mods e a cena combinada.
- **Fase 4 — Primeiro levantamento (`STS-10`)**: rodar tudo no PC, publicar o relatório e registrar os achados.

## 5. Critérios de Aceite

1. `vox stress` roda todas as cenas sem ajuda e gera um relatório, mesmo que uma delas derrube o jogo.
2. Toda cena de estresse alcança 100% do teto do seu sistema ou diz por que não alcançou.
3. Cada sistema da tabela tem o comportamento no excesso classificado, com log e números.
4. Duas execuções da mesma versão têm quadro médio com diferença menor que 5%, sem limite por temperatura.
5. As cenas gráficas têm imagem salva em todos os pontos de vista e revisão do Ruan.
6. CI verde com 0 warnings; replay padrão sem regressão; `0 VUIDs` nas cenas gráficas com `--validation`.
