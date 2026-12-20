# 🚀 Aether Interface Pro (v1.0.1)

Entorno de escritorio nativo a **240 Hz** para **Windows 10 / 11** desarrollado al 100% en **Rust + Win32 + Direct2D** (`~15 MB` de RAM, `~0%` CPU en reposo, `~0.30 ms/frame`).

## ✨ Novedades v1.0.1
- **Mixer completo en la Isla Dinámica:** controla el volumen individual y silencia todas las aplicaciones abiertas con audio en vivo, medidores por app y scroll con rueda del ratón o botones `▲`/`▼`.
- **Selector rápido de Altavoces y Micrófono:** cambia el dispositivo de salida y de entrada predeterminado de Windows en 1 clic directamente desde la Isla Dinámica, con control de ganancia y mute para el micrófono.
- **Nombres reales de hardware en Windows 11:** muestra el modelo exacto de tus auriculares, altavoces y micrófonos.
- **Instalador `.msi` oficial + Auto-Updater:** instalación limpia sin UAC y actualizaciones en 1 clic desde **Ajustes → Actualizaciones**.

## 📦 Instalación rápida
1. Descarga **`AetherInterface-1.0.1-x64.msi`** desde [GitHub Releases](https://github.com/aetherInterface/Aether-Interface/releases/latest).
2. Ábrelo y sigue el asistente (no requiere permisos de administrador; si ya tenías `v1.0.0`, se actualiza automáticamente conservando tus ajustes).
3. Para recibir futuras actualizaciones automáticamente, abre **Ajustes (`Ctrl+Alt+S`) → Actualizaciones → Buscar actualizaciones**.

## 🧩 Funciones principales
- **Ocultación completa de la barra de Windows + recuperación segura:** oculta `Shell_TrayWnd` y barras secundarias, recupera el área completa de pantalla, sobrevive a reinicios de `explorer.exe` y garantiza restauración instantánea al salir, con `--restore` o `Restaurar_Windows.bat`.
- **Fluid Liquid-Glass Dock (240 Hz):** físicas de muelle, ocultación inteligente al maximizar ventanas, 3 materiales (`Liquid Glass`, `Obsidian OLED`, `Frost Light`), iconos Retina `256 px` estilo macOS Sequoia, reordenado arrastrando, soltar archivos sobre apps, Papelera y pila de carpetas (`Descargas | Escritorio | Documentos`).
- **Isla Dinámica interactiva:** pestañas **Música** (SMTC con carátula, barra de progreso arrastrable y cambio de reproductor), **Mixer** (todas las apps + cambio de altavoces/micrófono en vivo), **Timer**, **Clima 6h** y **Centro de Control** (velocidad de red, modo Café, capturas, bloqueo).
- **12 Widgets estilo iPhone (iOS 18) en 3 tamaños (`S · M · L`):** Clima dinámico, Calendario, Bolsa, Relojes Mundiales, Notas Apple, Recordatorios, Temporizador Pomodoro, Fotos, Monitor PC, Reproducción, Accesos Rápidos y Baterías/Discos.
- **Iconos de escritorio estilo macOS:** renderiza accesos directos, carpetas y Papelera en formato squircle uniforme con zona de exclusión automática para no tapar tus widgets.
- **Aether Spotlight (`Alt + Space`):** buscador ultrarrápido de apps, ventanas, archivos, calculadora, conversor, historial de portapapeles (`Ctrl+Alt+V`), contraseñas y comandos rápidos.
- **Cuentagotas 240 Hz (`Ctrl + Alt + C`)**, **Window Tiling (`Ctrl + Alt + ←/→/↑/↓`)**, **16 fondos 4K procedurales** y **Esquinas activas macOS**.

## ⌨️ Atajos globales
| Atajo | Acción |
| --- | --- |
| `Alt + Space` | Abrir / cerrar Aether Spotlight |
| `Ctrl + Alt + V` | Historial de portapapeles |
| `Ctrl + Alt + C` | Cuentagotas de color 240 Hz |
| `Ctrl + Alt + ← / → / ↑ / ↓` | Acoplar ventana activa (Izquierda / Derecha / Maximizar / Estudio) |
| `Ctrl + Alt + S` | Abrir Ajustes de Aether (pestañas `1`–`6`, `Esc` cerrar) |
| `Ctrl + Alt + T` | Mostrar / ocultar barra de tareas de Windows |
| `Ctrl + Alt + W` | Mostrar / ocultar widgets de escritorio |
| `Ctrl + Alt + I` | Expandir / contraer Isla Dinámica |

## 🛠️ Compilar desde código fuente
- **Compilar instalador `.msi` local:** ejecuta `Compilar_Instalador_MSI.bat` (genera `dist\AetherInterface-<versión>-x64.msi`, `.sha256` y `dist\version.json`).
- **Releases automáticos en la nube:** `.github/workflows/release-msi.yml` compila y publica automáticamente el `.msi` y `.sha256` en GitHub Releases cada vez que se sube un tag `v*`.
- **Restauración de emergencia:** ejecuta `Restaurar_Windows.bat` o `aether-interface.exe --restore`.
