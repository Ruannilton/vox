param(
    [string]$OutputName = "",
    [string]$ReplayPath = "",
    [string]$ConfigPath = "",
    [switch]$SkipBuild,
    [switch]$DisableValidation,
    [switch]$WithValidation,
    [switch]$Sampling,
    [ValidateSet("dev", "release")]
    [string]$BuildProfile = "release",
    [switch]$KillExisting,
    [switch]$ShaderDebug,
    [switch]$Journal,
    [ValidateSet("", "auto", "mesh_shader", "compute")]
    [string]$GeometryPipeline = "",
    [int]$TimeoutSeconds = 90
)

$ErrorActionPreference = "Stop"

$pythonScript = Join-Path $PSScriptRoot "run_perf_capture.py"
$arguments = @($pythonScript)

if (-not [string]::IsNullOrWhiteSpace($OutputName)) {
    $arguments += @("--output-name", $OutputName)
}
if (-not [string]::IsNullOrWhiteSpace($ReplayPath)) {
    $arguments += @("--replay-path", $ReplayPath)
}
if (-not [string]::IsNullOrWhiteSpace($ConfigPath)) {
    $arguments += @("--config-path", $ConfigPath)
}
if ($SkipBuild) {
    $arguments += "--skip-build"
}
if ($DisableValidation) {
    $arguments += "--disable-validation"
}
if ($WithValidation) {
    $arguments += "--with-validation"
}
if ($Sampling) {
    $arguments += "--sampling"
}
if (-not [string]::IsNullOrWhiteSpace($BuildProfile)) {
    $arguments += @("--build-profile", $BuildProfile)
}
if ($KillExisting) {
    $arguments += "--kill-existing"
}
if ($ShaderDebug) {
    $arguments += "--shader-debug"
}
if ($Journal) {
    $arguments += "--journal"
}
if ($GeometryPipeline -ne "") {
    $arguments += @("--geometry-pipeline", $GeometryPipeline)
}
if ($TimeoutSeconds -gt 0) {
    $arguments += @("--timeout-seconds", "$TimeoutSeconds")
}

& python @arguments
exit $LASTEXITCODE
