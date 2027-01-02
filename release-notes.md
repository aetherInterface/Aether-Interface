## Aether Interface Pro v7.0.0-beta.1 (Pre-release · Fases 0 y 1)

Primera versión de prueba de la serie **v7** (marcada como **Pre-release**: no se entrega automáticamente a los usuarios estables de `v6.0.2`).

### Fase 0 — Base de telemetría y canal beta
- **Perf HUD en vivo (`Ctrl + Alt + Shift + F` / `--perf-hud` / Ajustes → Actualizaciones):** cápsula flotante Liquid Glass sin consumo cuando está cerrada (`0 MB`), con tasa de refresco real de DWM (`Hz`), percentiles `p50 / p95 / p99` de intervalo de fotograma, coste `UI p99`, porcentaje de fotogramas perdidos, gráfica en tiempo real frente al presupuesto de fotograma y consumo de RAM/CPU.
- **Métricas reproducibles (`--perf-report`, `--perf-reset`, `--benchmark`):** exportación directa del informe de rendimiento y diagnóstico ampliado.
- **Pipeline Pre-release seguro:** las etiquetas `v7.0.0-beta.N` generan un `.msi` con versión numérica ascendente (`6.99.N` → `7.0.0`) y se publican como *Pre-release* en GitHub.

### Fase 1 — Motor de movimiento unificado (`motion.rs` + `spring.rs`)
- **Reloj único alineado al VSync real (`DwmGetCompositionTimingInfo`):** elimina el salto de `33 ms` en el primer fotograma tras reposo que provocaba microtirones al iniciar animaciones a 144/240 Hz.
- **Física de resorte unificada estilo Apple:** soporte `SpringConfig::from_apple(response, damping_ratio)`, `Spring2D` (ya activo en el resaltado de Alt + Tab), `SpringColor`, escalonado (*stagger*) y migración de los 18 `dt.clamp`, 9 suavizados `exp()` y 3 resortes manuales de Dock, Isla Dinámica, Barra de Menú, Centro de Control, Alt+Tab, Bloqueo y Ajustes.
- **Accesibilidad *Reducir movimiento*:** respeta automáticamente la opción de Windows *"Mostrar animaciones en Windows"* (`SPI_GETCLIENTAREAANIMATION`) e incluye interruptor propio en Ajustes.
