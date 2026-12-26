## Aether Interface Pro v4.0.1 — 240 Hz Zero-Copy Engine & Menu Bar Polish

- **Animaciones 240 Hz reales sin tirones (Launchpad, Centro de Control, Ajustes, Spotlight y Dock):**
  - Nuevo compositor GPU zero-copy (`UpdateLayeredWindow` sin recopia de mapa de bits por fotograma) que reduce las transiciones de deslizamiento y fundido a **~0.02 ms/frame**.
  - Eliminado el retardo de 50 ms (`20 FPS`) del bucle inactivo cuando hay entrada de ratón o teclado (`is_any_dirty()`), manteniendo **0% CPU** en reposo.
  - Desenfoque óptico Liquid Glass 12× más rápido (`< 1.5 ms`), precarga en segundo plano del índice de apps en Launchpad y caché persistente de superficies e iconos para aperturas instantáneas.
  - Filtrado inteligente de hover en Centro de Control, Launchpad, Ajustes y Barra de Menú (solo redibuja al cambiar de botón).
- **Barra de Menú macOS sin tapar botones ni la Isla Dinámica:**
  - Reserva real de los 30 px superiores en el Área de Trabajo de Windows (`SPI_SETWORKAREA`) para que las ventanas maximizadas coloquen sus botones **Minimizar / Maximizar / Cerrar** limpiamente debajo de la barra, igual que en macOS.
  - Esquiva automática y zona segura en la esquina superior derecha para ventanas sin borde que lleguen a `y = 0`.
  - Orden Z garantizado: la **Isla Dinámica** flota siempre por encima de la Barra de Menú.
- **Corrección visual en los orbes circulares del Centro de Control:**
  - El brillo cáustico superior ahora se recorta limpiamente dentro de cada círculo Liquid Glass sin sobresalir por los bordes.
- **Escritorio limpio estilo macOS (solo Barra de Menú superior):**
  - Eliminada la cápsula redundante de la esquina inferior derecha; el botón `«` de la barra superior despliega las apps en segundo plano directamente debajo de la barra superior.
