# Relatório Arquitetural: Geração de Mundo Extensível via Slang Link-Time Specialization

## 1. Visão Geral

Esta feature evolui o sistema atual de geração procedural de chunks (baseado em compute shaders e buffers de ruído `BiomeGlobals`, `BiomeDefinition` e `BiomeNoiseLayer`) para permitir que modders implementem **novos algoritmos de terreno e distribuição de blocos** em Slang, mantendo a compatibilidade com os parâmetros de ruído existentes.

A solução combina especialização estática em tempo de linkagem (*Link-Time Specialization*) com despacho dinâmico por bioma em tempo de execução (*Interface Type Conformance*).

---

## 2. Arquitetura em Duas Camadas

| Mecanismo Slang | Papel na Geração de Mundo | Momento de Resolução |
| --- | --- | --- |
| **`extern struct` + `extern static const**` | Substitui o pipeline global (`IWorldPipeline`) e injeta flags de otimização (`HAS_CUSTOM_BIOME_GENERATORS`) para eliminar código morto quando não há mods. | **Link-Time** (zero overhead em runtime) |
| **`interface` + `ITypeConformance` + `createDynamicObject**` | Permite vincular múltiplas implementações de `IBiomeGenerator` (padrão e mods) e alternar entre elas por bioma dentro do mesmo chunk. | **Runtime** (via ID inteiro no buffer de biomas) |

### Módulos da Arquitetura

* **`worldgen_api.slang`:** Define as interfaces `IBiomeGenerator` (anotada com `[anyValueSize(16)]`) e `IWorldPipeline`, além do helper `resolve_biome_generator(uint generator_type_id)`.
* **`worldgen_default.slang`:** Encapsula a lógica original da engine (`biome_height`, `worldgen_column` e `worldgen_block_at`) nas structs `DefaultLayeredBiomeGen` e `DefaultWorldPipeline`.


* **`worldgen_defaults_provider.slang`:** Fornece os `export` padrão quando nenhum mod sobrescreve o pipeline global.
* **Módulos de Mods (`.slang` / `.slang-module`):** Implementam `IBiomeGenerator` com lógicas customizadas (ex.: platôs, cavernas, ilhas flutuantes) e são anexados durante a montagem do shader.

---

## 3. Extensão de Dados (`BiomeDefinition`)

Para associar cada bioma ao seu algoritmo concreto sem recompilar a engine, a struct `BiomeDefinition` recebe dois campos adicionais:

* **`generator_type_id` (`uint`):** Índice de conformidade (`ITypeConformance`) registrado durante a linkagem (`0` representa `DefaultLayeredBiomeGen`).
* **`custom_params_address` (`uint64_t`):** Ponteiro opcional via *Buffer Device Address* (seguindo o padrão já adotado em `HiZGlobals` e `RtGlobals`) para que mods leiam parâmetros próprios além das camadas de ruído padrão.



---

## 4. Pipeline de Linkagem no Host (Vulkan + Slang API)

1. **Carregamento de IR (`loadModule`):** Carrega os módulos base (`worldgen_api`, `worldgen_default`, compute shader principal) e os módulos `.slang` / `.slang-module` dos mods ativos.
2. **Registro de Conformidades (`createTypeConformanceComponentType`):** Vincula `DefaultLayeredBiomeGen` (`ID = 0`) e cada struct de mod (`ID = 1..N`) à interface `IBiomeGenerator`, sincronizando os IDs com o buffer `BiomeDefinition` na GPU.
3. **Configuração de Link-Time:** Injeta um módulo de configuração exportando `ActiveWorldPipeline` e definindo `HAS_CUSTOM_BIOME_GENERATORS = true` (ou linka `worldgen_defaults_provider` caso não existam mods).
4. **Composição e Cache (`createCompositeComponentType` $\rightarrow$ `link`):** Gera o bytecode SPIR-V especializado, cria o `VkComputePipeline` e armazena o SPIR-V em disco indexado pelo hash dos módulos ativos para evitar recompilações em execuções futuras.

---

## 5. Restrições e Pontos de Atenção

* **Formato de distribuição dos mods:** Os mods devem ser distribuídos como código-fonte `.slang` ou IR pré-compilada `.slang-module` (nunca SPIR-V final), pois a linkagem de tipos ocorre antes da emissão do SPIR-V.
* **Unicidade de símbolos `export`:** Apenas um módulo na composição pode exportar `ActiveWorldPipeline` e `HAS_CUSTOM_BIOME_GENERATORS`; incluir o provedor padrão junto com um módulo de sobrescrita gera erro de linkagem.
* **Divergência de Wavefront:** Nas fronteiras entre biomas com `generator_type_id` distintos, o `createDynamicObject` compila para um `switch` em SPIR-V, executando ambos os caminhos sob máscara de execução — custo absorvido pela geração assíncrona de chunks.

---

## 6. Documentação Oficial do Slang

* **Link-Time Constants:** [https://shader-slang.org/slang/user-guide/link-time-specialization.html#link-time-constants](https://shader-slang.org/slang/user-guide/link-time-specialization.html#link-time-constants)
* **Link-Time Types:** [https://shader-slang.org/slang/user-guide/link-time-specialization.html#link-time-types](https://shader-slang.org/slang/user-guide/link-time-specialization.html#link-time-types)
* **Providing Default Settings:** [https://shader-slang.org/slang/user-guide/link-time-specialization.html#providing-default-settings](https://shader-slang.org/slang/user-guide/link-time-specialization.html#providing-default-settings)
* **Using Precompiled Modules with the API:** [https://shader-slang.org/slang/user-guide/link-time-specialization.html#using-precompiled-modules-with-the-api](https://shader-slang.org/slang/user-guide/link-time-specialization.html#using-precompiled-modules-with-the-api)
* **Additional Remarks:** [https://shader-slang.org/slang/user-guide/link-time-specialization.html#additional-remarks](https://shader-slang.org/slang/user-guide/link-time-specialization.html#additional-remarks)
* **Interfaces and Generics:** [https://shader-slang.org/slang/user-guide/interfaces-generics.html](https://shader-slang.org/slang/user-guide/interfaces-generics.html)