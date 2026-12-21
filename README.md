# 🚀 Aether Interface Pro — v2.1.4 (*Liquid Glass · iOS 26 / macOS 26 Tahoe Edition*)

Entorno de escritorio nativo a **240 Hz** para **Windows 10 / 11** desarrollado al 100% en **Rust + Win32 + Direct2D** (`~11–18 MB` de RAM en reposo, `0.00%` CPU idle, **149+ tests unitarios**, 0 warnings).

## ✨ Novedades v2.1.4 (*Dock e Isla Fijos en Pantalla Principal*)
- **🖥️ Fijados 100% a tu pantalla principal de Windows:** tanto el **Fluid Dock** como la **Isla Dinámica** permanecen siempre anclados en el monitor principal configurado en Ajustes de Pantalla de Windows (sin saltar al monitor secundario y resincronizándose al instante si cambias la pantalla principal).
- **🚫 Sin desapariciones ni tener que pulsar `Esc`:** la detección de pantalla completa ahora comprueba únicamente el monitor principal (`MONITORINFOF_PRIMARY`) y descarta falsos positivos de `QUNS_BUSY`, por lo que vídeos/Discord/juegos en el monitor secundario nunca ocultan el Dock ni la Isla en tu pantalla principal; al volver de un juego se re-anclan automáticamente en `HWND_TOPMOST`.

## ✨ Novedades v2.1.3 (*Auditoría de Bugs & Optimización Extrema de CPU/RAM*)
- **⚡ -65% de CPU y tráfico COM/RPC en segundo plano:** el motor WASAPI ya no enumera sesiones de audio 5,5 veces/s cuando la Isla Dinámica está contraída durante música/vídeos (solo activa alta frecuencia cuando el Mixer o el Centro de Control están abiertos; el medidor de picos en vivo sigue a ~0,01% CPU), el ecualizador compacto pasa a 30 FPS (60 FPS expandido) y el bucle en reposo baja a 20 Hz con salto instantáneo a 240 Hz al interactuar.
- **🧩 Caché de iconos del Dock sin fugas ni bucles:** `icon_cache` ahora almacena también misses (`None`) para evitar re-extracciones cada 900 ms y limpia automáticamente bitmaps de apps temporales cerradas, con soporte limpio en clic derecho para apps UWP / Microsoft Store ancladas al Dock.
- **🛡️ Endurecimiento anti-panic y gestión de RAM:** eliminados `.unwrap()` en rutas críticas de `RestoreGuard`, WIC PNG (`wallpapers.rs`) y Direct2D sparklines (`gfx.rs`), más recorte inteligente de working-set en reposo prolongado (nunca durante juegos ni animaciones).

## ✨ Novedades v2.1.2 (*Fix Definitivo · Wallpaper Engine & Fondos Animados*)
- **🎞️ Compatibilidad nativa 100% con Wallpaper Engine (Windows 10 y Windows 11 24H2 / 25H2 / 26H2):**
  - Los iconos nativos de Windows ahora se ocultan usando la opacidad nativa **`LWA_ALPHA = 0` en `SHELLDLL_DefView`** (exactamente el mismo mecanismo interno de Wallpaper Engine), dejando `SysListView32` 100% intacto sin `SW_HIDE` ni `SetWindowRgn`.
  - Ventanas ocultas de **Mission Control** y **Pantalla de Bloqueo** reducidas a `1×1 px` fuera de pantalla (`-32000, -32000`) cuando están cerradas para que ningún detector de pantalla completa de Wallpaper Engine las confunda con una app fullscreen.
  - Margen de seguridad de `1 px` en `SPI_SETWORKAREA` para que ventanas maximizadas (Discord, Brave, Chrome) nunca igualen las dimensiones completas del monitor ni disparen la regla *"Otra aplicación en pantalla completa → Detener (liberar memoria)"* de Wallpaper Engine.
  - Reanudación automática (`-control play`) al iniciar si Wallpaper Engine está en ejecución y sincronización exacta de `version.json` en GitHub Actions.

