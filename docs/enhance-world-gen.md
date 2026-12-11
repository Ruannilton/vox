# Relatório Final de Arquitetura: Novo Pipeline Topográfico, Grafos Modulares de Ruído e Pós-Processamento na CPU

A reavaliação crítica das decisões propostas para a evolução do sistema de geração procedural da **Vox Engine** (base em Rust + Vulkan 1.4 + Slang) confirma que a direção arquitetural — inverter o fluxo para **`Relevo -> Erosão -> Clima -> Bioma 3D`**, modularizar ruídos via **`eval_graph_value(x, z, graph_id)`**, introduzir **pós-processamento na CPU** antes da conclusão do chunk e criar um **editor visual de nós no Vox Mod Studio** — resolve gargalos estruturais importantes do modelo atual.

Contudo, o exame detalhado contra as restrições reais da GPU (ocupação de registradores, divergência de *warps*, largura de banda PCIe), da sincronização de streaming e da paridade com o LOD Coarse (`8³`) revelou **cinco riscos técnicos críticos** nas propostas iniciais que exigem ajustes antes da implementação.

---

## 1. Reavaliação Crítica das Decisões (Pontos de Risco e Correções)

### 1.1 Pipeline Topográfico (`Relevo -> Erosão -> Clima -> Bioma 3D`)

**O que se mantém sólido:**

* Tornar o relevo global e contínuo elimina o loop de *blending* multi-bioma (`smoothstep`) dentro de `evaluate_column` e impede artefatos artificiais de transição entre biomas de altitudes incompatíveis.


* Aplicar *lapse rate* orográfico na temperatura e selecionar o bioma no espaço 3D `(T, H, h_norm)` entrega coerência geomorfológica nativa (picos nevados, vales úmidos, encostas rochosas).

**Falhas identificadas na abordagem inicial e correções:**

1. **Bug latente de oitavas no `FastNoiseLite`:**
* *Problema:* Na implementação atual (`worldgen_api.slang` e `crates/vox-vpack/src/worldgen.rs`), `worldgen_noise_2d` configura `noise_state.octaves = octaves`, mas mantém o padrão `FNL_FRACTAL_NONE`, fazendo com que todas as camadas avaliem apenas 1 oitava.


* *Correção obrigatória:* Ativar explicitamente `FNL_FRACTAL_FBM` quando `octaves > 1` (e configurar `lacunarity` e `gain`) de forma idêntica em Slang e Rust.


2. **Desperdício de 87,5% das threads e pressão de VGPR no `generate_voxels`:**
* *Problema:* Hoje `generate_voxels` usa `[numthreads(8, 8, 8)]` e avalia `worldgen_column` apenas em `local_id.y == 0`. Com grafos modulares mais pesados (relevo + erosão + clima), `448` das `512` threads de cada *workgroup* ficam ociosas na barreira enquanto carregam o alto custo de registradores (VGPRs) do `FastNoiseLite` e do avaliador de grafos. Além disso, o shader não tem acesso fácil à altura das colunas vizinhas nas bordas `0` e `31` para calcular declividade ($\vert{}\nabla h\vert{}$).


* *Correção recomendada:* **Separar a geração em dois passes de compute:**
* **Passe 1A (`worldgen_columns_2d`, `[numthreads(8, 8, 1)]`):** Avalia uma grade 2D de **`34 × 34` colunas** por chunk (`32 × 32` + halo de 1 voxel em cada borda) com **100% de ocupação de *wavefront***, gravando `(height, biome_index)` em um buffer transiente compacto (`~4,6 KB` por chunk no lote).
* **Passe 1B (`generate_voxels`, `[numthreads(8, 8, 8)]`):** Torna-se um kernel 3D ultraleve sem `FastNoiseLite` e sem VM de grafos; apenas lê o tile `34 × 34`, calcula a **declividade exata $\vert{}\nabla h\vert{}$ em 4 instruções** (para expor pedra automaticamente em penhascos e ravinas) e escreve a estratigrafia vertical.




3. **Bandeamento vertical de biomas em encostas íngremes:**
* *Problema:* Em Voronoi 3D `(T, H, h_norm)`, paredões quase verticais atravessam várias faixas de altitude em poucos voxels horizontais, podendo gerar faixas estreitas artificiais de múltiplos biomas na mesma parede.
* *Correção:* Combinar um *jitter* climático de baixa amplitude (`±0.03` de ruído de alta frequência) na escolha de superfície com a regra de declividade ($\vert{}\nabla h\vert{} > \text{limiar} \Rightarrow \text{bloco\_profundo}$), mascarando transições abruptas em paredões.



