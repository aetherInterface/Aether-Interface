@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0installer\build_msi.ps1"
if errorlevel 1 (
    echo.
    echo ERROR al generar el instalador .MSI.
    exit /b 1
)
