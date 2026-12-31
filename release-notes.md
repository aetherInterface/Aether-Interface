## Aether Interface Pro v6.0.1 — Parche Crítico de Estabilidad Explorer (0 % CPU) & AppBars Nativos Multimonitor

Parche urgente **`v6.0.1`** que corrige por completo el bucle con `explorer.exe` detectado en `v6.0.0` (alto consumo de CPU/RAM, lag del sistema y parpadeo de la barra de Windows) manteniendo intactas todas las mejoras de `v6.0.0` y el espacio inferior de **`0 px` en todos los monitores en Windows 10 y Windows 11**.

### Qué se ha corregido en v6.0.1
- **Eliminado el bucle infinito con `explorer.exe` (0.0 % CPU estable en Explorer)**:
  - Cada monitor con Barra de Menú superior ahora registra su **propio AppBar Win32 nativo** (`SHAppBarMessage(ABM_NEW / ABM_QUERYPOS / ABM_SETPOS)`) y lo elimina limpiamente (`ABM_REMOVE`) al cerrarse, desactivarse o desconectar una pantalla.
  - Eliminadas las llamadas repetitivas a `SPI_SETWORKAREA(..., SPIF_SENDCHANGE)` y la reacción en bucle a `ABN_POSCHANGED` que peleaban contra `Shell_TrayWnd` en monitores secundarios y saturaban a `explorer.exe`.
  - Con `ABS_AUTOHIDE` + AppBars nativos por monitor + hook `EVENT_OBJECT_SHOW`, el propio Windows gestiona las áreas de trabajo (`0 px` de hueco inferior en Monitor 1, Monitor 2 y pantallas adicionales, incluyendo **Maximizar**, **Aero Snap `Win + ← / →`** y apps **Electron/Chromium**) con **0 ms de CPU en Explorer** y sin parpadeos de la barra de tareas.
- **Recuperación automática tras reinicios de Explorer**: Al recibir `TaskbarCreated`, Aether vuelve a registrar automáticamente los AppBars de todos los monitores y el hook de ocultado.
- **Menos consumo en animaciones a 240 Hz**: Se optimizó la comprobación de monitor activo en la Barra de Menú (cadencia de `180 ms` en lugar de consultar `OpenProcess` en cada fotograma) y se suavizó el ecualizador de música.

### Todo lo incluido en la serie v6.0
- **Espacio inferior `0 px` en todos los monitores en Windows 10/11** (Maximizado, Aero Snap, Chromium/Electron y UWP) con restauración 100 % limpia al salir o pulsar `Ctrl + Alt + T`.
- **Barra de Menú macOS 26 Tahoe en todos los monitores** con auto-ocultado fullscreen independiente por pantalla y **Chips Studio en vivo** (Now Playing con ecualizador, Clima, Telemetría `CPU/RAM/GPU` y alerta de micrófono silenciado).
- **Fluid Dock Multimonitor** (opcional en Ajustes → Dock) y **Teletransporte instantáneo de ventanas entre monitores (`Ctrl + Alt + Shift + → / ←`)**.
