
@echo off
setlocal

echo Compilando shaders...
set "IN_DIR=.\src\assets\shaders"
set "OUT_DIR=.\bin"

:: Cria o diretório de saída caso não exista
if not exist "%OUT_DIR%" mkdir "%OUT_DIR%"

echo Compilando shaders...

:: Percorre todos os arquivos .slang do diretório de entrada
:: (common.slang, lighting.slang, rt.slang e worldgen.slang são bibliotecas compartilhadas — importadas, não compiladas sozinhas)
for %%I in ("%IN_DIR%\*.slang") do (
    if /I not "%%~nxI"=="common.slang" (
        if /I not "%%~nxI"=="lighting.slang" (
            if /I not "%%~nxI"=="rt.slang" (
                if /I not "%%~nxI"=="worldgen.slang" (
                    echo [BUILD] %%~nxI
                    slangc "%%I" -target spirv -profile spirv_1_6 -g2 -O0 -emit-spirv-directly -o "%OUT_DIR%\%%~nI.spv"
                )
            )
        )
    )
)

echo [BUILD] rt.slang (VS-24)
slangc "%IN_DIR%\rt.slang" -target spirv -profile spirv_1_6 -g2 -O0 -emit-spirv-directly -o "%OUT_DIR%\rt.spv" -entry rt_trace -entry rt_accumulate_a -entry rt_accumulate_b -entry rt_denoise_a1 -entry rt_denoise_a2 -entry rt_denoise_a3 -entry rt_denoise_b1 -entry rt_denoise_b2 -entry rt_denoise_b3

echo.
echo Copiando assets (VS-12)...
:: assets/ versionado na raiz; o app roda com cwd em bin/ e le assets/blocks.json
if not exist ".\assets" mkdir ".\assets"
xcopy /E /I /Y ".\assets" ".\bin\assets" >nul

echo.
echo Finalizado!

odin build .\src\  -out:./bin/vox.exe
chdir ./bin
start vox.exe