# 🚀 Aether Interface Pro (v1.0.8)

Entorno de escritorio nativo a **240 Hz** para **Windows 10 / 11** desarrollado al 100% en **Rust + Win32 + Direct2D** (`~15 MB` de RAM, `~0%` CPU en reposo, `~0.30 ms/frame`).

## ✨ Novedades v1.0.8
- **⇄ `Alt + Tab` personalizado estilo macOS Sequoia Liquid Glass (240 Hz):** cambia entre ventanas con iconos squircle macOS, resaltado deslizante, cierre instantáneo con `W`/`Del` o clic central y `0,00 MB` de RAM al cerrarse.
- **🎙️ «Oye Siri» V3 anti-falsos positivos (`0/18` falsos avisos, `100%` comandos en español):** incorpora modelo acústico de rechazo en segundo plano (`bg_reject`) para no activarse jamás con conversaciones, Discord, YouTube ni juegos; sensibilidad ajustable (*Estricto · Equilibrado · Sensible*), interruptor manos libres y recorte automático de RAM.
- **↖ Cursor macOS Sequoia más fino y ajustable en tiempo real (`60%–135%`):** puntero más estilizado por defecto (`80%`) con deslizador en vivo en **Ajustes → General** (`0% CPU`).
- **🎮 Tecla `Windows` limpia también en juegos:** ya nunca aparece el Menú Inicio clásico de Windows al pulsar `Win` jugando (abre Launchpad o se bloquea en silencio con el nuevo interruptor **Modo Juego**).
- **⚡ Auditoría completa de rendimiento y 15 bugs corregidos:** eliminados micro-tirones cada 20s (`EmptyWorkingSet`), caché de accesos directos COM (`ShellLink`) y endpoints WASAPI, cero clones de carátulas a 240 Hz (`Arc<Vec<u8>>`), reentrada modal segura en menús Liquid Glass, Cuentagotas multimonitor, temporizador 1 Hz en Bloqueo iPhone y cierre limpio de `aether-siri.exe` al actualizar `.msi`.

## 📦 Instalación rápida
1. Descarga **`AetherInterface-1.0.8-x64.msi`** desde [GitHub Releases](https://github.com/aetherInterface/Aether-Interface/releases/latest).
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
