@echo off
rem Builds dist\xtemir-<version>-windows-x64-setup.exe (needs Rust and Inno Setup 6)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build-installer.ps1" %*
if errorlevel 1 (echo FAILED) else (echo OK)
pause
