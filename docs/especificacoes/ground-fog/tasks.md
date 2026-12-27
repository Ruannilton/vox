# ground-fog — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-lobe0s` (as quatro features na mesma branch, a pedido do Ruan)
- **Atualizado em**: 2026-12-27
- **Próximo passo**: falta compilar e testar o código já juntado com a `main` 0.1.168 (com o Ruan), conferir no jogo e medir (Tracy, `0 VUIDs`, custo de GPU)
- **Bloqueios e achados**: Código completo. Neblina usa o mapa de biomas de `biome-tint`. O arquivo `fog_sim.py` passou em 2026-12-27 com erro abaixo de 0,01%.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Modelo

- [x] **GFG-01 — Simular a integral da neblina**
  - **Depende de**: —
  - **Escopo**: `tools/sim/fog_sim.py`: integral fechada contra soma numérica, com raio horizontal, para cima e para baixo.
  - **Validação**: `python tools/sim/fog_sim.py`: erro abaixo de 1% e nenhum valor inválido com raio horizontal.

- [ ] **GFG-02 — Escrever `lib/atmospheric_fog.slang`**
  - **Depende de**: `GFG-01`
  - **Escopo**: Função única de cor e quantidade; campos novos em `LightGlobals`, em Rust e em Slang.
  - **Validação**: `spirv-val --target-env vulkan1.4` e assert de tamanho em `vox test voxel_types`.

## Fase 2 — Aplicação

- [ ] **GFG-03 — Aplicar em todas as superfícies**
  - **Depende de**: `GFG-02`
  - **Escopo**: Composite, água, WBOIT e, se já existirem, nuvens, na ordem definida no plano.
  - **Validação**: Capturas de vale, lago e floresta. Com densidade zero, a imagem é idêntica à `main`.

- [ ] **GFG-04 — Tirar a neblina de interiores**
  - **Depende de**: `GFG-02`
  - **Escopo**: Usar `sky_exposure_at_surface` e a exposição na câmera.
  - **Validação**: `python tools/sim/sky_exposure_sim.py` e captura de porta de caverna.

## Fase 3 — Bioma e hora

- [ ] **GFG-05 — Ligar densidade e cor ao bioma e à hora**
  - **Depende de**: `GFG-03`, `GFG-04`
  - **Escopo**: Mistura na CPU com suavização, curva de madrugada, valores iniciais para os biomas do `core`.
  - **Validação**: `vox test atmospheric_fog` e caminhada de um prado a um pântano sem degrau.

- [ ] **GFG-06 — Adicionar opção no jogo**
  - **Depende de**: `GFG-05`
  - **Escopo**: `[graphics] ground_fog = off | on`, painel e launcher.
  - **Validação**: `vox test config`.

## Fase 4 — Fechamento

- [ ] **GFG-07 — Medir no PC e documentar**
  - **Depende de**: `GFG-06`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName ground-fog` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
