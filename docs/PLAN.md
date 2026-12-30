# Plan

Un solo `.exe` para Windows 11 que cubre lo útil de [PC Manager](PC-MANAGER.md) gastando mucho menos.

## Arquitectura

- **Un proceso y una ventana.** Al cerrarla no queda nada en memoria. El proceso residente llegará con la barra de herramientas y los avisos emergentes, que son lo único que lo necesita, y solo si se activan.
- **Nada trabaja sin que se vea.** Los datos en vivo se leen con la ventana visible y solo los de la página abierta. Minimizada, la ventana suelta también los recursos gráficos.
- **Lo lento va a un hilo que termina al acabar.** La ventana nunca se bloquea.
- **La lógica no sabe dónde está el PC real.** Las carpetas y el registro le llegan como parámetro. Las rutas reales no existen en las compilaciones de prueba, así que ninguna prueba puede tocarlas.
- **Sin administrador.** Solo se pide para la acción que lo exige, en un proceso aparte que hace eso y termina.
- **Sin red ni telemetría.** Dependencias: `windows` y `serde_json`.

| Archivo | Qué hace |
|---|---|
| `src/ui/` | Interfaz con Direct2D, de ToysRust: controles, temas, Mica, teclado y lectores de pantalla |
| `src/overview.rs` | Procesador, memoria y discos |
| `src/clean.rs` | Analizar y limpiar, con una lista cerrada de lugares |
| `src/procs.rs` | Procesos: listar, agrupar, proteger y cerrar |
| `src/startup.rs` | Programas de inicio |
| `src/pages/` | Lo que se ve |
| `src/settings.rs`, `src/lang.rs` | Ajustes e idiomas |

De ToysRust (MIT, del mismo autor) se copian la interfaz, la escritura atómica de ajustes, el sistema de idiomas y la compilación. Se queda fuera todo lo de PowerToys.

## Reglas de seguridad

1. **Limpiar**: primero se analiza. Solo se borran los archivos de ese análisis que se marquen y confirmen; no hay nada marcado de antemano.
2. Antes de borrar cada archivo se comprueba que sigue siendo el mismo, que está donde debe y que nadie lo usa. No se siguen enlaces ni puntos de reanálisis.
3. **Procesos**: nunca se ofrece cerrar los de Windows, los de otros usuarios ni los servicios. Justo antes de cerrar se comprueba que es el mismo proceso.
4. **Inicio**: no se borra ninguna entrada. Se usa la misma marca que el Administrador de tareas, y por eso siempre se puede volver a activar, también desde Windows.

## Orden

1. **Prueba 1**: ventana (tema claro y oscuro, inglés y español), resumen, limpieza del usuario, procesos, inicio y configuración.
2. **Prueba 2**: archivos grandes, descargas y duplicados (a la Papelera), uso del disco por carpetas y limpieza de Windows con administrador.
3. **Prueba 3**: desinstalar apps y sus restos, y accesos a Seguridad de Windows, Windows Update y controladores.
4. **Prueba 4**: barra de herramientas y avisos emergentes, con el proceso residente. Revisión del estado del PC, instalador y actualizaciones.

## Decisiones

- Interfaz en inglés al empezar, como ToysRust; se cambia en Configuración.
- El icono es provisional. El definitivo se elegirá entre varios prototipos.
- El tamaño de lo borrado es la suma de los archivos, no una promesa de velocidad.
