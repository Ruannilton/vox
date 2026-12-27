# Especificação de Feature: Sistema de Mods ECS via WASM (`vox-mod-sdk`)

| Campo | Detalhe |
| --- | --- |
| **Feature** | Suporte extensível a componentes e sistemas externos no `bevy_ecs` via WebAssembly |
| **Escopo** | `crates/vox-mod-abi`, `crates/vox-mod-sdk`, `crates/vox-mod-macros`, `crates/vox-engine`, `crates/vox-vpack`, `tools/vox-mod-studio` |
| **Runtime Alvo** | `bevy_ecs` (Host Rust) + `wasmtime` (Guest `wasm32-unknown-unknown`) |
| **Status** | Proposta Técnica (RFC) |

---

## 1. Visão Geral e Motivação

A engine utiliza `bevy_ecs` como runtime ECS e empacota conteúdo extensível nos formatos `.vmod` / `.vpack`. Para permitir que mods adicionem novas mecânicas de gameplay (componentes próprios, sistemas periódicos, reação a eventos e criação/alteração de entidades) no *start-up* da engine, o uso direto de bibliotecas nativas dinâmicas (`.dll` / `.so` / `.dylib`) apresenta barreiras severas em Rust: ausência de ABI estável (`#[repr(Rust)]`), acoplamento rígido à versão do compilador/crate, ausência de *sandbox* de segurança e necessidade de compilar binários distintos por sistema operacional e arquitetura.

Esta proposta especifica uma arquitetura de **mods ECS sobre WebAssembly (WASM)** apoiada por um SDK ergonômico (`vox-mod-sdk`). A solução aproveita as primitivas dinâmicas do `bevy_ecs` (`ComponentDescriptor::new_with_layout`, `QueryParamBuilder` e `FilteredEntityMut`) para registrar componentes e sistemas de mods diretamente nas tabelas nativas do `World` e no `Schedule` paralelo, escondendo toda a complexidade de ABI, buffers lineares e FFI do autor do mod.

### Objetivos Principais

* Permitir que mods registrem componentes POD (`#[repr(C)]`) e sistemas no *start-up*, interoperando diretamente com componentes nativos da engine (ex.: `Position`) e de outros mods.
* Manter o código do modder em Rust **100% seguro (zero `unsafe`)** e idiomático, próximo à ergonomia do próprio `bevy_ecs`.
* Eliminar gargalos de fronteira Host $\leftrightarrow$ WASM por meio de processamento em lotes SoA (*Structure of Arrays*) e comandos estruturais diferidos (*Deferred Commands*).
* Garantir isolamento completo (*sandbox* + orçamento de CPU via *fuel*), impedindo que falhas ou loops infinitos em mods derrubem ou travem a engine.
* Integrar metadados de reflexão de componentes ao empacotador `.vpack` e ao **Vox Mod Studio** para autoria visual de prefabs e JSON.



### Não-Objetivos (Fora de Escopo Inicial)

* Hot-reload de lógica WASM com migração automática de estado de componentes em memória durante uma sessão ativa.
* Acesso direto a ponteiros Vulkan, buffers de GPU ou execução de shaders a partir de módulos WASM (extensões de renderização/worldgen GPU continuam sob o contrato Slang).


* Armazenamento de tipos com alocação dinâmica na heap (`String`, `Vec`, `HashMap`) diretamente dentro de componentes ECS registrados por mods.

---

## 2. Arquitetura Proposta

### 2.1 Organização de Crates

