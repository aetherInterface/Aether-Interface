# 🚀 Aether Interface Pro — v3.0.2 (*Liquid Glass Studio · iOS 27 / macOS 27 Edition*)

## Seguridad y recuperación en 3.0.2

Se admiten carpetas redirigidas de Windows, se conserva una copia de la configuración y el bloqueo usa Windows. La actualización exige HTTPS, SHA-256 y una firma Authenticode válida. El vigilante recupera la interfaz tras un cierre forzado.

## Publicar una actualización

El flujo de GitHub compila con Rust GNU de 64 bits, ejecuta las pruebas y Clippy y publica el MSI firmado al crear una etiqueta `v<versión>` que coincida con Cargo.toml. Configure los secretos de Actions `SIGNING_PFX_BASE64` y `SIGNING_PFX_PASSWORD` con un certificado de firma de código de confianza y su contraseña. El flujo detiene la publicación si falta la firma. El manifiesto y su hash se generan después de firmar.

Para compartir el código de la última revisión, ejecute `tools-source-archive.ps1`. El archivo se crea desde Git y excluye `target/`.

Entorno de escritorio nativo a **240 Hz** para **Windows 10 / 11** desarrollado al 100% en **Rust + Win32 + Direct2D** (`~11–20 MB` de RAM en reposo, `0.00%` CPU idle, **153+ tests unitarios**, 0 warnings).

## ✨ Novedades v3.0.1 (*Hotfix Fondo de Pantalla + Etiquetas de 2 Líneas*)
- **🖼️ Fondo de pantalla 100% visible en Windows 11 (estático Y Wallpaper Engine):** la ocultación de iconos nativos ahora se adapta automáticamente en tiempo real: con fondos estáticos de Windows mantiene `SHELLDLL_DefView` completamente opaco y sin `WS_EX_LAYERED` (corrigiendo el fondo blanco en Windows 11 24H2–26H2) ocultando solo `SysListView32`; si inicias **Wallpaper Engine / Lively**, cambia al instante a `LWA_ALPHA = 0` sobre `SHELLDLL_DefView` para mantener los fondos animados a FPS completos.
- **🔤 Etiquetas de 2 líneas en iconos del escritorio sin cortes:** reservado un alto fijo de `36 DIPs` y ancho mínimo de `88 DIPs` para la zona de texto en cualquier escala (`S / M / L`, incluyendo `84%`), con doble sombra suave estilo macOS para legibilidad total en nombres largos como *Rocket League®*, *Epic Games Launcher* o *Aether Interface Pro*.

## ✨ Novedades v3.0.0 (*Major Release · iOS 27 / macOS 27 Studio*)
- **🌡️ Telemetría Hardware GPU NVIDIA en vivo (NVML nativo · 0 dependencias):** lectura directa de uso **GPU %**, **temperatura °C** y **VRAM (GB)** vía `nvml.dll` (con fallback limpio a `0 MB` en equipos sin NVIDIA), integrada en **Dynamic Island**, **Control Center 4.0**, **Barra de Menú**, **Monitor PC**, **Gaming Hub** y **Ajustes Studio**.
- **📸 Motor de Captura Studio Instantánea (`Ctrl + Alt + P`):** captura sin pérdida de la pantalla principal a **PNG en tu Escritorio (`Aether_Capture_YYYYMMDD_HHMMSS.png`)** y copia instantánea al **Portapapeles (`CF_DIB`)** en un solo clic desde `Ctrl + Alt + P`, Centro de Control, Dynamic Island, Spotlight o Siri (`0.00 MB` RAM en reposo).
- **🎞️ Animaciones 240 Hz con física de resorte en TODAS las interfaces:**
  - **Launchpad (`Win`):** entrada suave con deslizamiento + fade a 240 Hz, píldora de categoría deslizante continua y elevación/escala fluida por icono al pasar el ratón o navegar con teclado.
  - **Spotlight 6.0 (`Alt + Space`):** entrada fluida desde arriba + píldora de selección deslizante a 240 Hz entre resultados.
  - **Centro de Control 4.0 (`Ctrl + Alt + N`):** suavizado visual 240 Hz en barras de brillo y volumen + insignia GPU °C/% en vivo.
  - **Ajustes Studio (`Ctrl + Alt + S`):** entrada suave a 240 Hz, eliminación de opciones redundantes (Dock siempre anclado a tu pantalla principal de Windows), limpieza automática de cachés heredadas y tarjeta *Motor en Vivo* con GPU en tiempo real.
- **🍅 Ciclo Pomodoro Automático (25m Enfoque → 5m / 15m Descanso):** avance automático inteligente con descansos cortos de 5 min y descanso largo de 15 min cada 4 sesiones completadas.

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
1. Descarga el MSI firmado desde [GitHub Releases](https://github.com/aetherInterface/Aether-Interface/releases/latest).
2. Ábrelo y sigue el asistente (no requiere permisos de administrador; actualiza limpiamente desde v3.0.0 / v2.x conservando tus ajustes).
3. Si ya tienes Aether Interface Pro instalado, abre **Ajustes (`Ctrl+Alt+S`) → Actualizaciones → Buscar actualizaciones** para instalar la versión disponible.

## ⌨️ Atajos globales
| Atajo | Acción |
| --- | --- |
| `Alt + Space` | Abrir / cerrar Aether Spotlight 6.0 (`> cmd` ejecuta Siri por texto) |
| `Ctrl + Alt + N` | Abrir / cerrar Centro de Control 4.0 (brillo, Night Shift, volumen, micro, GPU) |
| `Ctrl + Alt + M` | Abrir / cerrar Mission Control 3.0 (Exposé GPU · Cuartos 2×2 · Dividir 50/50) |
| `Ctrl + Alt + P` | Captura Studio Instantánea (PNG sin pérdida en Escritorio + Portapapeles) |
| `Alt + Tab` | Cambiador de ventanas macOS 27 con Vistas Previas en Vivo GPU (`W` cierra) |
| `Win` | Abrir Launchpad 3.0 a 240 Hz con favoritos (o bloqueada en juegos con **Modo Juego**) |
| `Ctrl + Alt + Space` | Activar asistente por voz «Oye Siri» en la Isla Dinámica |
| `Ctrl + Alt + ← / → / ↑ / ↓` | Acoplar ventana activa con silueta Liquid Glass Ghost Preview |
| `Ctrl + Alt + L` | Pantalla de bloqueo iOS 27 multi-monitor (240 Hz) |
| `Ctrl + Alt + S` | Abrir Ajustes Studio (pestañas `1`–`6`, `Esc` cerrar, `↺ Fábrica` doble confirmación) |
| `Ctrl + Alt + T` | Mostrar / ocultar barra de tareas de Windows |
| `Ctrl + Alt + W` | Mostrar / ocultar los 13 widgets de escritorio |
| `Ctrl + Alt + I` | Expandir / contraer Isla Dinámica 7.0 |
| `Ctrl + Alt + V` / `C` | Historial de portapapeles fijado / Cuentagotas 2.0 (`Tab` alterna HEX/RGB/HSL/CSS) |

## 🛠️ Compilar desde código fuente
- **Compilar instalador `.msi` local:** ejecuta `Compilar_Instalador_MSI.bat` (genera `dist\AetherInterface-2.1.4-x64.msi`, `.sha256` y `dist\version.json`).
- **Restauración de emergencia:** ejecuta `Restaurar_Windows.bat` o `aether-interface.exe --restore`.
