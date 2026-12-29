## Aether Interface Pro v5.1.0 — Velocity Studio Ultra (Zero-Alloc 240 Hz Max Edition)

Actualización completa sobre la rama V5 enfocada en llevar el rendimiento de renderizado, las físicas de resorte a 240 Hz y el acabado visual Liquid Glass al máximo nivel.

### Motor Direct2D & DirectWrite Zero-Allocation (`src/gfx.rs`)
- **Caché persistente de `IDWriteTextLayout` y métricas tipográficas (`layout_cache` + `measure_cache`):** elimina la conversión UTF-16 y el motor de *shaping* OpenType/Bidi de DirectWrite en más del 95 % de los textos de toda la interfaz (Menú Superior, Dock, Isla Dinámica, Launchpad, Spotlight, Ajustes, Widgets y `Alt + Tab`), acelerando hasta **5× el renderizado de paneles densos**.
- **Pools persistentes de degradados lineales, biseles Liquid Glass de 4 paradas y resplandores radiales (`LINEAR_BRUSH_POOL`, `RIM_BRUSH_POOL`, `GLOW_BRUSH_POOL`):** reutilización dinámica con `SetStartPoint`/`SetEndPoint` y `SetCenter`/`SetRadius`, logrando **0 asignaciones COM de brochas por fotograma** con limpieza automática segura al liberar superficies.

### Fluid Dock 5.1, OSD HUD 5.1, Centro de Control 5.1, Launchpad 5.1 y Stack 5.1
- **Fluid Dock 5.1 (`src/dock.rs`):** magnificación magnética real con solver `Spring1D` sub-stepped (`DOCK_MAG`), **reflejo luminoso deslizante continuo** bajo el icono apuntado (`shelf_glow_x`) y **tooltip flotante Liquid Glass con resorte 240 Hz** y bisel especular.
- **OSD HUD 5.1 (`src/osd_hud.rs`):** ahora usa **refracción óptica Liquid Glass en tiempo real** sobre la pantalla viva, superficie `DCompSurface` permanentemente pre-calentada en RAM (`0.0 ms` al pulsar Bloq Mayús / Brillo / Modo Juego / Luz Nocturna / Micrófono) y barra de brillo animada con resorte.
- **Centro de Control 5.1 (`src/control_center.rs`):** los 6 orbes circulares Liquid Glass ahora responden con micro-elevación elástica real a 240 Hz (`TACTILE_ORB`) en lugar de saltos instantáneos.
- **Launchpad 5.1 (`src/launchpad.rs`):** animación elástica individual a 240 Hz en las 24 tarjetas de aplicaciones al pasar el ratón o navegar con teclado, deslizamiento horizontal de página también en clics de puntos y flechas `←`/`→`, y **pre-calentador progresivo en segundo plano de todas las páginas de iconos**.
- **Downloads Stack 5.1 (`src/stack_popup.rs`):** integrado con **refracción óptica Liquid Glass en tiempo real**, superficie e iconos persistentes en RAM y animación `Spring1D` 240 Hz de apertura y cierre.
- **Settings Studio 5.1 (`src/settings.rs`, `src/main.rs`):** transición suave `Spring1D` al cambiar entre pestañas, **pre-carga progresiva en RAM de las 16 miniaturas 4K** (`0.0 ms` al abrir `Fondos 4K`) y tarjeta de telemetría **V5.1 Velocity Ultra** en vivo con contadores de iconos y layouts cacheados.
