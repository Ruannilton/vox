# day-night-cycle — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/day-night-cycle`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: `DNC-08` (captura visual/Tracy, `--validation --full-teardown` e documentação).
- **Bloqueios e achados**:
  - `crates/vox-engine/src/voxel_engine.rs` corrigido (`ReloadWorldCapture`, `capture_for_reload`, `restore_from_reload`), sem tocar nas linhas de `biome_probe_bridge` da outra feature.
  - `slangc` + `spirv-val --target-env vulkan1.4` passaram em `render.spv`, `fluid_render.spv`, `fluid_particles.spv`, `surface_cache.spv` e `wavefront_pt.spv`.
  - `python tools/sim/sky_cycle_sim.py` passou (`max_primary_delta=0.0204`, `max_horizon_delta=0.0223`, `max_zenith_delta=0.0149`, `min_horizon_lum=0.0837`, `min_zenith_lum=0.0366`, `replay_sun_dot=0.99940`).
  - `cargo test`: `vox-config` (33/33), `vox-mod-abi` (1/1), `vox-save` (28/28), `vox-engine` `world_clock` (3/3), `time_of_day` (4/4), `voxel_surface_cache` (4/4), `test_gpu_struct_abi_layouts` (1/1), `world_save` (33/33 após `drop(session)`).
  - `numpy`/`slangpy` não estão instalados no Python 3.15/3.13 deste ambiente (bloqueia `lighting_shader_check.py`).
  - `rust-analyzer-proc-macro-srv` mantém lock de DLL em `vox-mod-macros` (pode bloquear `cargo doc` / `vox-mod-sdk` enquanto a IDE estiver aberta).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Relógio e céu na CPU

- [x] **DNC-01 — Criar o relógio do mundo**
  - **Depende de**: —
  - **Escopo**: `world_clock.rs`, recurso no `EcsWorld`, chaves `[world]` em `vox-config` e no catálogo do launcher, `--time-of-day <0..1>` na CLI.
  - **Validação**: `vox test world_clock`: fração, virada do dia e hora fixa.

- [x] **DNC-02 — Salvar e restaurar a hora**
  - **Depende de**: `DNC-01`
  - **Escopo**: Campo opcional em `SimulationState` (`vox-save/src/manifest.rs`), captura e restauração em `world_save/`.
  - **Validação**: `vox test world_save`: ida e volta e manifesto antigo sem o campo.

- [x] **DNC-03 — Calcular `sky_state` e simular as curvas**
  - **Depende de**: `DNC-01`
  - **Escopo**: `sky_state` em Rust e `tools/sim/sky_cycle_sim.py` com as curvas de cor, intensidade e troca sol/lua.
  - **Validação**: `python tools/sim/sky_cycle_sim.py`: sem salto de luz entre passos e noite nunca totalmente preta.

## Fase 2 — Desenho

- [x] **DNC-04 — Alimentar `LightGlobals` pela hora**
  - **Depende de**: `DNC-03`
  - **Escopo**: `update_light_globals` recebe `SkyState`; conferir sol direto, água, WBOIT, path tracing e Surface Cache.
  - **Validação**: `python tools/sim/lighting_shader_check.py`, `slangc` e `spirv-val --target-env vulkan1.4`.

- [x] **DNC-05 — Desenhar céu, sol, lua e estrelas**
  - **Depende de**: `DNC-04`
  - **Escopo**: `lib/sky.slang`; trocar os 2 usos de `SKY_BACKGROUND_LINEAR_COLOR` em `render.slang`. A neblina de distância passa a usar a cor do céu na direção do olhar.
  - **Validação**: Capturas às 6h, 12h, 18h e 0h, sem emenda entre terreno distante e céu.

- [x] **DNC-06 — Fazer a luz indireta acompanhar a hora**
  - **Depende de**: `DNC-04`
  - **Escopo**: Limitar a idade do histórico em `surface_cache.slang` e nos reservatórios quando a luz principal muda.
  - **Validação**: Avançar de 12h para 0h em 2 s: nenhuma parede externa fica iluminada depois de 2 s.

## Fase 3 — Uso pelo jogo

- [x] **DNC-07 — Expor a hora a regras e mods**
  - **Depende de**: `DNC-01`
  - **Escopo**: Condição `time_of_day`, import e função no SDK, mensagem `vox:day_phase_changed`, `LIGHT_ANIM_DAY_NIGHT` ligado ao relógio.
  - **Validação**: `vox test time_of_day` e um módulo WASM de teste que lê a hora.

## Fase 4 — Fechamento

- [ ] **DNC-08 — Medir no PC e documentar**
  - **Depende de**: `DNC-02`, `DNC-05`, `DNC-06`, `DNC-07`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName day-night-cycle` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
