## Aether Interface Pro v6.0.2 — Estabilidad Total (0 % CPU en Explorer y Aether) & AppBars Nativos Multimonitor

Actualización de estabilidad **`v6.0.2`** verificada en vivo en Windows 10 multimonitor: elimina por completo tanto el bucle de `explorer.exe` introducido en `v6.0.0` como un bucle oculto del hilo principal de la Isla Dinámica al reproducir vídeo/música en segundo plano, logrando **0 % de CPU en Explorer**, **consumo mínimo de CPU en Aether** y **`0 px` de hueco inferior en todos los monitores**.

### Correcciones clave en v6.0.2
- **Corregido el 100 % de uso de 1 núcleo en la Isla Dinámica en reposo**: `IslandWindow::is_dirty()` ahora respeta `slid_hidden` (y omite las animaciones del ecualizador mientras la Isla está oculta), eliminando un giro sin pausa del bucle de eventos cuando se reproducía contenido (Netflix, YouTube, Spotify) con la Isla replegada. Además, el bucle principal protege cualquier repintado pendiente con `DwmFlush()`.
- **0.0 % CPU en `explorer.exe` con AppBars Win32 nativos por monitor**: Cada monitor con Barra de Menú superior registra su propio AppBar nativo (`SHAppBarMessage(ABM_NEW / ABM_QUERYPOS / ABM_SETPOS)`), eliminando todas las peleas de `SPI_SETWORKAREA` / `ABN_POSCHANGED` contra `Shell_TrayWnd` y dejando `0 px` de hueco inferior en Monitor 1, Monitor 2 y pantallas adicionales (Maximizar, Aero Snap `Win + ← / →`, Chromium/Electron y UWP).
- **Recuperación automática tras reinicio de Explorer (`TaskbarCreated`)** y comprobación optimizada de monitor activo (`180 ms`) para animaciones fluidas a `240 Hz`.

### Todo lo incluido en la serie v6.0
- **Espacio inferior `0 px` en todos los monitores en Windows 10 y Windows 11**, con restauración 100 % limpia al salir o pulsar `Ctrl + Alt + T`.
- **Barra de Menú macOS 26 Tahoe en todos los monitores** con auto-ocultado fullscreen independiente por pantalla y **Chips Studio en vivo** (Now Playing con ecualizador, Clima, Telemetría `CPU/RAM/GPU` y alerta de micrófono silenciado).
- **Fluid Dock Multimonitor** (opcional en Ajustes → Dock) y **Teletransporte instantáneo de ventanas entre monitores (`Ctrl + Alt + Shift + → / ←`)**.
