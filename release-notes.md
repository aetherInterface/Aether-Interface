## Aether Interface Pro v4.2.1 — Alt + Tab Ultra-Fiable y sin Latencia

- **Hilo dedicado de alta prioridad para hooks de teclado (`WH_KEYBOARD_LL`):**
  - El hook de `Alt + Tab` y tecla `Win` ahora corre en un hilo independiente (`aether-shell-hooks`) con latencia inferior a `10 µs`, evitando que Windows desactive silenciosamente el hook por `LowLevelHooksTimeout` cuando se abren paneles pesados o se capturan vistas previas.
- **Cambio de ventana 100% garantizado (adiós al bloqueo de foco de Windows):**
  - Transferencia robusta de foco (`AttachThreadInput` + `AllowSetForegroundWindow` + `GetLastActivePopup` + `SwitchToThisWindow` + desbloqueo silencioso `VK_MENU`) para que cambiar entre apps, juegos, Electron, Chrome y ventanas minimizadas funcione siempre al primer intento.
  - Máscara silenciosa `VK 0xE8` al soltar `Alt` para que ninguna app active accidentalmente su barra de menú superior (`Archivo`) tras cambiar de ventana.
- **Orden real MRU + Toque rápido instantáneo (`< 2 ms`):**
  - La ventana activa (`GetForegroundWindow`) siempre se coloca en la posición `0`, separando ventanas siempre encima (`Topmost`) y minimizadas para que `Alt + Tab` alterne siempre a la ventana anterior correcta (y a la ventana `0` si estabas en el Escritorio).
  - Si pulsas y sueltas `Alt + Tab` rápidamente, cambia de ventana al instante (`< 2 ms`) sin crear ventanas ni parpadeos.
- **Navegación completa y sin robos de ratón:**
  - Zona muerta de ratón (`> 6 px`) al abrir para que el cursor quieto en el centro de la pantalla nunca sobrescriba tu selección de teclado.
  - Soporte completo para `Tab`, `Shift+Tab`, flechas `←`/`→`/`↑`/`↓`, `Enter`, `W`/`Supr` (cerrar), `Esc`, `AltGr` en teclados españoles y auto-recuperación si una ventana de administrador (`UAC`) intercepta la tecla `Alt`.
  - Redibujado inmediato a 240 Hz (`alt_tab.is_dirty()` integrado en el bucle principal) sin parpadeo inicial en blanco.
