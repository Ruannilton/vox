@echo off
setlocal

set "CARGO_EXE=cargo"
where cargo >nul 2>&1
if errorlevel 1 (
    if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
        set "CARGO_EXE=%USERPROFILE%\.cargo\bin\cargo.exe"
    ) else (
        echo ERRO: cargo nao encontrado no PATH nem em "%USERPROFILE%\.cargo\bin\cargo.exe".
        exit /b 1
    )
)

if exist ".\tools\tracy\tracy-profiler.exe" goto com_ui
echo UI Tracy nao encontrada em tools\tracy\tracy-profiler.exe.
echo Baixe o pacote Windows compativel com o crate tracy-client e extraia para tools\tracy\ - ou abra a UI manualmente e de Connect.
goto pos_ui
:com_ui
echo Abrindo Tracy Profiler: tools\tracy\tracy-profiler.exe
start "" ".\tools\tracy\tracy-profiler.exe"
:pos_ui

echo Compilando shaders...
set "IN_DIR=.\src\assets\shaders"
set "OUT_DIR=.\bin"
set "SHADER_OPT_FLAGS=-O3"
if /I "%VOX_SHADER_DEBUG%"=="1" set "SHADER_OPT_FLAGS=-g2 -O0"

if not exist "%OUT_DIR%" mkdir "%OUT_DIR%"
if not exist "%OUT_DIR%\mods" mkdir "%OUT_DIR%\mods"
if not exist "%OUT_DIR%\shaders\lib" mkdir "%OUT_DIR%\shaders\lib"

copy /Y "%IN_DIR%\common.slang" "%OUT_DIR%\shaders\" >nul || exit /b 1
copy /Y "%IN_DIR%\worldgen_api.slang" "%OUT_DIR%\shaders\" >nul || exit /b 1
copy /Y "%IN_DIR%\worldgen_chunk.slang" "%OUT_DIR%\shaders\" >nul || exit /b 1
copy /Y "%IN_DIR%\worldgen_lod.slang" "%OUT_DIR%\shaders\" >nul || exit /b 1
copy /Y "%IN_DIR%\worldgen_probe.slang" "%OUT_DIR%\shaders\" >nul || exit /b 1
copy /Y "%IN_DIR%\lib\*.slang" "%OUT_DIR%\shaders\lib\" >nul || exit /b 1

for %%I in ("%IN_DIR%\*.slang") do (
    if /I not "%%~nxI"=="common.slang" (
        if /I not "%%~nxI"=="lighting.slang" (
            if /I not "%%~nxI"=="rt.slang" (
                if /I not "%%~nxI"=="worldgen_api.slang" (
                    if /I not "%%~nxI"=="worldgen_chunk.slang" (
                        if /I not "%%~nxI"=="worldgen_lod.slang" (
                            if /I not "%%~nxI"=="worldgen_probe.slang" (
                                echo [BUILD] %%~nxI
                                slangc "%%I" -target spirv -profile spirv_1_6 -capability spvGroupNonUniform -capability spvGroupNonUniformBallot -capability spvGroupNonUniformArithmetic -capability spvGroupNonUniformVote %SHADER_OPT_FLAGS% -emit-spirv-directly -o "%OUT_DIR%\%%~nI.spv" || exit /b 1
                            )
                        )
                    )
                )
            )
        )
    )
)

echo [BUILD] rt.slang
slangc "%IN_DIR%\rt.slang" -target spirv -profile spirv_1_6 %SHADER_OPT_FLAGS% -emit-spirv-directly -o "%OUT_DIR%\rt.spv" -entry rt_denoise_0 -entry rt_denoise_1 -entry rt_denoise_2 || exit /b 1

echo.
echo Compilando ferramentas de mods e .vpack (VS-33)...
odin build .\tools\vox_mod -out:./bin/vox-mod.exe || exit /b 1
odin build .\tools\vox_pack -out:./bin/vox-pack.exe || exit /b 1
if exist ".\mods\core\.vox-projects\rust\unified\ecs_core\Cargo.toml" (
    echo [BUILD] core.wasm (ECS unificado)
    set "CARGO_TARGET_DIR=%CD%\mods\core\.vox-projects\rust\target"
    "%CARGO_EXE%" build --manifest-path ".\mods\core\.vox-projects\rust\unified\ecs_core\Cargo.toml" --target wasm32-unknown-unknown --release || exit /b 1
    set "CARGO_TARGET_DIR="
    copy /Y ".\mods\core\.vox-projects\rust\target\wasm32-unknown-unknown\release\vox_ecs_core.wasm" ".\mods\core\ecs\core.wasm" >nul || exit /b 1
)
.\bin\vox-mod.exe .\mods\core -o .\bin\mods\core.vmod || exit /b 1
.\bin\vox-pack.exe .\bin\mods\core.vmod -o .\bin\game.vpack --idmap-out .\bin\game.idmap.json || exit /b 1

echo.
echo Compilando Vox Engine (Rust + tracy-client)...
"%CARGO_EXE%" build --bin vox --features tracy || exit /b 1
copy /Y ".\target\debug\vox.exe" ".\bin\vox.exe" >nul || exit /b 1

chdir ./bin
vox.exe %*
