## Aether Interface Pro v5.0.0 — Velocity 240 Hz Engine

La mayor actualización de fluidez y arquitectura de Aether Interface Pro: diseñada para sacrificar una pequeña fracción de RAM a cambio de **latencia de apertura de 0 ms y animaciones reales con física de resortes a 240 Hz constantes** en toda la interfaz.

### Motor de Rendimiento V5 Velocity (RAM-for-Speed)
- **Pool persistente de brochas Direct2D (`FastBrushPool`):** reutiliza `ID2D1SolidColorBrush` por RenderTarget y color RGBA8, eliminando más de 100 asignaciones/liberaciones COM por fotograma en Dock, Isla Dinámica, Barra de Menú, Launchpad, Spotlight, Centro de Control, Ajustes y Widgets.
- **Caché global compartida de iconos en RAM (`GLOBAL_ICON_PIXEL_CACHE`):** los iconos squircle estilo macOS se decodifican una sola vez y se comparten instantáneamente (`~0.01 ms`) entre Dock, Launchpad, Spotlight, `Alt + Tab`, Mission Control, Escritorio e Isla Dinámica.
- **Captura Liquid Glass reutilizable sin copias (`CaptureScratch` + downsample 4× directo):** mantiene un buffer DIB persistente en RAM y elimina asignaciones de varios MB en cada apertura, reduciendo la captura desenfocada en tiempo real a `~0.8 ms`.
- **Pre-calentamiento diferido + superficies siempre calientes en RAM:** Launchpad (incluidos los iconos de la Página 1), Spotlight, Centro de Control, Ajustes, `Alt + Tab`, Mission Control, Dock Preview y Power Dialog conservan sus superficies y miniaturas 4K listas en RAM (eliminado `EmptyWorkingSet`) para aperturas instantáneas sin tirones desde el primer toque.
- **Prioridad adaptativa y bucle libre de micro-tirones:** `ABOVE_NORMAL_PRIORITY_CLASS` en escritorio para un frame-pacing perfecto a 240 Hz (bajando automáticamente a `NORMAL` en juegos a pantalla completa) y aplazamiento de tareas en segundo plano mientras una animación está en curso.

### Animaciones con Física de Resortes (`Spring1D`) a 240 Hz en Toda la App
- **Nuevo motor `src/spring.rs`** con física sub-stepped críticamente amortiguada (`<= 4 ms` por paso) e **interrumpible en pleno vuelo**.
- **Animaciones de apertura Y cierre a 240 Hz (`0.02 ms/frame` en GPU DWM)** en **Launchpad**, **Spotlight**, **Centro de Control**, **Ajustes** y **Diálogo de Energía** — sin desapariciones bruscas.
- **Barra de Menú con cápsula Liquid Glass deslizante a 240 Hz** al pasar el ratón por `Archivo`, `Edición`, `Ver`, `Ir`, `Ventana` y los controles de estado.
- **Deslizamiento horizontal de páginas en Launchpad** al cambiar de página con la rueda del ratón, y barra de selección con física de resorte en Spotlight.
- **Todas las mejoras recientes consolidadas:** AppBar nativo de Windows (`SHAppBarMessage`), Isla Dinámica siempre encima con auto-ocultado animado de 5 s, y `Alt + Tab` ultra-fiable con hilo dedicado de hooks.