---

### 1.2 Grafos Modulares (`eval_graph_value`) na GPU: VM Interpretada vs. Slang Codegen

**O que se mantém sólido:**

* Tratar cada grafo como um módulo autocontido (`core:base_terrain`, `core:erosion`, `core:temperature`, `core:humidity`) referenciado por `graph_id` desacopla totalmente o pipeline de terreno dos dados dos mods.

**Falhas identificadas na abordagem inicial e correções:**

1. **Explosão de VGPR com pilha de `SubGraph` em runtime:**
* *Problema:* Manter `float regs[32]` por thread e suportar chamadas aninhadas de `SubGraph` em tempo de execução (até 4 níveis) consome `64+` VGPRs extras por thread, causando *register spilling* para a memória local da GPU e derrubando a ocupação.
* *Correção obrigatória:* **Proibir pilha de chamadas em runtime na GPU.** O compilador de grafos em `crates/vox-vpack` deve fazer ***inlining* estático de todos os sub-grafos** em tempo de empacotamento (detectando ciclos antes), reduzindo o grafo final a um DAG plano único com alocação de registradores por *linear scan* limitada a `regs[16]`.


2. **Avaliação redundante entre módulos:**
* *Problema:* Se `erosion` e `temperature` invocarem `base_terrain` ou *Domain Warp* separadamente via `eval_graph_value(x, z, id)`, o mesmo ruído será recalculado várias vezes na mesma coluna.
* *Correção:* Introduzir um nó de entrada de contexto (`NoiseNodeKind::ContextInput`) que injeta valores já calculados no pipeline (`raw_x/z`, `warped_x/z`, `base_height`, `eroded_height`) diretamente nos registradores iniciais `regs[0..5]`. Assim, cada módulo continua testável isoladamente no Studio (com sliders simulando as entradas), mas na GPU cada ruído roda **uma única vez**.


3. **Arquitetura Híbrida: Bytecode VM (Studio/CPU) + Geração de Código Slang (Engine GPU):**
* A engine já possui `crates/vox-engine/src/slang_linker.rs` fazendo especialização em tempo de linkagem com cache SPIR-V em `bin/cache/worldgen/`. Vale comparar os dois modos de execução na GPU:





| Critério | VM Linearizada (Bytecode SSBO) | Slang Codegen AOT (`slang_linker.rs`) |
| --- | --- | --- |
| **Performance na GPU** | Boa (em passe 2D dedicado), mas paga fetch de instruções + `switch` dinâmico | **Máxima** (otimização LLVM/SPIR-V, zero `switch`, alocação nativa de registradores, *short-circuit* real) |
| **Hot-reload de parâmetros** | Instantâneo (atualiza SSBO) | **Instantâneo** (se escalares forem lidos de um `StructuredBuffer<float> graph_params`) |
| **Hot-reload de topologia** | Instantâneo | Recompila Slang via `slangc` (~100–300 ms, cacheado por hash) |
| **Paridade CPU / Mod Studio** | Direta (mesmo interpretador) | Exige manter o interpretador bytecode em `vox-vpack` para CPU/Studio |

* **Veredito:** Implementar primeiro a **VM linearizada com *inlining* estático (`regs[16]`)** — mais simples, com paridade garantida entre GPU, CPU e `vox-mod-studio` — e manter a IR do grafo limpa para, em uma fase posterior (caso o perfilamento no Tracy mostre gargalo em `worldgen_columns_2d`), gerar funções Slang nativas via `slang_linker.rs` lendo os parâmetros mutáveis de um buffer plano.

---

### 1.3 Etapa de Pós-Processamento na CPU no Ciclo de Vida do Chunk

**O que se mantém sólido:**

* Dar acesso à CPU ao resultado gerado pela GPU antes do chunk ser exposto ao culling/render/física permite gerar estruturas complexas (incluindo scripts `.wasm` em `mods/core/scripts/`), registrar multiblocos e eliminar o passe separado `probe_worldgen_columns` para estruturas de chunk.



**Falhas graves identificadas na proposta inicial e correções:**

1. **Risco de Deadlock no `mirror_export_ring`:**
* *Problema:* Segurar o `mirror_ring_slot` ocupado enquanto a CPU espera chunks vizinhos ficarem prontos para posicionar árvores/estruturas que cruzam bordas cria uma condição clássica de *deadlock*: todos os slots do ring ficam travados aguardando vizinhos que não conseguem slots livres para gerar.
* *Correção obrigatória:* **Desacoplar o *ring buffer* da GPU do cache de pós-processamento da CPU.** Assim que o `timeline_value` da geração GPU completa, o `voxel_worker.rs` copia imediatamente os dados do `mirror_export_ring` (`HOST_CACHED`) para o **Mirror CPU** (`voxel_mirror.rs`) e **libera o `mirror_ring_slot` na mesma hora**. O estado `AwaitingCpuPostProcess` opera exclusivamente sobre a RAM da CPU, sem nunca prender recursos da fila de download da GPU.


