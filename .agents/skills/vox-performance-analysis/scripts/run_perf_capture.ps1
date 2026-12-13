param(
    [string]$OutputName = "",
    [string]$ReplayPath = "",
    [string]$ConfigPath = "",
    [switch]$SkipBuild,
    [switch]$DisableValidation,
    [ValidateSet("dev", "release")]
    [string]$BuildProfile = "dev",
    [switch]$KillExisting,
    [switch]$ShaderDebug,
    [int]$TimeoutSeconds = 90
)

$ErrorActionPreference = "Stop"

$skillDirectory = Split-Path -Parent $PSScriptRoot
$skillsDirectory = Split-Path -Parent $skillDirectory
$agentsDirectory = Split-Path -Parent $skillsDirectory
$workspaceRoot = Split-Path -Parent $agentsDirectory

$binDirectory = Join-Path $workspaceRoot "bin"
$shadersInputDirectory = Join-Path $workspaceRoot "src\assets\shaders"
$assetsInputDirectory = Join-Path $workspaceRoot "assets"
$assetsOutputDirectory = Join-Path $binDirectory "assets"
$tracyCaptureExecutable = Join-Path $workspaceRoot "tools\tracy\tracy-capture.exe"
$eventsCheckScript = Join-Path $workspaceRoot "tools\sim\events_check.py"
$cargoManifestPath = Join-Path $workspaceRoot "Cargo.toml"
$voxTracyExecutable = Join-Path $binDirectory "vox_tracy.exe"

$cargoCommand = Get-Command cargo -ErrorAction SilentlyContinue
if ($null -ne $cargoCommand) {
    $cargoExecutable = $cargoCommand.Source
} else {
    $cargoFallback = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
    if (Test-Path $cargoFallback) {
        $cargoExecutable = $cargoFallback
    } else {
        Write-Error "cargo nao encontrado no PATH nem em $cargoFallback."
        exit 1
    }
}

if (-not (Test-Path $tracyCaptureExecutable)) {
    Write-Error "Binario obrigatorio ausente: $tracyCaptureExecutable."
    exit 1
}

if (-not (Test-Path $cargoManifestPath) -and -not (Test-Path $legacyVersionFilePath)) {
    Write-Error "Arquivo de versao ausente: $cargoManifestPath (ou fallback $legacyVersionFilePath)."
    exit 1
}

$resolvedConfigPath = $ConfigPath
if ([string]::IsNullOrWhiteSpace($resolvedConfigPath)) {
    $binProfilingIni = Join-Path $binDirectory "vox_profiling.ini"
    $resourceProfilingIni = Join-Path $skillDirectory "resources\vox_profiling.ini"
    if (Test-Path $binProfilingIni) {
        $resolvedConfigPath = $binProfilingIni
    } else {
        $resolvedConfigPath = $resourceProfilingIni
    }
} elseif (-not [System.IO.Path]::IsPathRooted($resolvedConfigPath)) {
    $resolvedConfigPath = Join-Path $workspaceRoot $resolvedConfigPath
}

if (-not (Test-Path $resolvedConfigPath)) {
    Write-Error "Arquivo de configuracao nao encontrado: $resolvedConfigPath."
    exit 1
}
$resolvedConfigPath = (Resolve-Path $resolvedConfigPath).Path

$resolvedReplayPath = $ReplayPath
if ([string]::IsNullOrWhiteSpace($resolvedReplayPath)) {
    $resolvedReplayPath = Join-Path $skillDirectory "resources\benchmark_replay.jsonl"
} elseif (-not [System.IO.Path]::IsPathRooted($resolvedReplayPath)) {
    $resolvedReplayPath = Join-Path $workspaceRoot $resolvedReplayPath
}

if (-not (Test-Path $resolvedReplayPath)) {
    Write-Error "Arquivo de replay nao encontrado: $resolvedReplayPath."
    exit 1
}
$resolvedReplayPath = (Resolve-Path $resolvedReplayPath).Path