* **`crates/vox-mod-abi` (`#![no_std]`):** Contrato binário compartilhado entre Host e Guest. Define `ABI_VERSION`, structs `#[repr(C)]` de componentes nativos expostos (`Position`, `Velocity`, `BlockPos`), `Entity`, `FrameHeader`, `BatchHeader`, `ColAccess`, descritores de reflexão e opcodes do buffer de comandos.
* **`crates/vox-mod-sdk`:** Biblioteca consumida pelo modder em Rust. Encapsula os buffers lineares (`SCRATCH_BUF`, `CMD_BUF`, `EVENT_BUF`), registro idempotente de componentes, `Query<Q>` multi-componente com verificação de aliasing, `Commands`, `Res<T>`, `EventReader<E>`/`EventWriter<E>` e a macro `export_mod!`.
* **`crates/vox-mod-macros` (`proc-macro`):** Fornece `#[derive(Component)]`, validando `#[repr(C)]` e restrição `Pod` em tempo de compilação, além de gerar automaticamente o esquema estático de reflexão de campos (nome, tipo primitivo, offset e tamanho).
* **`crates/vox-engine` (módulo `mod_runtime`):** Integra `wasmtime` ao `bevy_ecs`. Mantém o `ComponentRegistry` unificado (nativos + dinâmicos), instancia módulos pré-compilados (cache AOT), valida layouts, empacota lotes SoA no `Schedule`, drena `Commands`, despacha eventos e expõe *host functions* seguras de leitura/edição do mundo voxel.
* **Header C opcional (`include/vox_sdk.h`):** Wrapper fino sobre a mesma ABI `extern "C"`, permitindo que mods sejam escritos também em C, Zig ou Odin compilados para `wasm32`.

### 2.2 Fluxo de Execução (Start-up e Tick)

```mermaid
flowchart TD
    subgraph STARTUP["Fase 1: Start-up da Engine"]
        A["Carrega .vmod / cache AOT (.cwasm)"] --> B["Valida mod_abi_version()"]
        B --> C["Executa mod_init()"]
        C --> D["Coleta PendingComponents, PendingSystems, Events e Reflexão"]
        D --> E["Materializa ComponentIds no ComponentRegistry (nativos + dinâmicos)"]
        E --> F["Constrói sistemas dinâmicos via QueryParamBuilder no Schedule paralelo"]
    end

    subgraph TICK["Fase 2: Execução por Tick no bevy_ecs"]
        G["Atualiza FrameHeader global (dt, tick, seed)"] --> H["Empacota lote SoA (BatchHeader + Entity + Colunas) no SCRATCH_BUF"]
        H --> I["Recarrega Fuel do Store e chama mod_run_system(id, ptr) (1 travessia)"]
        I --> J{"Trap ou Out-of-Fuel?"}
        J -- "Sim" --> K["Isola/Desativa mod e registra diagnóstico"]
        J -- "Não" --> L["Copia apenas colunas mutáveis WASM -> bevy_ecs (marca ChangeTicks)"]
        L --> M{"cmd_len > 0?"}
        M -- "Não" --> N["Fim do lote (Zero-Cost Commands)"]
        M -- "Sim" --> O["Drena CMD_BUF via commands.queue() com AlignedRawBytes"]
    end

    F --> G

```

### 2.3 Integração com a Engine Voxel Existente

* **Empacotamento e Prefabs:** O empacotador em `crates/vox-vpack` extrai a tabela de reflexão exportada pelo módulo `.wasm` durante o build/validação do `.vmod`, permitindo validar e serializar componentes customizados de entidades a partir de arquivos JSON/prefabs diretamente para buffers binários `#[repr(C)]`.
* **Vox Mod Studio:** A ferramenta em `tools/vox-mod-studio/` utiliza os metadados de reflexão para renderizar inspetores de propriedades (sliders, campos numéricos, checkboxes) de componentes definidos por mods sem código de UI manual.
* **Mundo Voxel e Estruturas:** Em vez de expor ponteiros internos dos chunks, o host fornece *host functions* controladas que consultam o **Mirror CPU** (`voxel_mirror.rs`, heightmaps e IDs de bloco) e enfileiram alterações de terreno via `StampBuffer` / `neighbor_edits`, mantendo paridade com o pipeline de chunks e multiblocos (`voxel_multiblock.rs`).



---

## 3. Requisitos Funcionais (RF)

