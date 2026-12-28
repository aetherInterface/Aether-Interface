## Aether Interface Pro v4.2.3 — AppBar Nativo de Windows (0% CPU, Cero Rebotes)

- **Reserva nativa de la Barra Superior mediante Win32 `SHAppBarMessage` (`ABE_TOP`):**
  - Reemplaza el ajuste por sondeo de `v4.2.2` por un **AppBar nativo de Windows (`ABM_NEW` / `ABM_SETPOS` / `ABM_REMOVE`)**, consumiendo **0.00% de CPU** y eliminando por completo cualquier rebote vertical o lag en apps Electron/Chrome/Antigravity.
  - Windows coloca de forma nativa todas las apps maximizadas justo debajo de la barra superior (`y = 30 px`) y la oculta automáticamente en juegos a pantalla completa.