if (Test-Path $eventsCheckScript) {
    Write-Output "[PERF] Validando replay com events_check.py..."
    & python $eventsCheckScript $resolvedReplayPath
    if ($LASTEXITCODE -ne 0) {
        Write-Error "Replay invalido segundo events_check.py: $resolvedReplayPath."
        exit $LASTEXITCODE
    }
}

$portListeners = Get-NetTCPConnection -LocalPort 8086 -State Listen -ErrorAction SilentlyContinue
if ($null -ne $portListeners) {
    $listenerProcessIds = $portListeners | Select-Object -ExpandProperty OwningProcess -Unique
    if ($KillExisting) {
        foreach ($processIdentifier in $listenerProcessIds) {
            if ($processIdentifier -gt 0) {
                $existingProcess = Get-Process -Id $processIdentifier -ErrorAction SilentlyContinue
                $processLabel = if ($null -ne $existingProcess) { $existingProcess.ProcessName } else { "PID $processIdentifier" }
                Write-Output "[PERF] Encerrando processo na porta 8086: $processLabel (PID $processIdentifier)"
                Stop-Process -Id $processIdentifier -Force -ErrorAction SilentlyContinue
            }
        }
        Start-Sleep -Seconds 1
        $remainingListeners = Get-NetTCPConnection -LocalPort 8086 -State Listen -ErrorAction SilentlyContinue
        if ($null -ne $remainingListeners) {
            Write-Error "Porta TCP 8086 continua ocupada apos tentar encerrar o processo anterior."
            exit 1
        }
    } else {
        Write-Error "Porta TCP 8086 ja esta em uso (PID(s): $($listenerProcessIds -join ', ')). Feche o processo ou use -KillExisting."
        exit 1
    }
}

if (-not (Test-Path $binDirectory)) {
    New-Item -ItemType Directory -Path $binDirectory | Out-Null
}