| ID | Categoria | Descrição do Requisito | Critério de Aceitação |
| --- | --- | --- | --- |
| **RF-01** | Ciclo de Vida | O host deve descobrir, validar e carregar módulos `.wasm` declarados no manifesto dos `.vmod` ativos durante o *start-up* da engine, respeitando a ordem de dependências entre mods. | Módulos válidos inicializam antes do primeiro tick do `Schedule`; incompatibilidade de versão ABI ou arquivo corrompido gera erro descritivo sem crash. |
| **RF-02** | Componentes Dinâmicos | Mods devem poder registrar novos componentes ECS identificáveis por namespace canônico (ex.: `"meu_mod:counter"`) informando tamanho e alinhamento (`std::alloc::Layout`). | O `bevy_ecs` registra o componente via `ComponentDescriptor::new_with_layout`, atribuindo um `ComponentId` real armazenado em `StorageType::Table`. |
| **RF-03** | Compartilhamento de Componentes | Mods devem poder ler e escrever componentes nativos expostos pela engine (ex.: `"vox:position"`) e componentes registrados por outros mods, referenciando-os pelo nome canônico. | O `ComponentRegistry` resolve para o `ComponentId` existente se o `Layout` for idêntico e rejeita o carregamento do mod caso haja divergência de tamanho/alinhamento. |
| **RF-04** | Queries Multi-Componente | O `vox-mod-sdk` deve suportar tuplas de até 16 colunas combinando `Entity`, `&C` e `&mut C` (ex.: `Query<(Entity, &Position, &mut Counter)>`). | `Query::iter()` só compila para queries exclusivamente de leitura (`ReadOnlyQueryTuple`); `Query::iter_mut()` permite acesso mutável seguro aos dados do lote SoA. |
| **RF-05** | Validação de Aliasing e Paralelismo | O SDK e o host devem impedir conflitos de aliasing em uma mesma query (ex.: `(&mut T, &T)` ou `(&mut T, &mut T)`) e registrar os acessos exatos (`ref_id` / `mut_id`) no `QueryParamBuilder`. | Conflitos de aliasing falham no `mod_init` com mensagem clara; sistemas WASM sem conflito de escrita executam em paralelo com sistemas nativos no `Schedule`. |
| **RF-06** | Comandos Estruturais (`Commands`) | Sistemas de mods devem poder emitir `spawn`, `despawn`, `insert<C>` e `remove<C>` de forma diferida, incluindo encadeamento de múltiplos `insert` em uma entidade recém-criada (`EntityTarget::temp`) no mesmo lote. | Todas as operações são serializadas no `CMD_BUF` e aplicadas ao final do sistema via `Commands::queue`, resolvendo IDs temporários para `Entity` reais do `bevy_ecs`. |
| **RF-07** | Recursos Globais (`Res<T>`) | O SDK deve expor recursos globais somente-leitura da engine (como `Res<Time>` com `dt`, `elapsed`, `tick_count` e `Res<WorldInfo>` com `seed`) sem exigir chamadas FFI por acesso. | O host atualiza um bloco `FrameHeader` único na memória linear no início de cada tick; sistemas acessam `res.dt()` diretamente em memória local. |
| **RF-08** | Eventos em Lote (`EventReader` / `EventWriter`) | Mods devem poder se inscrever para ler eventos da engine ou de outros mods (ex.: `BlockBroken`, `EntityDamaged`) e emitir novos eventos POD em lote. | Eventos acumulados no tick são empacotados em um buffer linear dedicado (`EVENT_BUF`) antes da chamada do sistema; eventos emitidos pelo mod são drenados para os `Events<E>` do `bevy_ecs`. |
| **RF-09** | Macro `#[derive(Component)]` e Reflexão | A crate `vox-mod-macros` deve fornecer `#[derive(Component)]` que valide `#[repr(C)]` + campos `Pod` em tempo de compilação e emita metadados estáticos de reflexão (nome, tipo e offset de cada campo). | Tentar derivar `Component` em struct com `String`/`Vec` ou sem `#[repr(C)]` falha na compilação; o host e o `vox-mod-studio` conseguem ler o esquema de campos via export `mod_reflect_ptr`. |
| **RF-10** | Interação com Mundo Voxel | O host deve disponibilizar *host functions* seguras para que mods consultem blocos/heightmap no Mirror CPU (`get_block(x, y, z)`, `get_surface_y(x, z)`) e enfileirem mutações de voxels (`queue_set_block(x, y, z, block_id)`). | Consultas retornam dados consistentes do Mirror CPU sem bloquear a GPU; mutações são convertidas em `StampBuffer` / `neighbor_edits`.

 |