2. **Tráfego PCIe dobrado e retenção de VRAM densa (`temporary_dense_chunks`):**
* *Problema:* Pausar o pipeline GPU antes do `pack_chunk`, fazer *readback* de `64 KB`, editar na CPU e subir os `64 KB` inteiros de volta via `unpack_mirror_to_dense` dobra o tráfego PCIe e exige manter dezenas de megabytes de chunks densos não compactados na VRAM.
* *Correção recomendada (**Pack-First + Sparse Delta Return**):*
* Na **Fase 1 (GPU)**, executar `worldgen_columns_2d -> generate_voxels -> pack_chunk` em sequência contínua, **mas manter o slot invisível** (`ChunkSlotLifecycle::PendingCpuPostProcess`, fora da lista de culling/Hi-Z e da física). Isso libera `temporary_dense_chunks` imediatamente.
* Na **Fase 2 (CPU)**, o worker lê o `mirror_heightmap_ring` (`2 KB`) e o `mirror_export_ring` (`64 KB`, alocado como `HOST_VISIBLE | HOST_CACHED`), copia para o Mirror CPU, libera o ring slot e executa o pós-processamento (estruturas Wasm, multiblocos, detalhes locais).
* **Caminho Rápido (Zero-Upload):** Se o pós-processamento da CPU não gerou nenhuma modificação de voxel naquele chunk (caso comum em chunks subterrâneos, aéreos ou planícies sem estruturas), o slot transita **imediatamente para `Ready**` — zero upload PCIe e zero passe extra na GPU.
* **Caminho com Edições (Sparse Deltas):** Se houve alterações, a CPU envia **apenas os voxels alterados** pelo pipeline já existente de `stamp_jobs` / `stamp_edits` (`bindings 46–49` / `edit.slang`) (centenas de bytes em vez de `64 KB`). Assim que o `timeline_value` do stamp/repack conclui, o slot transita para `Ready`.






3. **Desincronização Visual (*Pop-in*) com o LOD Coarse (`8³`):**
* *Problema:* O kernel `lod_generate` (`worldgen_lod.slang`) avalia chunks distantes diretamente na GPU quando `source_full_slot == 0xFFFFFFFF`. Se o pós-processamento na CPU alterar a macro-topografia (esculpir rios largos, grandes crateras ou alterar o nível do terreno), o jogador verá o terreno "mudar de forma" ao se aproximar.


* *Regra arquitetural inviolável:* **Toda macro-geometria (relevo, ravinas, planaltos, leitos de rios) deve ser 100% determinística nos grafos GPU** (espelhada igualmente em `worldgen_columns_2d` e `lod_generate`). A etapa de pós-processamento na CPU deve ficar restrita a **estruturas, vegetação Wasm, multiblocos e edições locais** (que já possuem integração com `coarse_stamp_jobs`).





---

### 1.4 Editor Visual de Nós no Vox Mod Studio

**O que se mantém sólido:**

* Aproveitar a pilha já existente em `tools/vox-mod-studio/` (`egui`, `noise_preview.rs`, `gl_renderer.rs`, `slang_validator.rs`) para construir e depurar grafos visualmente reduz drasticamente o tempo de iteração de biomas e relevo.



**Ajustes recomendados:**

* **Separação clara entre Formato de Autoria e Formato de Runtime:**
* Nos mods (`.vmod` / `mods/core/worldgen/graphs/*.vgraph.json`), salvar a topologia visual (posição `(x, y)` dos nós, comentários, conexões) e os metadados semânticos.
* No `.vpack` (`crates/vox-vpack/src/format.rs`), descartar todos os metadados de UI e gravar apenas o array compactado de `NoiseGraphHeader`, `NoiseNodeOp` (já com *inlining* de sub-grafos e alocação de registradores) e a tabela de parâmetros escalares.


* **Tipagem estática nos pinos e visualização de custo:**
* Tipar pinos (`Float`, `Vec2`, `Mask`) e exibir no canto do editor um contador em tempo real de **instruções compiladas, registradores usados (`X / 16`) e total de amostras de ruído** por módulo — dando feedback imediato ao autor do mod sobre o impacto na GPU.