if (-not $SkipBuild) {
    [string[]]$shaderOptFlags = if ($ShaderDebug) { @("-g2", "-O0") } else { @("-O3") }
    Write-Output "[PERF] Sincronizando shaders base -> bin\shaders..."
    $binShadersDir = Join-Path $binDirectory "shaders"
    $binShadersLibDir = Join-Path $binShadersDir "lib"
    if (-not (Test-Path $binShadersLibDir)) {
        New-Item -ItemType Directory -Path $binShadersLibDir -Force | Out-Null
    }
    foreach ($baseShader in @("common.slang", "worldgen_api.slang", "worldgen_chunk.slang", "worldgen_lod.slang", "worldgen_probe.slang")) {
        $srcBase = Join-Path $shadersInputDirectory $baseShader
        if (Test-Path $srcBase) {
            Copy-Item -Path $srcBase -Destination $binShadersDir -Force
        }
    }
    Copy-Item -Path (Join-Path $shadersInputDirectory "lib\*.slang") -Destination $binShadersLibDir -Force

    Write-Output "[PERF] Compilando shaders Slang ($($shaderOptFlags -join ' ')) -> bin\*.spv..."
    $skippedShaderLibraries = @(
        "common.slang",
        "lighting.slang",
        "rt.slang",
        "worldgen.slang",
        "worldgen_api.slang",
        "worldgen_chunk.slang",
        "worldgen_lod.slang",
        "worldgen_probe.slang"
    )
    $shaderFiles = Get-ChildItem -Path $shadersInputDirectory -Filter "*.slang" -File
    foreach ($shaderFile in $shaderFiles) {
        if ($skippedShaderLibraries -contains $shaderFile.Name) {
            continue
        }
        $outputSpirvPath = Join-Path $binDirectory ($shaderFile.BaseName + ".spv")
        Write-Output "[BUILD] $($shaderFile.Name)"
        & slangc $shaderFile.FullName -target spirv -profile spirv_1_6 -capability spvGroupNonUniform -capability spvGroupNonUniformArithmetic $shaderOptFlags -emit-spirv-directly -o $outputSpirvPath
        if ($LASTEXITCODE -ne 0) {
            Write-Error "Falha ao compilar shader: $($shaderFile.Name)."
            exit $LASTEXITCODE
        }
    }

    $rayTracingShaderPath = Join-Path $shadersInputDirectory "rt.slang"
    $rayTracingOutputPath = Join-Path $binDirectory "rt.spv"
    Write-Output "[BUILD] rt.slang"
    & slangc $rayTracingShaderPath -target spirv -profile spirv_1_6 $shaderOptFlags -emit-spirv-directly -o $rayTracingOutputPath `
        -entry rt_trace `
        -entry rt_accumulate_a `
        -entry rt_accumulate_b `
        -entry rt_denoise_a1 `
        -entry rt_denoise_a2 `
        -entry rt_denoise_a3 `
        -entry rt_denoise_b1 `
        -entry rt_denoise_b2 `
        -entry rt_denoise_b3
    if ($LASTEXITCODE -ne 0) {
        Write-Error "Falha ao compilar shader rt.slang."
        exit $LASTEXITCODE
    }

    if (Test-Path $assetsInputDirectory) {
        if (-not (Test-Path $assetsOutputDirectory)) {
            New-Item -ItemType Directory -Path $assetsOutputDirectory | Out-Null
        }
        Write-Output "[PERF] Copiando assets -> bin\assets..."
        Copy-Item -Path (Join-Path $assetsInputDirectory "*") -Destination $assetsOutputDirectory -Recurse -Force
    }

    $voxModDir = Join-Path $workspaceRoot "tools\vox_mod"
    $voxPackDir = Join-Path $workspaceRoot "tools\vox_pack"
    if ((Test-Path $voxModDir) -and (Test-Path $voxPackDir)) {
        $modsOutputDirectory = Join-Path $binDirectory "mods"
        if (-not (Test-Path $modsOutputDirectory)) {
            New-Item -ItemType Directory -Path $modsOutputDirectory | Out-Null
        }
        Write-Output "[PERF] Compilando ferramentas de mods e .vpack (Odin)..."
        & odin build $voxModDir ("-out:" + (Join-Path $binDirectory "vox-mod.exe"))
        if ($LASTEXITCODE -ne 0) {
            Write-Error "Falha na compilacao Odin de vox-mod.exe."
            exit $LASTEXITCODE
        }
        & odin build $voxPackDir ("-out:" + (Join-Path $binDirectory "vox-pack.exe"))
        if ($LASTEXITCODE -ne 0) {
            Write-Error "Falha na compilacao Odin de vox-pack.exe."
            exit $LASTEXITCODE
        }
        & (Join-Path $binDirectory "vox-mod.exe") (Join-Path $workspaceRoot "mods\core") -o (Join-Path $modsOutputDirectory "core.vmod")
        if ($LASTEXITCODE -ne 0) {
            Write-Error "Falha ao empacotar core.vmod."
            exit $LASTEXITCODE
        }
        & (Join-Path $binDirectory "vox-pack.exe") (Join-Path $modsOutputDirectory "core.vmod") -o (Join-Path $binDirectory "game.vpack") --idmap-out (Join-Path $binDirectory "game.idmap.json")
        if ($LASTEXITCODE -ne 0) {
            Write-Error "Falha ao compilar game.vpack."
            exit $LASTEXITCODE
        }
    }

    $cargoArguments = @("build", "--bin", "vox", "--features", "tracy")
    $targetSubdir = "debug"
    if ($BuildProfile -eq "release") {
        $cargoArguments += "--release"
        $targetSubdir = "release"
    }

    Write-Output "[PERF] Compilando $voxTracyExecutable via Cargo (features=tracy, profile=$BuildProfile)..."
    Push-Location $workspaceRoot
    try {
        & $cargoExecutable @cargoArguments
        if ($LASTEXITCODE -ne 0) {
            Write-Error "Falha na compilacao Cargo do binario vox (features=tracy)."
            exit $LASTEXITCODE
        }
    } finally {
        Pop-Location
    }

    $builtExecutablePath = Join-Path $workspaceRoot "target\$targetSubdir\vox.exe"
    if (-not (Test-Path $builtExecutablePath)) {
        Write-Error "Binario Cargo nao encontrado apos compilacao: $builtExecutablePath."
        exit 1
    }
    Copy-Item -Path $builtExecutablePath -Destination $voxTracyExecutable -Force
}

if (-not (Test-Path $voxTracyExecutable)) {
    Write-Error "Executavel nao encontrado: $voxTracyExecutable. Execute sem -SkipBuild."
    exit 1
}

$engineVersion = $null
if (Test-Path $cargoManifestPath) {
    $cargoContent = Get-Content -Path $cargoManifestPath -Raw
    $cargoVersionMatch = [regex]::Match($cargoContent, '(?m)^\s*version\s*=\s*"([^"]+)"')
    if ($cargoVersionMatch.Success) {
        $engineVersion = $cargoVersionMatch.Groups[1].Value
    }
}
if ([string]::IsNullOrWhiteSpace($engineVersion)) {
    Write-Error "Nao foi possivel extrair a versao de $cargoManifestPath."
    exit 1
}

$debugVersionDirectory = Join-Path $binDirectory ("debug\" + $engineVersion)
$tracyOutputDirectory = Join-Path $debugVersionDirectory "tracy"
if (-not (Test-Path $tracyOutputDirectory)) {
    New-Item -ItemType Directory -Path $tracyOutputDirectory -Force | Out-Null
}

if ([string]::IsNullOrWhiteSpace($OutputName)) {
    $timestampLabel = Get-Date -Format "yyyyMMdd_HHmmss"
    $tracePath = Join-Path $tracyOutputDirectory "perf_${timestampLabel}.tracy"
} else {
    $normalizedName = $OutputName
    if (-not $normalizedName.EndsWith(".tracy", [System.StringComparison]::OrdinalIgnoreCase)) {
        $normalizedName += ".tracy"
    }
    if ([System.IO.Path]::IsPathRooted($normalizedName)) {
        $tracePath = $normalizedName
    } elseif ($normalizedName.Contains("\") -or $normalizedName.Contains("/")) {
        $tracePath = Join-Path $workspaceRoot $normalizedName
    } else {
        $tracePath = Join-Path $tracyOutputDirectory $normalizedName
    }
}

$traceParentDirectory = Split-Path -Parent $tracePath
if (-not (Test-Path $traceParentDirectory)) {
    New-Item -ItemType Directory -Path $traceParentDirectory -Force | Out-Null
}

$captureStdoutLogPath = "${tracePath}.capture.stdout.log"
$captureStderrLogPath = "${tracePath}.capture.stderr.log"
$captureCombinedLogPath = "${tracePath}.capture.log"
$engineLogPath = Join-Path $debugVersionDirectory "log.txt"

$previousValidationEnv = $env:VK_LOADER_LAYERS_DISABLE
$hadValidationEnv = Test-Path Env:VK_LOADER_LAYERS_DISABLE
$captureProcess = $null
$applicationProcess = $null

try {
    if ($DisableValidation) {
        $env:VK_LOADER_LAYERS_DISABLE = "VK_LAYER_KHRONOS_validation"
        Write-Output "[PERF] Validation layers desabilitadas via VK_LOADER_LAYERS_DISABLE."
    }

    Write-Output "[PERF] Iniciando tracy-capture -> $tracePath"
    $captureArguments = @("-o", $tracePath, "-f")
    $captureProcess = Start-Process -FilePath $tracyCaptureExecutable `
        -ArgumentList $captureArguments `
        -WorkingDirectory $workspaceRoot `
        -RedirectStandardOutput $captureStdoutLogPath `
        -RedirectStandardError $captureStderrLogPath `
        -NoNewWindow `
        -PassThru

    Start-Sleep -Milliseconds 300

    $applicationArguments = @(
        "--config", "`"$resolvedConfigPath`"",
        "--replay", "`"$resolvedReplayPath`"",
        "--exit-after-replay",
        "--no-record"
    )
    Write-Output "[PERF] Executando vox_tracy.exe com --config $resolvedConfigPath --replay $resolvedReplayPath..."
    $applicationProcess = Start-Process -FilePath $voxTracyExecutable `
        -ArgumentList $applicationArguments `
        -WorkingDirectory $binDirectory `
        -PassThru

    $applicationFinished = $applicationProcess.WaitForExit($TimeoutSeconds * 1000)
    if (-not $applicationFinished) {
        Write-Error "Timeout (${TimeoutSeconds}s) aguardando vox_tracy.exe finalizar o replay."
        exit 1
    }

    if ($applicationProcess.ExitCode -ne 0) {
        Write-Error "vox_tracy.exe encerrou com codigo de erro $($applicationProcess.ExitCode)."
        exit $applicationProcess.ExitCode
    }

    $captureFinished = $captureProcess.WaitForExit(15000)
    if (-not $captureFinished) {
        Write-Warning "tracy-capture.exe nao encerrou em 15s apos o app sair; finalizando processo."
        Stop-Process -Id $captureProcess.Id -Force -ErrorAction SilentlyContinue
        exit 1
    }
} finally {
    if ($null -ne $applicationProcess -and -not $applicationProcess.HasExited) {
        Stop-Process -Id $applicationProcess.Id -Force -ErrorAction SilentlyContinue
    }
    if ($null -ne $captureProcess -and -not $captureProcess.HasExited) {
        Stop-Process -Id $captureProcess.Id -Force -ErrorAction SilentlyContinue
    }
    if ($DisableValidation) {
        if ($hadValidationEnv) {
            $env:VK_LOADER_LAYERS_DISABLE = $previousValidationEnv
        } else {
            Remove-Item Env:VK_LOADER_LAYERS_DISABLE -ErrorAction SilentlyContinue
        }
    }
}