| **RF-11** | Interoperabilidade Multi-Linguagem | Todo o protocolo entre host e guest deve operar exclusivamente sobre uma ABI `extern "C"` com tipos escalares e buffers lineares alinhados. | Um mod mínimo escrito em C ou Zig compilado para `wasm32-unknown-unknown` consegue registrar um componente e executar um sistema sem alterações no host. |
| **RF-12** | Etapas de Agendamento (*Stages / Sets*) | O `App::add_system` deve permitir associar sistemas a conjuntos de execução bem definidos da engine (ex.: `FixedUpdate`, `PostBlockEdit`, `PrePhysics`). | O host injeta cada sistema dinâmico no `Schedule` / `SystemSet` correspondente no `bevy_ecs`. |

---

## 4. Requisitos Não Funcionais (RNF)

### 4.1 Desempenho e Orçamento de Frame

* **RNF-01 (Batching SoA — Fronteira Única):** O processamento de entidades deve ocorrer sempre em lotes contíguos no `SCRATCH_BUF` (alinhamento de 16 bytes por coluna), limitando as travessias Host $\leftrightarrow$ WASM a **1 chamada por lote** (nunca por entidade).
* **RNF-02 (Zero Alocações no Hot Path):** A execução por tick de sistemas que não emitem `Commands` (`cmd_len == 0`) deve operar sem alocações de heap no guest e reutilizando buffers pré-alocados no host (`Vec<Entity>` persistente por sistema no lugar de alocar a cada tick).
* **RNF-03 (Atualização Seletiva de Memória):** Após o retorno de `mod_run_system`, o host deve copiar de volta para as tabelas do `bevy_ecs` **exclusivamente as colunas marcadas como mutáveis** (`writable == 1`), preservando a precisão dos `ChangeTicks` do Bevy.
* **RNF-04 (Start-up Rápido via Cache AOT):** Módulos `.wasm` compilados pelo Cranelift (`wasmtime::Module::serialize`) devem ser cacheados em disco por hash SHA-256 (análogo ao cache SPIR-V em `bin/cache/`), mantendo o tempo de carregamento de mods pré-compilados abaixo de **5 ms por módulo**.


* **RNF-05 (Eficiência de CPU):** Loops de processamento puro sobre arrays SoA dentro do WASM devem atingir desempenho comparável a 70%–90% do código nativo, com overhead de empacotamento + travessia inferior a **0,1 ms para lotes de 1.000 entidades** (componentes $\le 32$ bytes).

### 4.2 Segurança e Isolamento (Sandbox)

* **RNF-06 (Sandbox Estrito):** Instâncias WASM não devem receber capacidades WASI de sistema de arquivos, rede, processos ou variáveis de ambiente. Todo acesso externo ocorre apenas pelas *host functions* explicitamente vinculadas no `wasmtime::Linker`.
* **RNF-07 (Limite de CPU via Fuel):** O `wasmtime::Engine` deve habilitar `consume_fuel(true)` com orçamento configurável por mod/tick (ex.: `1_000_000` unidades de *fuel* por tick). Mods que estourarem o orçamento devem ser interrompidos deterministicamente antes de afetar o *frame time* da engine.
* **RNF-08 (Isolamento de Falhas / Fault Containment):** Qualquer *trap* WASM (divisão por zero, *panic*, acesso fora dos limites, estouro de pilha ou *out-of-fuel*) deve ser capturado pelo host, registrar o stack trace/diagnóstico no log e colocar o mod em estado `Quarantined` (desativado) sem encerrar a engine ou corromper o `World`.
* **RNF-09 (Limite de Memória Linear):** Cada instância de mod deve ter um teto configurável de memória linear via `wasmtime::StoreLimits` (ex.: 16 MB padrão por mod), prevenindo ataques ou vazamentos de RAM (*OOM*).

### 4.3 Estabilidade de ABI, Memória e Concorrência