---

## 2. Arquitetura Final Consolidada

### 2.1 Fluxo Ponta a Ponta (Geração + Pós-Processamento CPU)

```mermaid
flowchart TD
    subgraph GPU_P1["Fase 1: Geração Base na GPU (Compute)"]
        A["Passe 1A: worldgen_columns_2d (34x34 + halo)"] --> B["eval_graph_value: Relevo -> Erosão -> Clima -> Bioma 3D"]
        B --> C["Passe 1B: generate_voxels (32x32x32) + Declividade |∇h|"]
        C --> D["pack_chunk (Paleta + Bitmasks) — Slot OCULTO"]
        C --> E["Exporta mirror_export_ring (64 KB) + heightmap (2 KB)"]
    end

    E -->|"Timeline Semaphore sinalizado"| F

    subgraph CPU_P2["Fase 2: Pós-Processamento na CPU (voxel_worker.rs)"]
        F["Copia ring HOST_CACHED -> Mirror CPU & LIBERA ring slot"]
        F --> G["Executa Pós-Processamento (Estruturas Wasm, Multiblocos, Regras CPU)"]
        G -->|"0 edições"| K
        G -->|"N edições esparsas"| H["Emite StampBuffer / neighbor_edits"]
    end

    H --> I

    subgraph GPU_P3["Fase 3: Commit Esparso na GPU (Opcional)"]
        I["Aplica stamp_jobs (full + coarse) e atualiza bitmasks"]
    end

    I -->|"Timeline Semaphore sinalizado"| K["ChunkSlotLifecycle::Ready (Culling, Mesh Shaders, RT e Física)"]

```

### 2.2 Máquina de Estados Final do Slot (`crates/vox-engine/src/voxel_types.rs`)

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkSlotLifecycle {
    Free,
    /// Fase 1: GPU rodando worldgen_columns_2d -> generate_voxels -> pack_chunk
    GpuGeneratingBase {
        timeline_value: u64,
        mirror_ring_slot: u32,
    },
    /// Fase 2: Ring já foi copiado para o Mirror CPU e LIBERADO (zero deadlock).
    /// Chunk permanece invisível aguardando pós-processamento/estruturas na CPU.
    CpuPostProcessing,
    /// Fase 3 (apenas se CPU emitiu deltas): GPU aplicando stamp_edits esparsos.
    GpuApplyingPostEdits {
        timeline_value: u64,
    },
    /// Fase 4: Visível para Hi-Z Culling, Mesh Shaders, Path Tracing e Física.
    Ready,
}

