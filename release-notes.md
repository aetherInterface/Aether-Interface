## Aether Interface Pro v5.2.1 — Corrección de Área de Trabajo Multimonitor en Windows 10

Actualización enfocada a eliminar definitivamente el espacio vacío inferior de la barra de tareas oculta en **Windows 10** en **todos los monitores** (monitor principal, segundo monitor y pantallas adicionales).

### Mejoras y Correcciones
- **Cero espacio vacío inferior en Windows 10 (Monitor 1, Monitor 2 y todos los monitores)**: En Windows 10, `explorer.exe` (`Shell_TrayWnd` / `Shell_SecondaryTrayWnd`) restauraba inmediatamente la franja inferior de `40 px` al recibir `SPIF_SENDCHANGE` o `ABM_SETPOS`. Ahora Aether reclama el área de trabajo de **todos los monitores conectados** mediante `SPI_SETWORKAREA` sin despertar a `Shell_TrayWnd`, elimina la franja inferior por completo y ajusta al instante las ventanas ya maximizadas conservando su estado maximizado y sus bordes DWM.
- **Protección automática ante eventos de Explorer en Windows 10**: Reclamación inmediata tras cambios de resolución (`WM_DISPLAYCHANGE`), reinicio de Explorer (`TaskbarCreated`), notificaciones `ABN_POSCHANGED` de la barra superior, cambios de configuración y salida de juegos en pantalla completa — con `0.00%` de CPU en reposo.
- **Restauración limpia multimonitor**: Captura el área de trabajo original de cada monitor antes de registrar el AppBar superior para que al cerrar Aether o mostrar la barra de Windows (`Ctrl + Alt + T`) todos los monitores vuelvan a su estado exacto sin dejar huecos superiores ni inferiores.
- **Pipeline de publicación MSI automatizado**: Corregido el aviso estricto de Clippy en el selector arcoíris de Apariencia (`std::f32::consts::PI`) para generar y publicar el instalador `.msi` firmado con SHA-256 automáticamente.
