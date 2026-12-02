@echo off
setlocal

echo Compilando shaders...
set "IN_DIR=.\src\assets\shaders"
set "OUT_DIR=.\bin"

if not exist "%OUT_DIR%" mkdir "%OUT_DIR%"

for %%I in ("%IN_DIR%\*.slang") do (
    if /I not "%%~nxI"=="common.slang" (
        if /I not "%%~nxI"=="lighting.slang" (
            if /I not "%%~nxI"=="rt.slang" (
                if /I not "%%~nxI"=="worldgen.slang" (
                    echo [BUILD] %%~nxI
                    slangc "%%I" -target spirv -profile spirv_1_6 -g2 -O0 -emit-spirv-directly -o "%OUT_DIR%\%%~nI.spv" || exit /b 1
                )
            )
        )
    )
)

echo [BUILD] rt.slang (VS-24)
slangc "%IN_DIR%\rt.slang" -target spirv -profile spirv_1_6 -g2 -O0 -emit-spirv-directly -o "%OUT_DIR%\rt.spv" -entry rt_trace -entry rt_accumulate_a -entry rt_accumulate_b -entry rt_denoise_a1 -entry rt_denoise_a2 -entry rt_denoise_a3 -entry rt_denoise_b1 -entry rt_denoise_b2 -entry rt_denoise_b3 || exit /b 1

echo.
echo Compilando ferramentas de mods e .vpack (VS-33)...
odin build .\tools\vox_mod -out:./bin/vox-mod.exe || exit /b 1
odin build .\tools\vox_pack -out:./bin/vox-pack.exe || exit /b 1
.\bin\vox-mod.exe .\mods\core -o .\bin\mods\core.vmod || exit /b 1
.\bin\vox-pack.exe .\bin\mods\core.vmod -o .\bin\game.vpack --idmap-out .\bin\game.idmap.json || exit /b 1

echo.
echo Compilando Vox Engine...
odin build .\src\ -out:./bin/vox.exe || exit /b 1
chdir ./bin
start vox.exe
