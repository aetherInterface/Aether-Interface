# 🚀 Aether Interface Pro — v2.0.0 (*Liquid Glass · iOS 26 / macOS 26 Edition*)

Entorno de escritorio nativo a **240 Hz** para **Windows 10 / 11** desarrollado al 100% en **Rust + Win32 + Direct2D** (`~19 MB` de RAM, `~0%` CPU en reposo, `~0.30 ms/frame`).

## ✨ Novedades v2.0.0 (*iOS 26 / macOS 26 Tahoe Liquid Glass*)
- **💎 Motor Óptico Liquid Glass 26:** refracción prismática especular en bordes (bisel helado superior, reflejo domo de cristal líquido y rebote cromático inferior), con adaptación automática de contraste sobre cualquier fondo 4K.
- **🎛️ Centro de Control flotante estilo iOS 26 / macOS 26 (`Ctrl + Alt + N` o clic en la cápsula inferior):** tiles modulares *Liquid Glass* (`Wi-Fi`, `Bluetooth`, `No Molestar`, `Modo Café`, `Modo Juego`, `Bloqueo iOS 26`, `Captura`, `Energía`), **brillo real de monitor por hardware (`dxva2.dll` DDC/CI + WMI)**, volumen maestro WASAPI, cambio de salida de audio en 1 clic y reproductor compacto (`0,00 MB` RAM al cerrarse).
- **⇄ `Alt + Tab` V2 con Vistas Previas en Vivo GPU (`DwmRegisterThumbnail`) + Snap Ghost Preview:** tarjetas *Liquid Glass* con miniatura en tiempo real a 60–240 FPS de cada ventana (o modo compacto de iconos macOS 26), cierre instantáneo con `W`/`Del`/`×`, y silueta luminosa *Liquid Glass* al acoplar ventanas con `Ctrl + Alt + ←/→/↑/↓`.
- **⏻ Diálogo de Energía macOS 26 + Launchpad 2.0 + Dock Multi-Monitor:** panel centrado *Liquid Glass* (`Bloquear · Suspender · Reiniciar · Apagar`), **Recientes** y **clic derecho** en apps del Launchpad (`Abrir · Anclar al Dock · Abrir ubicación`), y **Fluid Dock Multi-Monitor** que sigue tu ratón automáticamente al borde inferior de cualquier pantalla conectada.
- **🔒 Bloqueo iOS 26 Multi-Monitor:** reloj gigante **Liquid Glass** cristalino + 4 estilos seleccionables (`Liquid Glass · Classic · Rounded · Editorial`) y pills de Clima, Temporizador y Próximo Recordatorio en todas tus pantallas.
- **🎮 13º Widget `Gaming Hub` (`S · M · L`) + Dynamic Island 2.0 + Siri 2.0:** monitor *Esports* con **Ping en vivo (`1.1.1.1`)**, CPU, RAM, red ↓↑ y botón de **Modo Juego**; banner animado **AirPods / Audio conectado** en la Isla Dinámica al cambiar auriculares/altavoces; **Siri 2.0 con comandos encadenados** (*«abre Spotify y pon el volumen al 40%»*) y ejecución por texto desde Spotlight (`> comando` / `siri comando`).
- **⚡ Ajustes Studio 2.0 con Perfiles 1-Clic:** cambia instantáneamente entre **🎮 Gaming 0%**, **❖ macOS 26 Full** y **◌ Minimal Zen**.

## 📦 Instalación rápida
1. Descarga **`AetherInterface-2.0.0-x64.msi`** desde [GitHub Releases](https://github.com/aetherInterface/Aether-Interface/releases/latest).
2. Ábrelo y sigue el asistente (no requiere permisos de administrador; si ya tenías una versión anterior, se actualiza automáticamente conservando tus ajustes).
3. Para recibir futuras actualizaciones automáticamente, abre **Ajustes (`Ctrl+Alt+S`) → Actualizaciones → Buscar actualizaciones**.

## ⌨️ Atajos globales
| Atajo | Acción |
| --- | --- |
| `Alt + Space` | Abrir / cerrar Aether Spotlight (`> cmd` ejecuta Siri 2.0 por texto) |
| `Ctrl + Alt + N` | Abrir / cerrar Centro de Control iOS 26 (brillo, volumen, audio, modos) |
| `Alt + Tab` | Cambiador de ventanas macOS 26 con Vistas Previas en Vivo GPU (`W` cierra) |
| `Win` | Abrir Launchpad 2.0 (o bloqueada en juegos con **Modo Juego**) |
| `Ctrl + Alt + Space` | Activar asistente por voz «Oye Siri» 2.0 en la Isla Dinámica |
| `Ctrl + Alt + ← / → / ↑ / ↓` | Acoplar ventana activa con silueta Liquid Glass Ghost Preview |
| `Ctrl + Alt + L` | Pantalla de bloqueo iOS 26 multi-monitor (240 Hz) |
| `Ctrl + Alt + S` | Abrir Ajustes Studio 2.0 (pestañas `1`–`6`, `Esc` cerrar) |
| `Ctrl + Alt + T` | Mostrar / ocultar barra de tareas de Windows |
| `Ctrl + Alt + W` | Mostrar / ocultar los 13 widgets de escritorio |
| `Ctrl + Alt + I` | Expandir / contraer Isla Dinámica |
| `Ctrl + Alt + V` / `C` | Historial de portapapeles / Cuentagotas de color 240 Hz |

## 🛠️ Compilar desde código fuente
- **Compilar instalador `.msi` local:** ejecuta `Compilar_Instalador_MSI.bat` (genera `dist\AetherInterface-2.0.0-x64.msi`, `.sha256` y `dist\version.json`).
- **Restauración de emergencia:** ejecuta `Restaurar_Windows.bat` o `aether-interface.exe --restore`.
