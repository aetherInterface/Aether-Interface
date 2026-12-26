# Aether Interface Pro (v4.0.0 — macOS 26 Tahoe Liquid Glass)

Una interfaz de escritorio nativa a 240 Hz para Windows 10/11 en Rust + Direct2D con motor óptico Liquid Glass en tiempo real, Fluid Dock con iconos cristalinos (`Original`, `Oscuro`, `Transparente`, `Tintado`), Barra de Menú Tahoe completa, Centro de Control flotante modular, Isla Dinámica, Spotlight 7.0, Aether Finder, pantalla de bloqueo estilo iPhone multi-monitor, widgets y asistencia por voz local.

## Instalación

Descarga el MSI desde [GitHub Releases](https://github.com/aetherInterface/Aether-Interface/releases/latest) y ejecútalo. Aether permite buscar actualizaciones desde **Ajustes → Actualizaciones**.

Si Windows solicita el instalador de una versión anterior, consulta la [versión correspondiente](https://github.com/aetherInterface/Aether-Interface/releases). Conserva una copia de tus ajustes antes de desinstalar o reinstalar.

## Uso rápido

| Atajo | Acción |
| --- | --- |
| `Alt + Space` | Buscar |
| `Ctrl + Alt + S` | Ajustes |
| `Ctrl + Alt + N` | Centro de control |
| `Ctrl + Alt + M` | Mission Control |
| `Ctrl + Alt + P` | Captura de pantalla |
| `Ctrl + Alt + L` | Pantalla de bloqueo estilo iPhone (multi-monitor) |
| `Ctrl + Alt + Space` | Asistente de voz |
| `Win + E` | Abrir Aether Finder |

### Aether Finder

Finder ofrece una ventana de archivos con barra lateral, pestañas, rutas navegables y vistas de iconos, lista, columnas y galería. Las carpetas conocidas respetan las ubicaciones configuradas en Windows, incluidas las redirigidas a OneDrive.

El instalador registra Finder para abrir carpetas y unidades del usuario. Un proceso ligero al iniciar sesión atiende `Win + E` cuando Aether no está abierto. Finder puede funcionar sin iniciar la interfaz completa.

- Para recuperar las asociaciones y el atajo de Windows, ejecuta `aether-interface.exe --disable-finder`. Para activarlos de nuevo, usa `--enable-finder`.
- `Restaurar interfaz de Windows` también restaura las asociaciones de Finder.
- Windows conserva su escritorio y su barra de tareas. Las aplicaciones que invoquen directamente `explorer.exe`, los cuadros de archivos y las ubicaciones virtuales pueden seguir usando el Explorador de Windows.

- Abre **Explorador de Aether** desde Spotlight o inicia `aether-interface.exe --finder`.
- Usa `Ctrl + L` para ir a una carpeta, `Ctrl + F` para filtrar la carpeta actual y `Ctrl + T` para abrir una pestaña.
- Usa `Ctrl + Shift + N` para crear una carpeta, `F2` para renombrar y `Espacio` para Vista rápida.
- Selecciona varios elementos con `Ctrl` o `Shift`. Copiar, cortar y pegar funcionan también con el portapapeles de Windows.
- El menú contextual permite añadir carpetas a favoritos, mover elementos a la papelera y mostrar archivos ocultos.

Los cuadros de abrir y guardar de otras aplicaciones y las ventanas abiertas directamente por Windows conservan su apariencia nativa.

### Archivos en Spotlight

Abre Spotlight con `Alt + Space`.

- Escribe `archivos factura` para buscar por nombre en Escritorio, Documentos y Descargas, incluidas subcarpetas.
- Escribe `recientes` para ver archivos modificados recientemente en esas carpetas.
- Pega una ruta absoluta con `Ctrl + V` para abrirla directamente.
- En un resultado de archivo, usa `Enter` para abrir, `Ctrl + Enter` para mostrar su carpeta, `Mayús + Enter` para vista previa y `Ctrl + Mayús + Enter` para copiar la ruta.

La búsqueda es local y tiene límites de profundidad y cantidad de archivos. Omite enlaces y carpetas de redirección especiales dentro de las carpetas buscadas para evitar recorridos circulares.
Para restaurar la interfaz de Windows, ejecuta `Restaurar_Windows.bat` o inicia Aether con `--restore`.

## Privacidad

Los ajustes y notas se gestionan localmente. El historial del portapapeles está desactivado por defecto y se activa en Ajustes → General → Portapapeles. Los favoritos fijados se guardan en la configuración local. El clima, las cotizaciones y las actualizaciones consultan servicios externos cuando se utilizan. Las actualizaciones se verifican con SHA-256 sobre HTTPS. Los MSI se distribuyen sin firma digital.

## Compilación

Se necesita Rust GNU para Windows de 64 bits, .NET Framework con System.Speech y WiX 3.14. Ejecuta `Compilar_Instalador_MSI.bat` para crear el instalador. El flujo de GitHub ejecuta las pruebas y publica una versión al crear una etiqueta `v<versión>` que coincida con `Cargo.toml`.
