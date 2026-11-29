@echo off
setlocal EnableDelayedExpansion

:: VS-15 (REQ-TRC-01): reproduz vendor/tracy/tracy.lib (Tracy client C++
:: v0.14.1, x64) a partir de oskarnp/odin-tracy (bindings Odin oficiais),
:: e tambem compila os binarios de analise (MCP Server + tracy-csvexport)
:: para a skill tracy-profiling.
:: Requer toolchain MSVC x64 (Visual Studio com "C++ build tools") + CMake + Python.
::
:: Uso: tools\build_tracy_client.bat   (a partir da raiz do repo)

set "ROOT=%~dp0.."
set "ROOT=%ROOT:\tools\..=%"
set "WORK=%TEMP%\odin-tracy-build"
set "SKILL_SCRIPTS=%USERPROFILE%\.gemini\config\plugins\tracy-profiler\skills\tracy-profiling\scripts"
if "%CPM_SOURCE_CACHE%"=="" set "CPM_SOURCE_CACHE=%USERPROFILE%\.cache\cpm"

if exist "%WORK%" rmdir /S /Q "%WORK%"

echo [TRACY] Clonando oskarnp/odin-tracy (com submodule tracy)...
git clone --recurse-submodules https://github.com/oskarnp/odin-tracy "%WORK%" || exit /b 1

pushd "%WORK%"
echo [TRACY] Compilando client C++ (cl -MD -O2 -DTRACY_ENABLE -DTRACY_MANUAL_LIFETIME -DTRACY_DELAYED_INIT)...
:: -MD (nao -MT do upstream): o runtime do projeto linka o CRT dinamico
:: (mesma flag do vma_windows_x86_64.lib); -MT causa /FAILIFMISMATCH no link.
:: TRACY_MANUAL_LIFETIME + TRACY_DELAYED_INIT (BLK-37): o profiler Tracy nao
:: pode estar ativo durante o init Vulkan — com o client ativo desde o CRT
:: init, vkCreateComputePipelines travava (hang no driver NVIDIA).
:: O app sobe o profiler manualmente depois do init (engine.TracingStartup).
powershell -NoProfile -Command "(Get-Content 'build_windows.cmd' -Raw) -replace '-MT ','-MD ' -replace '-DTRACY_ENABLE ','-DTRACY_ENABLE -DTRACY_MANUAL_LIFETIME -DTRACY_DELAYED_INIT ' | Set-Content 'build_md.cmd' -Encoding ASCII" || (popd & exit /b 1)
call build_md.cmd || (popd & exit /b 1)
popd

if not exist "%WORK%\tracy.lib" (
    echo [TRACY] ERRO: tracy.lib nao foi gerada.
    exit /b 1
)

echo [TRACY] Copiando artefatos Odin/client para vendor\tracy\...
if not exist "%ROOT%\vendor\tracy" mkdir "%ROOT%\vendor\tracy"
copy /Y "%WORK%\tracy.lib" "%ROOT%\vendor\tracy\tracy.lib" || exit /b 1
if not exist "%ROOT%\vendor\tracy\bindings.odin" copy /Y "%WORK%\bindings.odin" "%ROOT%\vendor\tracy\bindings.odin" || exit /b 1
if not exist "%ROOT%\vendor\tracy\wrapper.odin" copy /Y "%WORK%\wrapper.odin" "%ROOT%\vendor\tracy\wrapper.odin" || exit /b 1
if not exist "%ROOT%\vendor\tracy\allocator.odin" copy /Y "%WORK%\allocator.odin" "%ROOT%\vendor\tracy\allocator.odin" || exit /b 1

:: --- Inicializa ambiente MSVC x64 para CMake (evita cair no MinGW do PATH) ---
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if exist "%VSWHERE%" (
    for /f "usebackq tokens=*" %%i in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VS_INSTALL=%%i"
)
if defined VS_INSTALL (
    echo [TRACY] Carregando ambiente MSVC x64 de !VS_INSTALL!...
    call "!VS_INSTALL!\Common7\Tools\VsDevCmd.bat" -arch=amd64 -host_arch=amd64 >nul || exit /b 1
)

:: Preferir cmake.exe nativo do Visual Studio (usa certificados Schannel do Windows);
:: se cair no cmake do MinGW, garantir CPM_0.38.7.cmake em cache via PowerShell/Schannel.
set "CMAKE_EXE=cmake"
if defined VS_INSTALL (
    if exist "!VS_INSTALL!\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe" (
        set "CMAKE_EXE=!VS_INSTALL!\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe"
    )
)
if not exist "%CPM_SOURCE_CACHE%\cpm\CPM_0.38.7.cmake" (
    if not exist "%CPM_SOURCE_CACHE%\cpm" mkdir "%CPM_SOURCE_CACHE%\cpm"
    echo [TRACY] Baixando CPM_0.38.7.cmake para cache...
    powershell -NoProfile -Command "Invoke-WebRequest -Uri 'https://github.com/cpm-cmake/CPM.cmake/releases/download/v0.38.7/CPM.cmake' -OutFile '%CPM_SOURCE_CACHE%\cpm\CPM_0.38.7.cmake'" || exit /b 1
)

