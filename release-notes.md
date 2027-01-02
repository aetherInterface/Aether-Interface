## Aether Interface Pro v7.0.0 — Motor GPU `Windows.UI.Composition`, Cristal en Vivo `HostBackdropBrush` y Coreografía a 240 Hz

Gran actualización mayor **`v7.0.0`** verificada en vivo en Windows 10 multimonitor a **240 Hz**: reescribe el motor de composición sobre **GPU real (`Windows.UI.Composition` WinRT + Direct3D 11 + Direct2D 1.1)**, añade desenfoque óptico real en tiempo real de las ventanas situadas detrás de cada superficie (`HostBackdropBrush`), traslada la enumeración del sistema a un hilo de fondo sin bloqueos y unifica tanto la física de movimiento como el sistema visual de toda la interfaz — manteniendo intactos el **0,00 % de CPU en `explorer.exe`** y los **`0 px` de hueco inferior en todos los monitores** de la v6.0.2.

### Motor GPU `Windows.UI.Composition` y Cristal en Vivo (Opción A)
- **Composición por GPU (`src/compositor.rs` + `src/gfx.rs`):** sustituye la ruta CPU/DIB por `DesktopWindowTarget` + `CompositionDrawingSurface` en Direct3D 11 / Direct2D 1.1 con respaldo automático a modo clásico DIB (`gpu_compositor` configurable en Ajustes → Actualizaciones).
- **Desenfoque real en tiempo real (`HostBackdropBrush`):** cadena GPU `CLSID_D2D1GaussianBlur` + `CLSID_D2D1Saturation` activa en Dock, Barra de Menú (todos los monitores), Centro de Control, Spotlight, Launchpad, Mission Control, Ajustes, Alt+Tab, Quick Look, Descargas, OSD, Perf HUD, vistas previas del Dock y menús contextuales.
- **Apertura instantánea sin capturas CPU:** los 12 overlays omiten la captura `BitBlt` en CPU cuando el cristal GPU en vivo está activo, eliminando tirones al abrir paneles.
- **5,1× más rápido por fotograma:** benchmark verificado a 240 Hz en `0.132 ms/frame` de media, `frame_p50 = 4.15 ms`, `work_p99 = 0.33–0.36 ms`, `0.00–0.14 %` de fotogramas perdidos y `0 Hz` reales en reposo.

### Cero microtirones: Hilo Shell en Segundo Plano (`src/shell_worker.rs`)
- Toda la enumeración periódica Win32 (`EnumWindows`, `OpenProcess`, accesos del Dock, fullscreen por monitor secundario, monitor activo y estado de la Papelera) se ejecuta en `aether-shell-worker` y publica instantáneas sin bloqueo al hilo de 240 Hz.

### Coreografía a 240 Hz y Motor de Movimiento Unificado (`src/motion.rs` + `src/spring.rs`)
- **Reloj único alineado al VSync real de DWM (`DwmGetCompositionTimingInfo`):** elimina el salto de 33 ms al despertar del reposo.
- **Muelles nativos de escala en `dwm.exe` (`SpringScalarNaturalMotionAnimation`):** todos los paneles abren y cierran con escala suave ejecutada directamente en el compositor de Windows.
- **Cascadas suaves a 240 Hz:** entrada escalonada diagonal en Launchpad, despliegue fluido de resultados en Spotlight y morph continuo del radio de esquina en la Isla Dinámica.
- **Accesibilidad *Reducir movimiento*:** respeta automáticamente la preferencia del sistema Windows (`SPI_GETCLIENTAREAANIMATION`) más interruptor propio en Ajustes.

### Sistema de Diseño Unificado (`src/design.rs`) y Pulido Visual
- **Iconos de escritorio sin cortes:** ajuste limpio a un máximo de 2 líneas con puntos suspensivos (`…`) y cápsula de selección adaptada a 1 o 2 líneas.
- **Widgets refinados:** brillo óptico superior continuo sin cortes artificiales, encaje magnético exacto en rejilla de `16 px` y tira semanal de 7 días en el estado vacío del Calendario.
- **Barra de Menú, Spotlight y Ajustes:** tipografía unificada en una sola línea base en la Menu Bar, pie con separador y márgenes amplios en Spotlight, insignia viva `V7 WINRT GPU · 240 HZ` e interruptor de motor GPU + **Perf HUD en vivo (`Ctrl + Alt + Shift + F`)**.