* **RNF-10 (Versionamento Estrito de ABI):** O módulo deve exportar `mod_abi_version() -> u32`. Mudanças incompatíveis nos layouts de `vox-mod-abi` incrementam a versão major; o host rejeita módulos incompatíveis antes de invocar `mod_init`.
* **RNF-11 (Independência de Compilador):** Atualizações da versão do `rustc` ou do `bevy_ecs` na engine não devem quebrar binários `.wasm` existentes enquanto `ABI_VERSION` permanecer compatível.
* **RNF-12 (Segurança de Alinhamento e Limites):** Todas as leituras na memória linear do WASM realizadas pelo host devem passar por validação de intervalos (*bounds check*). Inserções dinâmicas no `bevy_ecs` (`insert_by_id`) devem garantir alinhamento exato do `Layout` via buffer alinhado (`AlignedRawBytes`), evitando *Undefined Behavior*.
* **RNF-13 (Escalabilidade Multi-Thread):** Como `wasmtime::Store` não é `Sync`, a arquitetura deve evoluir de um único `Mutex<WasmModRuntime>` por mod para **instâncias/stores isoladas ou pool por sistema sem estado compartilhado** (ou agrupamento por mod no escalonador) quando múltiplos sistemas do mesmo mod precisarem rodar em paralelo.

### 4.4 Portabilidade, Observabilidade e Experiência de Desenvolvimento

* **RNF-14 (Binário Único Multiplataforma):** O mesmo arquivo `.wasm` distribuído dentro de um `.vmod` deve rodar sem recompilação em Windows, Linux e macOS (arquiteturas x86_64 e ARM64).
* **RNF-15 (Instrumentação com Tracy Profiler):** Cada execução de sistema WASM no host deve emitir zonas de perfilamento no **Tracy Profiler** contendo nome do mod, `system_id`, quantidade de entidades processadas, bytes de comandos drenados e *fuel* consumido.


* **RNF-16 (Ergonomia do SDK):** O modder em Rust não deve escrever blocos `unsafe`, ponteiros brutos, diretivas `#[no_mangle]` ou manipulação manual de buffers ao utilizar `vox-mod-sdk` e `vox-mod-macros`.

---

## 5. Contrato Resumido da ABI (`vox-mod-abi`)

### Exports Obrigatórios do Guest (`.wasm`)

| Símbolo Exportado | Assinatura C/WASM | Responsabilidade |
| --- | --- | --- |
| `mod_abi_version` | `() -> u32` | Retorna a constante `ABI_VERSION` compilada no mod. |
| `mod_scratch_ptr` / `mod_scratch_cap` | `() -> u32` | Endereço (alinhado a 16B) e capacidade do buffer SoA de lotes. |
| `mod_cmd_ptr` / `mod_cmd_cap` | `() -> u32` | Endereço (alinhado a 8B) e capacidade do buffer de `Commands`. |
| `mod_frame_ptr` | `() -> u32` | Endereço do `FrameHeader` gravado uma vez por tick pelo host. |
| `mod_reflect_ptr` / `mod_reflect_len` | `() -> u32` | Tabela binária de reflexão dos componentes gerada por `#[derive(Component)]`. |
| `mod_init` | `() -> ()` | Registro de componentes, eventos e sistemas no *start-up*. |
| `mod_run_system` | `(system_id: u32, batch_ptr: u32) -> u32` | Executa o sistema sobre o lote atual e retorna `cmd_len` (bytes gravados no `CMD_BUF`). |

### Imports Fornecidos pelo Host (`module = "engine"`)

| Símbolo Importado | Assinatura C/WASM | Responsabilidade |
| --- | --- | --- |
| `register_component` | `(name_ptr, name_len, size, align) -> u32` | Registra ou resolve um componente no `ComponentRegistry`, retornando o handle local. |
| `register_system` | `(system_id, stage_id, wants_entity, cols_ptr, cols_len, ev_reads_ptr, ev_reads_len)` | Declara assinatura completa de acesso do sistema para o `Schedule` do `bevy_ecs`. |
| `register_event` | `(name_ptr, name_len, size, align) -> u32` | Registra ou resolve um tipo de evento POD compartilhável entre engine e mods. |
| `voxel_get_block` | `(x: i32, y: i32, z: i32) -> u32` | Consulta de leitura rápida ao Mirror CPU (retorna `u32::MAX` se chunk não carregado). |
| `voxel_queue_set_block` | `(x: i32, y: i32, z: i32, block_id: u32) -> u32` | Enfileira edição de bloco no `StampBuffer` / `neighbor_edits`.

 |
