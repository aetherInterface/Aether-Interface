@echo off
REM Restaura inmediatamente la barra de tareas, el area de trabajo y los iconos de Windows
if exist "%~dp0target\release\aether-interface.exe" (
    "%~dp0target\release\aether-interface.exe" --restore
) else if exist "%~dp0aether-interface.exe" (
    "%~dp0aether-interface.exe" --restore
)
echo Interfaz original de Windows restaurada.
timeout /t 2 >nul
