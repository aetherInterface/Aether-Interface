## Aether Interface Pro v6.0.0 — Suite Quantum Multimonitor & Motor Windows 10/11 Definitivo

Gran salto generacional **`v6.0.0`**: solución definitiva al hueco inferior de `40 px` en **Windows 10** (tanto al maximizar como con **Aero Snap `Win + ← / →`**, arrastrar a bordes, apps **Electron/Chromium** y **UWP** en **todos los monitores**), **Barra de Menú macOS 26 Tahoe en todos los monitores** con chips en vivo de Música, Clima, Telemetría y Micrófono, **Fluid Dock multimonitor** y teletransporte instantáneo de ventanas entre pantallas.

### 1. Solución Definitiva al Espacio Inferior en Windows 10 (0 px en TODOS los Monitores)
- **Motor Nativo `ABS_AUTOHIDE` + `SPIF_SENDCHANGE` + Hook `EVENT_OBJECT_SHOW` (0 % CPU)**: Activa el estado nativo de auto-ocultado del AppBar de Windows mientras un hook `SetWinEventHook` específico de `explorer.exe` impide en `< 0.5 ms` que `Shell_TrayWnd` o `Shell_SecondaryTrayWnd` parpadeen o aparezcan jamás al acercar el ratón al Dock.
- **Aero Snap (`Win + ← / →`), Maximizado, Chromium/Electron y UWP hasta el último píxel**: `twinui.pcshell.dll`, Antigravity, Chrome, Brave, Discord, VS Code y las apps nativas reciben la notificación real del área de trabajo en todos los monitores (`0 px` de hueco abajo en Monitor 1, Monitor 2 y pantallas adicionales), y las ventanas ya encajadas/maximizadas se expanden al instante.
- **Restauración 100 % limpia**: Al cerrar Aether, pulsar `Ctrl + Alt + T` o ejecutar `--restore`, se restaura exactamente el estado previo de auto-ocultado de Windows (`original_taskbar_state`) y el área original de cada monitor.

### 2. Barra de Menú macOS 26 Tahoe Multimonitor & Chips Studio en Vivo
- **Barra de Menú en TODOS los Monitores**: Cada monitor conectado tiene su propia barra Liquid Glass con DPI nativo, foco visual estilo macOS (el monitor activo brilla al 100 % y los secundarios se atenúan suavemente) y **auto-ocultado independiente por monitor** (ver Netflix o YouTube en F11 en el Monitor 2 oculta solo la barra del Monitor 2 sin afectar al Monitor 1).
- **Chips en Vivo en la Barra Superior**:
  - **Now Playing animado**: Cápsula con ecualizador reactivo de 3 barras + título de la canción cuando reproduces música (clic pausa/reanuda, clic central siguiente canción, clic derecho abre la Isla).
  - **Clima en vivo (`☀ 18°`)**: Al lado del reloj; al hacer clic abre el tiempo detallado en la Isla Dinámica.
  - **Telemetría Hardware (`CPU % · GPU °C / RAM %`)**: Píldora sutil clicable que abre el Monitor de Sistema en la Isla Dinámica.
  - **Alerta de Micrófono Silenciado**: Insignia roja automática cuando el micrófono está en mute (un clic lo reactiva al instante).

### 3. Fluid Dock Multimonitor & Teletransporte de Ventanas entre Pantallas
- **Fluid Dock Multimonitor**: Activable en **Ajustes → Dock** (*Seguir ratón a otros monitores*): apoya el cursor `180 ms` en el borde inferior de cualquier pantalla para que el Dock, sus vistas previas GPU y el Stack de Descargas viajen a ese monitor con esquiva inteligente por pantalla.
- **Teletransporte instantáneo entre monitores (`Ctrl + Alt + Shift + → / ←`)**: Envía la ventana activa (maximizada o flotante) al siguiente monitor o al anterior con vista fantasma Liquid Glass, también disponible desde **Ventana → Mover al monitor siguiente/anterior** en la Barra de Menú.