| `log_message` | `(level: u32, msg_ptr: u32, msg_len: u32)` | Encaminha logs do mod com prefixo de namespace para o logger da engine. |

---

## 6. Riscos Técnicos e Mitigações

| Risco | Severidade | Mitigação Arquitetural |
| --- | --- | --- |
| **Contenção de `Mutex<Store>**` quando um mod registra vários sistemas independentes | Média | Separar sistemas de leitura/escrita disjuntos em instâncias *stateless* (ou pool de `Store`) ou agrupar execução por mod quando compartilharem estado global interno. |
| **Estouro de `CMD_BUF**` em um tick com muitos `spawn`/`insert` simultâneos | Alta | Permitir *flush* intermediário via *host function* `flush_commands(len)` quando `CMD_BUF` atingir o limite, mantendo o caminho rápido de 0 chamadas extras para lotes normais. |
| **Cópia de componentes grandes** no `SCRATCH_BUF` a cada tick | Média | Restringir componentes de mod a dados enxutos (ex.: aviso em compilação acima de 128 bytes), separar dados frios de dados quentes (arquétipos) e usar acesso direto por `Table` / arquétipo em vez de `query.get(entity)` por linha. |
| **Dessincronização de `Layout**` entre engine e mod após atualização de componente nativo | Alta | Validar `Layout` exato no `ComponentRegistry` durante o `mod_init`, somado ao `ABI_VERSION` verificado antes da inicialização. |
| **Mods maliciosos ou com loops infinitos** travando o tick da simulação | Crítica | Orçamento rígido de *fuel* (`consume_fuel`), limite de memória (`StoreLimits`) e quarentena automática de mods que disparem *trap*. |

---

## 7. Plano de Entrega Incremental

1. **Fase 1 — Núcleo ABI, SDK Base e Host (`vox-mod-abi`, `vox-mod-sdk`, `vox-engine`):**
* Implementar `ComponentRegistry`, empacotamento SoA multi-componente, `Commands` diferidos, validação de aliasing e sandbox com *fuel* + `StoreLimits`.
* Otimizar a cópia Host $\leftrightarrow$ WASM iterando por arquétipos/tabelas com buffers pré-alocados (eliminando `Vec<Entity>` por tick).


2. **Fase 2 — Recursos Globais e Eventos (`Res<T>`, `EventReader<E>` / `EventWriter<E>`):**
* Adicionar `FrameHeader` (`Res<Time>`, `Res<WorldInfo>`) e pipeline de eventos em lote (`BlockBroken`, `BlockPlaced`, `EntityDamaged`), além do suporte a `Stage`/`SystemSet`.


3. **Fase 3 — Proc-Macro e Reflexão (`vox-mod-macros`, `vox-vpack`, `vox-mod-studio`):**
* Implementar `#[derive(Component)]` com validação `#[repr(C)]` + `Pod` e emissão da tabela binária de reflexão.
* Integrar serialização JSON $\rightarrow$ binário no `vox-vpack` e inspetor visual de componentes de mods no `vox-mod-studio`.




4. **Fase 4 — Ponte Voxel, Cache AOT e Observabilidade:**
* Conectar *host functions* ao `voxel_mirror.rs` e `StampBuffer`.


* Adicionar cache AOT (`.cwasm`) em disco, zonas no **Tracy Profiler** e suíte de testes automatizados (incluindo mod de referência em Rust e em C).


## Proveniência de blocos

- Import `engine::voxel_get_provenance(x, y, z) -> u32`, com os bits `VOXEL_PROVENANCE_PLAYER_BUILT` (`1 << 0`), `VOXEL_PROVENANCE_STRUCTURE` (`1 << 1`) e `VOXEL_PROVENANCE_STRUCTURE_WEATHERING` (`1 << 2`); `0` é terreno natural.
- SDK (`vox-mod-sdk`): `voxel_get_provenance`, `voxel_provenance`, `is_player_built`, `is_structure_voxel` e `is_protected_from_nature`.
- Condição de regra `player_built` (`WorldCondition::PlayerBuilt`).
- Mensagem `vox:voxel_edit_refused` (`VoxelEditRefusedMessage`) quando a worker recusa uma edição da natureza.
