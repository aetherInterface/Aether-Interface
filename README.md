# Aether Interface Pro (v7.0.0 — Windows.UI.Composition GPU, Live HostBackdropBrush & 240 Hz Choreography)

Entorno de escritorio nativo a **240 Hz** para **Windows 10 y Windows 11** en Rust + **Windows.UI.Composition (WinRT GPU)** + Direct2D 1.1: desenfoque real en tiempo real (`HostBackdropBrush` con Gaussian Blur + Vibrancy en GPU), muelles nativos de escala en `dwm.exe`, enumeración del shell en hilo de fondo sin tirones (`ShellWorker`), **Barra de Menú macOS Tahoe en todos los monitores** con chips en vivo (Música, Clima, CPU/GPU y alerta de micrófono), **Fluid Dock multimonitor** con vistas previas GPU y 4 estilos de iconos (`Original`, `Oscuro`, `Transparente`, `Tintado`), **Isla Dinámica** con morph continuo y mezclador WASAPI por app, **Centro de Control**, **Spotlight**, **Mission Control**, **Quick Look**, **Perf HUD** en tiempo real (`Ctrl + Alt + Shift + F`), pantalla de bloqueo estilo iPhone multimonitor, 13 widgets iOS y asistente por voz local.

## Instalación y Actualización Automática

Descarga el instalador `.msi` desde [GitHub Releases](https://github.com/aetherInterface/Aether-Interface/releases/latest) y ejecútalo. Si ya tienes Aether instalado, abre **Ajustes → Actualizaciones → Buscar actualizaciones** para actualizar automáticamente con verificación SHA-256 sobre HTTPS.

## Atajos Rápidos

| Atajo | Acción |
| --- | --- |
| `Alt + Space` | Spotlight (apps, archivos, cálculos y portapapeles) |
| `Win` | Launchpad macOS |
| `Alt + Tab` | Cambiador de ventanas Liquid Glass con vista previa GPU |
| `Ctrl + Alt + S` | Ajustes de Aether Pro |
| `Ctrl + Alt + N` | Centro de Control |
| `Ctrl + Alt + M` | Mission Control (Exposé GPU) |
| `Ctrl + Alt + ← / → / ↑ / ↓` | Encajar ventana (Izquierda / Derecha / Maximizar / Centro Estudio) |
| `Ctrl + Alt + Shift + ← / →` | Mover ventana al monitor anterior / siguiente |
| `Ctrl + Alt + P` | Captura de pantalla Studio (PNG + portapapeles) |
| `Ctrl + Alt + C` | Cuentagotas de color a 240 Hz |
| `Ctrl + Alt + V` | Historial del portapapeles |
| `Ctrl + Alt + L` | Pantalla de bloqueo estilo iPhone (multimonitor) |
| `Ctrl + Alt + Space` | Asistente local «Oye Siri» |
| `Ctrl + Alt + T` | Mostrar / ocultar barra de tareas de Windows |
| `Ctrl + Alt + W` | Mostrar / ocultar Widgets iPhone |
| `Ctrl + Alt + I` | Expandir / contraer Isla Dinámica |
| `Ctrl + Alt + Shift + F` | Perf HUD en vivo (Hz, p50/p99, UI p99, Drop %, RAM/CPU) |

## Restauración Segura de Windows

Para restaurar instantáneamente la barra de tareas de Windows (incluyendo su estado original de auto-ocultado y el área de trabajo de todos los monitores), los iconos del escritorio y el cursor nativo:
- Pulsa `Ctrl + Alt + T`, usa **Salir y restaurar Windows** en el menú superior, o ejecuta `Restaurar_Windows.bat` / `aether-interface.exe --restore`.

## Privacidad

Los ajustes, notas y el asistente de voz se ejecutan localmente. El historial del portapapeles viene desactivado por defecto y se activa en **Ajustes → General**. El clima, las cotizaciones y las actualizaciones consultan servicios externos únicamente cuando se usan; las actualizaciones verifican el hash SHA-256 sobre HTTPS.

## Compilación

Requiere Rust GNU x86_64 (`stable-x86_64-pc-windows-gnu`), .NET Framework (`System.Speech`) y WiX Toolset 3.14. Ejecuta `Compilar_Instalador_MSI.bat` o publica una etiqueta `v<versión>` que coincida con `Cargo.toml` para que GitHub Actions ejecute Clippy, tests, compilación release, `.msi` y publicación automática en Releases.