$combinedLines = @()
if (Test-Path $captureStdoutLogPath) {
    $combinedLines += Get-Content -Path $captureStdoutLogPath -ErrorAction SilentlyContinue
    Remove-Item -Path $captureStdoutLogPath -Force -ErrorAction SilentlyContinue
}
if (Test-Path $captureStderrLogPath) {
    $combinedLines += Get-Content -Path $captureStderrLogPath -ErrorAction SilentlyContinue
    Remove-Item -Path $captureStderrLogPath -Force -ErrorAction SilentlyContinue
}
Set-Content -Path $captureCombinedLogPath -Value $combinedLines -Encoding UTF8

if (-not (Test-Path $tracePath)) {
    Write-Error "Arquivo de captura Tracy nao foi gerado: $tracePath."
    exit 1
}

$traceFileInfo = Get-Item $tracePath
if ($traceFileInfo.Length -le 0) {
    Write-Error "Arquivo de captura Tracy esta vazio: $tracePath."
    exit 1
}

Write-Output ""
Write-Output "=== RESUMO DO LOG DA ENGINE ($engineLogPath) ==="
if (Test-Path $engineLogPath) {
    $keyLogPattern = "Vox Engine|Config efetiva|Validation layers|Dispositivo selecionado|Tracy IsConnected|REPLAY SUMMARY|FINAL pose|FINAL edits"
    Select-String -Path $engineLogPath -Pattern $keyLogPattern | ForEach-Object {
        Write-Output $_.Line
    }
} else {
    Write-Warning "Log da engine nao encontrado em $engineLogPath."
}

Write-Output ""
Write-Output "=== LOG DO TRACY CAPTURE ==="
$combinedLines | Where-Object { -not [string]::IsNullOrWhiteSpace($_) } | Select-Object -Last 15 | ForEach-Object {
    Write-Output $_
}

Write-Output ""
Write-Output "TRACE_PATH=$tracePath"
Write-Output "TRACE_BYTES=$($traceFileInfo.Length)"
Write-Output "LOG_PATH=$engineLogPath"
Write-Output "CAPTURE_LOG_PATH=$captureCombinedLogPath"
Write-Output "VERSION=$engineVersion"
Write-Output "CONFIG_PATH=$resolvedConfigPath"
Write-Output "REPLAY_PATH=$resolvedReplayPath"
