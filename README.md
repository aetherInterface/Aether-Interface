# Aether Interface Pro

Una interfaz de escritorio para Windows con Dock, widgets, búsqueda, controles de sistema y asistencia por voz.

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
| `Ctrl + Alt + L` | Bloquear Windows |
| `Ctrl + Alt + Space` | Asistente de voz |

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
