# 🚀 Aether Interface Pro (v1.0.6)

Entorno de escritorio nativo a **240 Hz** para **Windows 10 / 11** desarrollado al 100% en **Rust + Win32 + Direct2D** (`~15 MB` de RAM, `~0%` CPU en reposo, `~0.30 ms/frame`).

## ✨ Novedades v1.0.6
- **🎙️ «Oye Siri» por voz 100% local (sin internet ni API):** di **«Oye Siri»** (o pulsa `Ctrl + Alt + Space`) para desplegar el **orbe multicolor Apple Intelligence a 240 Hz** en la Isla Dinámica, con respuesta hablada en español (*Voz Helena / Zira*) y **más de 100 comandos locales**:
  - **Música y canciones:** *«cambia la canción a…»*, *«pon la canción… en YouTube/Spotify»*, *«pausa»*, *«siguiente canción»*, *«qué está sonando»*.
  - **Volumen maestro y por aplicación:** *«baja el volumen de Spotify»*, *«pon Discord al 30%»*, *«silencia Chrome»*, *«silencia el micrófono»*, *«cambia a auriculares / altavoces»*.
  - **Apps y sistema:** *«abre/cierra cualquier app instalada»*, *«pon un temporizador de 10 minutos»*, *«recuérdame…»*, *«anota…»*, *«qué tiempo hace»*, *«bloquea el PC»*, *«cambia el fondo a aurora»*, *«haz una captura»*, *«cuánto es 25 por 14»*, *«tira una moneda / dado»*, *«cuenta un chiste»* y mucho más.
- **8 Fondos nativos 4K UHD (`3840×2160`)**, **Ajustes Apple Studio**, **Widgets iPhone en todas las pantallas** y **Bloqueo iPhone multi-monitor a 240 Hz**.

## 📦 Instalación rápida
1. Descarga **`AetherInterface-1.0.6-x64.msi`** desde [GitHub Releases](https://github.com/aetherInterface/Aether-Interface/releases/latest).
2. Ábrelo y sigue el asistente (no requiere permisos de administrador; si ya tenías una versión anterior, se actualiza automáticamente conservando tus ajustes).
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
| `Ctrl + Alt + L` | Pantalla de bloqueo estilo iPhone multi-monitor (240 Hz) |
| `Ctrl + Alt + Space` | Activar asistente por voz «Oye Siri» en la Isla Dinámica |

## 🛠️ Compilar desde código fuente
- **Compilar instalador `.msi` local:** ejecuta `Compilar_Instalador_MSI.bat` (genera `dist\AetherInterface-<versión>-x64.msi`, `.sha256` y `dist\version.json`).
- **Releases automáticos en la nube:** `.github/workflows/release-msi.yml` compila y publica automáticamente el `.msi` y `.sha256` en GitHub Releases cada vez que se sube un tag `v*`.
- **Restauración de emergencia:** ejecuta `Restaurar_Windows.bat` o `aether-interface.exe --restore`.
