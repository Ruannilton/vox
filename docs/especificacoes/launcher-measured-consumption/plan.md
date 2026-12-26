# launcher-measured-consumption — Plano

## 1. Objetivo

O launcher estima o tempo da placa de vídeo e do processador com medições feitas no computador do jogador, enquanto ele joga. Resolve a `BLK-68`.

## 2. Escopo

- **Jogo**: aberto pelo launcher, mede o tempo de GPU e de CPU por quadro e grava o quadro típico (mediana) de cada combinação de configurações usada.
- **Estimativa**: corrige `cost_table.json` pela medição mais parecida com a configuração mostrada; vale para as barras e para o medidor de cada opção.
- **Tela**: o processador deixa de aparecer como `Sem medição` depois da primeira partida, e a nota diz de onde vêm os números.

### Não escopo

- Medir uma a uma as opções que aparecem como `Sem medição` na máquina de referência (`GLN-17`).
- Teste de desempenho automático antes de jogar.
- Custo do processador por opção: não há modelo de referência para dividir o total.

## 3. Contratos e Arquitetura

- **`crates/vox-config/src/performance_log.rs`**: `PerformanceLog` e `PerformanceMeasurement`, formato do arquivo, leitura e gravação. Compartilhado entre o jogo e o launcher.
- **`crates/vox-config/src/machine_profile.rs`**: `MachineProfile::from_log` e `calibrate(&Config, &CostTable) -> Calibration`.
- **`crates/vox-config/src/resource_cost.rs`**: `estimate_resources` e `setting_cost` recebem `&Calibration`; `Calibration::default()` é a máquina de referência.
- **`crates/vox-engine/src/performance_recorder.rs`**: `PerformanceRecorder`, sem Vulkan, alimentado por `render_frame`.
- **`vox.exe --measure-performance <arquivo>`**: liga a medição. O launcher sempre passa `bin/measurements/<vox|vox-debug>.json`; sem a flag nada é medido.

```json
{
  "format_version": 1,
  "measurements": [
    {
      "graphics_card": "NVIDIA GeForce RTX 3050 Laptop GPU",
      "engine_version": "0.1.136",
      "optimized_build": true,
      "width": 1280,
      "height": 720,
      "frames": 5400,
      "graphics_milliseconds": 4.1,
      "processor_milliseconds": 2.3,
      "settings": { "lighting.gi_mode": "off" }
    }
  ]
}
```

- **GPU**: `FrameTotal` da telemetria, a mesma medida de `cost_table.json`.
- **CPU**: tempo da thread principal no quadro, sem as esperas por fence, imagem da swapchain e apresentação.
- **Quadros que contam**: janela em foco, menus fechados, sem visualização de debug. Depois de abrir o mundo ou trocar uma configuração, os primeiros 10 s são ignorados; ao voltar de uma pausa, 2 s. Uma medição exige 10 s de jogo válidos.
- **Não mede** com `--replay`, `--validation`, `--no-async-compute`, `--validate-surface-readback` ou journal, porque alteram o tempo do quadro.
- **Arquivo**: a medição nova substitui a de mesma placa, build, resolução e configurações e vai para o fim; ficam as 32 mais recentes. Arquivo ilegível ou de outro formato vale como vazio.
- **Calibração**:
  1. Só entram medições da placa e do tipo de build da última medição.
  2. Entre elas, valem as que têm menos opções com efeito diferentes da configuração mostrada; empate usa a média ponderada pelos quadros.
  3. Fator da GPU = tempo medido ÷ tempo previsto pela tabela para a configuração e a resolução medidas. O fator multiplica o total e o custo de cada opção.
  4. A parte da tabela que depende da tela cresce com o número de pixels: a estimativa usa a resolução da última medição.
  5. CPU sem modelo na tabela: mostra o tempo da medição escolhida.
- **Origem mostrada**: `Reference` (sem medição), `Similar` (medição com outras opções) ou `Measured` (mesmas opções).

## 4. Fases

- **Fase 1 — Estimativa (`LMC-01`, `LMC-02`)**: formato e calibração em `vox-config`.
- **Fase 2 — Jogo e launcher (`LMC-03`..`LMC-05`)**: gravação durante o jogo, argumento do launcher e tela.
- **Fase 3 — Validação (`LMC-06`)**: no PC, com o jogo real, e documentação.

## 5. Critérios de Aceite

1. Com uma medição da configuração mostrada, a estimativa da GPU e da CPU é igual à medição.
2. Sem medição, os números são os mesmos de antes.
3. Jogar pelo launcher e fechar o jogo atualiza as barras sem reiniciar o launcher.
4. A mediana gravada fica a no máximo 20% do `FrameTotal` mostrado no HUD do jogo na mesma cena.
5. `0 VUIDs`, `untracked_frees = 0` e sem regressão de frame time.
