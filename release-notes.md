## Aether Interface Pro v4.2.2 — Barra de Menú Superior Siempre Encima y Apps Debajo

- **Barra de Menú superior fija encima de todo (estilo macOS nativo):**
  - La barra superior permanece siempre visible por encima de todas las aplicaciones de escritorio y se oculta automáticamente solo en juegos o vídeos a pantalla completa (y durante Mission Control / Launchpad).
- **Reserva automática del área superior + ajuste de ventanas maximizadas y flotantes:**
  - Refuerzo continuo del área de trabajo superior (`SPI_SETWORKAREA`) para evitar que `explorer.exe` vuelva a poner `top = 0`.
  - Las ventanas normales y maximizadas (incluyendo Electron, Antigravity, Chrome, Discord, Spotify y Explorador) se colocan automáticamente justo debajo de la barra superior (`y = 28 px`) para que sus botones de Minimizar, Maximizar y Cerrar sean siempre visibles y clicables — sin interferir jamás con juegos a pantalla completa ni al arrastrar ventanas.
