@echo off
setlocal
cargo build --bin vox-mod-studio
if errorlevel 1 exit /b 1
target\debug\vox-mod-studio.exe %*