## ✨ Novedades v2.1.1 (*Catálogo Completo de Apps UWP / Store*)
- **🎞️ Compatibilidad 100% con Wallpaper Engine y fondos animados (Windows 10 y Windows 11 24H2 / 25H2 / 26H2):**
  - Los iconos nativos de Windows ahora se ocultan limpiamente mediante región vacía (`SetWindowRgn`) manteniendo `SysListView32` visible (`WS_VISIBLE`), evitando que Windows 11 Raised Desktop desmonte el `WorkerW` de Wallpaper Engine o congele los fondos animados.
  - Anclaje dinámico de Z-order (`desktop_anchor_insert_after`) que coloca Widgets e Iconos macOS siempre por encima de `Progman` y del `WorkerW` de Wallpaper Engine/Lively y por debajo de todas tus apps.
  - Exclusión inteligente de superficies de fondos animados en el detector de pantalla completa, auto-ocultado del Dock, Barra de Menú, Alt+Tab y Mission Control, además de clic derecho y selección por arrastre funcionando directamente sobre fondos animados.
- **📱 Launchpad (`Win`), Spotlight y Siri con TODAS tus apps (UWP / MSIX / Microsoft Store / Drivers):**
  - Indexación nativa por Shell COM (`FOLDERID_AppsFolder`) en ~10 ms que incluye **Microsoft Store**, **NVIDIA Control Panel**, **NVIDIA App**, **Xbox**, **WhatsApp**, **Paint**, **Fotos**, **Reloj**, **Calculadora**, **Configuración** y todas las apps Win32 y de la Tienda.
  - Extracción de iconos HD (`IShellItemImageFactory` 128×128) enmarcados automáticamente en squircle *Liquid Glass* macOS 26, lanzamiento nativo vía `shell:AppsFolder` y posibilidad de anclar apps de la Store al Fluid Dock.

## ✨ Novedades v2.1.0 (*Mega Update · iOS 26 / macOS 26 Tahoe*)
- **🎛️ Centro de Control 3.5 (`Ctrl + Alt + N`):** diseño simétrico *Liquid Glass* con brillo real por hardware (`dxva2.dll` DDC/CI + WMI), **Luz Nocturna (Night Shift)** por rampa gamma real, volumen WASAPI, **botón rápido de silencio de micrófono** (`V` micro, `C` cuentagotas), selector de salidas/entradas de audio en vivo, reproductor compacto y telemetría CPU/RAM clicable al Administrador de tareas (`0,00 MB` RAM al cerrarse).
- **🏝️ Dynamic Island 6.0 (`Ctrl + Alt + I`):** visualizador musical de **22 barras** en vivo, controles micro SF vectoriales (`‹ ⏯ ›`) al pasar el ratón sobre la píldora compacta sin expandirla, **Cronómetro con vueltas copiables + Pomodoro (`×N`)**, selector de **Plan de Energía de Windows** (`Ahorro | Equilibrado | Alto Rend.`), Estante de archivos (Drop Zone) con botón **Vista (Quick Look)**, cambio rápido `°C / °F` en Clima e indicador de modo Focus/No Molestar.
- **🪟 Mission Control 2.5 (`Ctrl + Alt + M`) & Snap Zones 11 Zonas:** vista Exposé GPU en vivo con **Cuartos 2×2** (distribuye hasta 4 ventanas en un clic), **Dividir 50/50**, botones `L | R | M | ×` por ventana, barra superior de **6 tarjetas Snap Zones** incluyendo **Cuartos (1/4)**, y **Alt+Tab 3.0** multi-monitor.
- **🔍 Spotlight 5.5 (`Alt + Space`) & Quick Look 2.5:** portapapeles fijado (`★`), constantes matemáticas (`pi`, `tau`, `e`), utilidades de desarrollador (`unix`/`epoch`, `slug`, `lorem`, `base64`, `sha256`, `urlenc`, divisas, unidades), diagnóstico instantáneo (`sys`), temporizador natural (`timer 10`, `pomodoro`) y cambio directo de plan de energía (`power high/balanced/saver`). **Quick Look 2.5** incluye resaltado de código con numeración de líneas, zoom de imágenes (`+`/`-`/`F`/`0`), galería `←/→` y metadatos de resolución/líneas.
- **🗣️ Siri 4.0 Offline (`Ctrl + Alt + Space` / «Oye Siri»):** motor de voz local con **0 falsas activaciones**, hasta **3 comandos encadenados** (*«pon modo alto rendimiento y ventana arriba derecha»*), control de planes de energía, encaje en cuartos, micrófono, Launchpad, Luz Nocturna, cronómetro y procesos en segundo plano.
- **🔒 Pantalla de Bloqueo iOS 26 Multi-Monitor (`Ctrl + Alt + L`):** 3 complicaciones interactivas (Clima, Temporizador/Recordatorios y CPU/RAM/Night Shift), controles multimedia y de reloj desde teclado sin desbloquear (`Tab` cambia el estilo de reloj, `←`/`→`/`P` música, `M` silencio, `N` Luz Nocturna) y protección anti-superposición.
- **🧩 13 Widgets iOS 26 (`S · M · L`) + Fluid Dock 4.0 + Menús Contextuales 2.0:** selector nativo de **Plan de Energía** en Batería/Energía, relojes mundiales con día relativo (`Ayer / Hoy / Mañ.`), limpieza 1-clic en Recordatorios, vistas previas GPU en el Dock con `L / R / — / ×`, Downloads Stack 2.0 con ordenación y Quick Look, **Tray Capsule 3.0** con filtro al teclear, **Esquinas Activas macOS** configurables, **Color Picker 2.0** (`HEX / RGB / HSL / CSS` con `Tab`) y OSD HUD 2.0 a 240 Hz para Brillo, Bloq Mayús, Modo Juego, Focus, Luz Nocturna, Micrófono y Plan de Energía.