:: Garantir que pybind11 use o mesmo Python que esta no PATH
set "PYTHON_EXE="
for /f "delims=" %%p in ('where python 2^>nul') do if not defined PYTHON_EXE set "PYTHON_EXE=%%p"
if defined PYTHON_EXE (
    echo [TRACY] Python selecionado para os bindings: !PYTHON_EXE!
    set "PY_ARGS=-DPYBIND11_FINDPYTHON=ON -DPython_EXECUTABLE=!PYTHON_EXE!"
) else (
    set "PY_ARGS=-DPYBIND11_FINDPYTHON=ON"
)

:: --- Build das ferramentas da skill (MCP Server Python bindings + tracy-csvexport) ---
set "TRACY_SRC=%WORK%\tracy"
if not exist "%TRACY_SRC%\extra\mcp\tracy_mcp.py" (
    echo [TRACY] Submodule do odin-tracy nao contem extra\mcp\tracy_mcp.py; clonando wolfpld/tracy master para as ferramentas da skill...
    set "TRACY_SRC=%WORK%\tracy-upstream"
    git clone --depth 1 https://github.com/wolfpld/tracy.git "!TRACY_SRC!" || exit /b 1
)

echo [TRACY] Compilando Python Server Bindings para o MCP (TRACY_STATIC=OFF, TRACY_CLIENT_PYTHON=ON)...
"%CMAKE_EXE%" -B "%TRACY_SRC%\build-mcp" -S "%TRACY_SRC%" -DCMAKE_BUILD_TYPE=Release -DCMAKE_C_COMPILER=cl -DCMAKE_CXX_COMPILER=cl -DTRACY_STATIC=OFF -DTRACY_CLIENT_PYTHON=ON -DNO_LTO=ON !PY_ARGS! || exit /b 1
"%CMAKE_EXE%" --build "%TRACY_SRC%\build-mcp" --config Release --parallel || exit /b 1

echo [TRACY] Compilando tracy-csvexport...
"%CMAKE_EXE%" -B "%TRACY_SRC%\csvexport\build" -S "%TRACY_SRC%\csvexport" -DCMAKE_BUILD_TYPE=Release -DCMAKE_C_COMPILER=cl -DCMAKE_CXX_COMPILER=cl -DNO_LTO=ON || exit /b 1
"%CMAKE_EXE%" --build "%TRACY_SRC%\csvexport\build" --config Release --parallel || exit /b 1

echo [TRACY] Copiando binarios e scripts para a skill em %SKILL_SCRIPTS%...
if not exist "%SKILL_SCRIPTS%" mkdir "%SKILL_SCRIPTS%"
if not exist "%SKILL_SCRIPTS%\mcp" mkdir "%SKILL_SCRIPTS%\mcp"

copy /Y "%TRACY_SRC%\extra\mcp\tracy_mcp.py" "%SKILL_SCRIPTS%\mcp\tracy_mcp.py" || exit /b 1

set "PYD_COPIED=0"
for %%D in ("%TRACY_SRC%\build-mcp\python\Release" "%TRACY_SRC%\build-mcp\python") do (
    if exist "%%~D\*.pyd" (
        copy /Y "%%~D\*.pyd" "%SKILL_SCRIPTS%\mcp\" || exit /b 1
        set "PYD_COPIED=1"
    )
    if exist "%%~D\*.dll" (
        copy /Y "%%~D\*.dll" "%SKILL_SCRIPTS%\mcp\"
    )
)
for %%D in ("%TRACY_SRC%\build-mcp\Release" "%TRACY_SRC%\build-mcp") do (
    if exist "%%~D\*.dll" (
        copy /Y "%%~D\*.dll" "%SKILL_SCRIPTS%\mcp\"
    )
)
if "!PYD_COPIED!"=="0" (
    echo [TRACY] ERRO: nenhum .pyd encontrado em build-mcp\python.
    exit /b 1
)

if exist "%TRACY_SRC%\csvexport\build\Release\tracy-csvexport.exe" (
    copy /Y "%TRACY_SRC%\csvexport\build\Release\tracy-csvexport.exe" "%SKILL_SCRIPTS%\tracy-csvexport.exe" || exit /b 1
) else if exist "%TRACY_SRC%\csvexport\build\tracy-csvexport.exe" (
    copy /Y "%TRACY_SRC%\csvexport\build\tracy-csvexport.exe" "%SKILL_SCRIPTS%\tracy-csvexport.exe" || exit /b 1
) else (
    echo [TRACY] ERRO: tracy-csvexport.exe nao encontrado apos o build.
    exit /b 1
)

echo [TRACY] OK — vendor\tracy e ferramentas da skill atualizados.
echo [TRACY] Para subir o MCP Server (requer "pip install mcp"):
echo         "%SKILL_SCRIPTS%\start_tracy_mcp.bat" [caminho_das_capturas]
exit /b 0