```

### 2.3 Contratos de Dados Consolidados (`vox-vpack` + `lib/gpu_types.slang`)

* **`BiomeGlobals` (64 B):** Mantém `offset_mundial`, `semente`, `num_biomas`, `num_graphs`, os 4 IDs de entrada do pipeline (`terrain_graph_id`, `erosion_graph_id`, `temperature_graph_id`, `humidity_graph_id`), `sea_level`, `lapse_rate`, `height_scale` e `cliff_slope_threshold`.
* **`BiomeDefinition` (64 B):** Substitui `layer_start` / `layer_count` por `altura_ideal` (`f32`) e `peso_altura` (`f32`), mantendo `centro_climatico`, blocos de estratigrafia, flags de plantas, `packed_structures` e `generator_type_id`.


* **`NoiseGraphHeader` (16 B):** `op_start`, `op_count`, `seed_salt`, `default_value`.
* **`NoiseNodeOp` (64 B):** `kind` (`Noise2D`, `Constant`, `ContextInput`, `MathBinary`, `Interpolate`, `ThresholdGate`, `Remap`, `DomainWarp`, `Output`), `sub_op`, `dst_reg` (`0..15`), `src_a/b/c`, `jump_if_false`, `seed_offset`, `param0..3`, `octaves`, `noise_type`.

---

## 3. Matriz de Riscos e Mitigações

| Risco Identificado | Severidade | Mitigação Definida na Arquitetura Final |
| --- | --- | --- |
| **Deadlock no `mirror_export_ring**` ao esperar vizinhos no pós-processamento | **Crítica** | Copiar imediatamente do ring `HOST_CACHED` para o Mirror CPU e liberar o `mirror_ring_slot` antes de aguardar vizinhos |
| **Spilling de VGPRs** por recursão de `SubGraph` na GPU | **Alta** | *Inlining* estático de sub-grafos no empacotador `.vpack` + limite rígido de `16` registradores via *linear scan* |
| **Pop-in entre LOD Coarse (`8³`) e Chunks Full (`32³`)** | **Alta** | Manter toda macro-geometria (relevo/erosão/rios) determinística nos grafos GPU; limitar pós-processamento CPU a estruturas/detalhes locais |
| **87,5% de threads ociosas** avaliando grafos em `generate_voxels` | **Média** | Extrair passe 2D dedicado `worldgen_columns_2d` (`34 × 34` com halo), liberando declividade $\vert{}\nabla h\vert{}$ sem ruído extra |
| **Overhead PCIe de re-upload de `64 KB**` por chunk pós-processado | **Média** | Estratégia *Pack-First + Sparse Delta Return*: `0` bytes enviados se não houver edição; apenas `stamp_edits` esparsos quando houver |
| **Oitavas ignoradas** no `FastNoiseLite` (`FNL_FRACTAL_NONE`) | **Média** | Ativar `FNL_FRACTAL_FBM` quando `octaves > 1` simultaneamente em `worldgen_api.slang` e `crates/vox-vpack/src/worldgen.rs`

 |

---

## 4. Roteiro de Implementação Recomendado

A execução em 5 etapas incrementais permite validar cada camada com os simuladores (`tools/sim/worldgen_link_sim.py`, `biomes_sim.py`, `heightmap_sim.py`) e testes E2E (`tests/e2e_vs34/`) já presentes no repositório:

1. **Fase 1 — IR de Grafos e VM Compartilhada (`crates/vox-vpack` + `worldgen_api.slang`):**
* Corrigir o suporte a multi-oitavas (`FNL_FRACTAL_FBM`) em Slang e Rust.
* Implementar `NoiseGraphHeader`, `NoiseNodeOp`, o compilador topológico com *inlining* de sub-grafos e alocação em `16` registradores, além dos avaliadores idênticos em Rust e Slang (`eval_graph_value`).
* Validar paridade bit-a-bit (dentro de $\epsilon = 10^{-5}$) entre CPU e GPU via testes unitários no `vox-vpack`.


2. **Fase 2 — Passe 2D com Halo e Pipeline Topográfico (`mods/core/worldgen/` + `worldgen_chunk.slang` + `worldgen_lod.slang`):**
* Introduzir `worldgen_columns_2d` (`34 × 34`), atualizar `generate_voxels` para consumir o tile + declividade $\vert{}\nabla h\vert{}$, e migrar `CoreClimatePipeline` para `CoreTopographicPipeline` usando os 4 grafos base do `mod core`.
* Garantir que `lod_generate` consuma os mesmos 4 grafos para eliminar *pop-in*.


3. **Fase 3 — Ciclo de Vida *Pack-First* com Pós-Processamento na CPU (`voxel_types.rs`, `voxel_gpu.rs`, `voxel_worker.rs`):**
* Garantir alocação `HOST_CACHED` para `mirror_export_ring` e `mirror_heightmap_ring` (com `invalidate_mapped_memory_ranges` quando não coerente).
* Implementar a máquina de estados em 4 fases (`GpuGeneratingBase -> CpuPostProcessing -> GpuApplyingPostEdits -> Ready`) com liberação imediata do ring slot e caminho *zero-upload* para chunks sem edições.
* Migrar a geração de estruturas/Wasm (`voxel_multiblock.rs`) para consumir o heightmap do estágio `CpuPostProcessing`, desativando o uso de `probe_worldgen_columns` no streaming rotineiro de chunks.


4. **Fase 4 — Editor Visual de Nós no Vox Mod Studio (`tools/vox-mod-studio/`):**
* Adicionar a aba `Worldgen Graph` com edição de `.vgraph.json`, validação de ciclos/tipos em tempo real, indicadores de custo (instruções/registradores) e preview 2D + corte transversal via `noise_preview.rs`.


5. **Fase 5 — Perfilamento no Tracy e Otimização Opcional (Slang Codegen):**
* Capturar métricas via `run_tracy.bat` / `run_perf_capture.ps1` comparando tempo de GPU de `worldgen_columns_2d` e latência fim-a-fim do streaming de chunks.


* Caso a VM bytecode represente fração relevante do frame time de compute, ativar a emissão de Slang AOT em `slang_linker.rs` mantendo os parâmetros escalares em buffer dinâmico.



Se quiser seguir imediatamente para o código, o ponto de partida mais limpo e sem risco de regressão é a **Fase 1** (`NoiseNodeOp`, compilador de grafos com *inlining* em `crates/vox-vpack` e `eval_graph_value` em `worldgen_api.slang`). Deseja que eu especifique e gere a implementação dessa primeira fase?