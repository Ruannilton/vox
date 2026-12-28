param(
    [string]$TracyRef = "30997d5",
    [string]$WorkDir = ""
)

$ErrorActionPreference = "Stop"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$tracyDir = Split-Path -Parent $scriptDir
$repoRoot = Split-Path -Parent (Split-Path -Parent $tracyDir)
$patchPath = Join-Path $scriptDir "capture-checkpoint.patch"
$outputExe = Join-Path $tracyDir "tracy-capture.exe"

if ([string]::IsNullOrWhiteSpace($WorkDir)) {
    $WorkDir = Join-Path $repoRoot "target\tracy-src"
}

$vsWhere = "C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path $vsWhere)) {
    throw "vswhere.exe nao encontrado."
}
$vsInstall = & $vsWhere -products * -latest -property installationPath
if ([string]::IsNullOrWhiteSpace($vsInstall)) {
    throw "Instalacao do Visual Studio Build Tools nao encontrada."
}
$vcvars = Join-Path $vsInstall "VC\Auxiliary\Build\vcvars64.bat"
if (-not (Test-Path $vcvars)) {
    throw "vcvars64.bat nao encontrado em $vcvars"
}

if (-not (Test-Path (Join-Path $WorkDir ".git"))) {
    git clone --depth 1 --branch v0.14.1 https://github.com/wolfpld/tracy.git $WorkDir
}

git -C $WorkDir checkout -- capture/src/capture.cpp
git -C $WorkDir apply --check $patchPath
git -C $WorkDir apply $patchPath

$buildDir = Join-Path $WorkDir "capture\build-msvc"
$cpmCacheDir = Join-Path $buildDir ".cpm-cache\cpm"
$cpmFile = Join-Path $cpmCacheDir "CPM_0.38.7.cmake"
if (-not (Test-Path $cpmFile)) {
    New-Item -ItemType Directory -Force -Path $cpmCacheDir | Out-Null
    Invoke-WebRequest -Uri "https://github.com/cpm-cmake/CPM.cmake/releases/download/v0.38.7/CPM.cmake" -OutFile $cpmFile
}
$cmdLine = "call `"$vcvars`" && cmake -S `"$WorkDir\capture`" -B `"$buildDir`" -G Ninja -DCMAKE_BUILD_TYPE=Release && cmake --build `"$buildDir`" --config Release"
cmd /c $cmdLine
if ($LASTEXITCODE -ne 0) {
    throw "Falha ao compilar tracy-capture com MSVC."
}

$builtExe = Join-Path $buildDir "tracy-capture.exe"
if (-not (Test-Path $builtExe)) {
    throw "Executavel nao encontrado em $builtExe"
}

Copy-Item -Force $builtExe $outputExe
Write-Output "tracy-capture.exe atualizado em $outputExe"