## 📦 Instalación y actualización rápida
1. Descarga **`AetherInterface-2.1.4-x64.msi`** desde [GitHub Releases](https://github.com/aetherInterface/Aether-Interface/releases/latest).
2. Ábrelo y sigue el asistente (no requiere permisos de administrador; actualiza limpiamente desde v2.1.3 conservando tus ajustes).
3. Si ya tienes Aether Interface Pro instalado, abre **Ajustes (`Ctrl+Alt+S`) → Actualizaciones → Buscar actualizaciones** para descargar e instalar `v2.1.4` automáticamente con verificación SHA-256.

## ⌨️ Atajos globales
| Atajo | Acción |
| --- | --- |
| `Alt + Space` | Abrir / cerrar Aether Spotlight 5.5 (`> cmd` ejecuta Siri 4.0 por texto) |
| `Ctrl + Alt + N` | Abrir / cerrar Centro de Control 3.5 (brillo, Night Shift, volumen, micro, audio) |
| `Ctrl + Alt + M` | Abrir / cerrar Mission Control 2.5 (Exposé GPU · Cuartos 2×2 · Dividir 50/50) |
| `Alt + Tab` | Cambiador de ventanas macOS 26 con Vistas Previas en Vivo GPU (`W` cierra) |
| `Win` | Abrir Launchpad 2.0 con favoritos (o bloqueada en juegos con **Modo Juego**) |
| `Ctrl + Alt + Space` | Activar asistente por voz «Oye Siri» 4.0 en la Isla Dinámica |
| `Ctrl + Alt + ← / → / ↑ / ↓` | Acoplar ventana activa con silueta Liquid Glass Ghost Preview |
| `Ctrl + Alt + L` | Pantalla de bloqueo iOS 26 multi-monitor (240 Hz) |
| `Ctrl + Alt + S` | Abrir Ajustes Studio 5.0 (pestañas `1`–`6`, `Esc` cerrar, `↺ Fábrica` doble confirmación) |
| `Ctrl + Alt + T` | Mostrar / ocultar barra de tareas de Windows |
| `Ctrl + Alt + W` | Mostrar / ocultar los 13 widgets de escritorio |
| `Ctrl + Alt + I` | Expandir / contraer Isla Dinámica |
| `Ctrl + Alt + V` / `C` | Historial de portapapeles fijado / Cuentagotas 2.0 (`Tab` alterna HEX/RGB/HSL/CSS) |

## 🛠️ Compilar desde código fuente
- **Compilar instalador `.msi` local:** ejecuta `Compilar_Instalador_MSI.bat` (genera `dist\AetherInterface-2.1.4-x64.msi`, `.sha256` y `dist\version.json`).
- **Restauración de emergencia:** ejecuta `Restaurar_Windows.bat` o `aether-interface.exe --restore`.
