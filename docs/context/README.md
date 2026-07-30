# Contexto del proyecto `fm`

Documento de traspaso. Recoge en qué estado quedó el proyecto, qué decisiones
se tomaron y por qué, y qué trampas conviene conocer antes de tocar el código.

**Última actualización:** 2026-07-30 · **Estado:** terminado y fusionado en `master` (`007b746`);
encima va la rama `refactor/ingles-y-modularizacion`, que pasa la interfaz a inglés, parte
`app.rs` en `app/` y centraliza las constantes en `config.rs`

---

## 1. Qué es

`fm` es un gestor de archivos que se maneja entero desde el teclado dentro de la
terminal, con tres columnas al estilo Miller (padre · carpeta actual · vista
previa) y la estética de lazygit.

Lo que lo distingue de `ranger`, `nnn` o `lf`: **cada carpeta muestra su peso
recursivo real en disco**, calculado en segundo plano sin bloquear la
navegación. Eso convierte «ordenar por peso» en una operación útil de verdad —
ves de un vistazo qué está ocupando espacio sin entrar carpeta por carpeta.

## 2. Cómo usarlo

```bash
cargo install --path .     # instalar
fm                         # abrir la carpeta actual
fm ~/Descargas             # abrir una concreta
fm --icons                 # con iconos de Nerd Font
fm --help                  # ayuda, sin entrar en la interfaz
```

Dentro, `?` abre la lista completa de atajos. El menos evidente y el que más
merece la pena saber: **`/` filtra la carpeta actual, y un `*` al principio de
la búsqueda la convierte en recursiva** sobre todo el subárbol.

## 3. Cómo desarrollarlo

```bash
cargo test                                    # 136 tests + 1 ignorado
cargo clippy --all-targets -- -D warnings     # debe salir limpio
cargo build --release
```

**Importante en esta máquina:** el repositorio vive en `/Volumes/T9`, un volumen
exFAT donde cargo **no puede usar enlaces duros** para su caché incremental, así
que copia archivos en cada compilación y todo va notablemente más lento. Para
trabajar cómodo, manda el directorio de compilación al disco interno:

```bash
export CARGO_TARGET_DIR=/tmp/fm-target
```

No afecta al código, solo a dónde se guardan los artefactos.

## 4. Arquitectura

Tres capas sin ciclos. `fs/` es núcleo puro sin dependencia de terminal y se
testea sin abrirla; `ui/` solo lee estado y dibuja; `app/` es el **único**
sitio donde los eventos se traducen en mutaciones. Aparte, `config.rs` reúne
los números que ajustan el comportamiento (tiempos, topes, márgenes y
proporciones de la interfaz); la paleta se queda en `ui/theme.rs`.

```
src/
  main.rs          105   arranque, guard de terminal, panic hook, argumentos
  lib.rs            11   expone el crate para los tests de integración
  config.rs        119   los números que ajustan la aplicación: tiempos, topes, anchos
  event.rs          79   canal único: teclado + tick + mensajes de los workers
  app/
    mod.rs         378   la struct App, su constructor, on_event y los toasts
    state.rs       102   Mode, Modal, PendingAction, Toast, Cut, Flow, Severity
    keys.rs        214   el mapa de teclas: vista normal y modales
    navigation.rs  281   cursor, entrar y salir, releer y reordenar el listado
    operations.rs  280   los cuatro diálogos, la puerta a fs::ops y su hilo
    search.rs      222   teclas del buscador, filtro local y recorrido recursivo
    text.rs         52   las piezas de texto que no necesitan nada de App
    editing.rs      49   el buffer de un modal, editado por caracteres enteros
  fs/
    entry.rs        83   Entry y EntryKind
    listing.rs     189   leer directorio, ordenar, filtrar ocultos
    format.rs      174   tamaños, fechas, permisos, truncado por ancho visual
    sizer.rs       473   servicio de pesos: hilos, caché, generación, cancelación
    search.rs      388   filtro difuso local y recorrido recursivo
    ops.rs         834   renombrar, mover, papelera, borrado permanente
  ui/
    mod.rs          24   render raíz, solo delega
    theme.rs       147   paleta y color del peso por magnitud
    panes.rs       180   las tres columnas
    preview.rs     390   vista previa
    statusbar.rs   117   barra inferior y toasts
    modal.rs       195   los seis diálogos
```

`app.rs` tenía 1503 líneas y era con diferencia el archivo más grande; ya está
partido en `app/`, con `mod.rs` reducido a la struct `App`, su constructor y
`on_event`, y un archivo por responsabilidad. Los tipos de estado se
reexportan desde `app`, así que `crate::app::Modal` y compañía siguen
resolviendo igual y ni `ui/` ni `tests/` tuvieron que cambiar de import. El
archivo más grande que queda es `fs/ops.rs`, que es sobre todo tests inline.

### El bucle de eventos

Un hilo lee el teclado, otro emite un tick cada 120 ms, y los workers de pesos
y búsqueda escriben en el **mismo** canal. El bucle principal hace un `recv()`
bloqueante, drena lo pendiente con `try_recv()` para agrupar ráfagas, y
renderiza una vez por lote.

## 5. Decisiones de diseño no obvias

Estas son las que cuesta reconstruir leyendo el código, y las que más fácil es
romper sin darse cuenta.

**El cursor se ancla al path, no al índice.** Los pesos de carpeta llegan de
forma asíncrona, así que al ordenar por peso la lista se reordena sola mientras
el usuario la mira. Si el cursor se quedara en el índice 3 saltaría de archivo
en archivo. Se guarda el path de lo seleccionado antes de cada reordenación y se
reubica después. La lista se reorganiza bajo el cursor, no al revés.

**La partición conocido/desconocido está exenta de `reverse`.** Al ordenar por
peso, lo que todavía se está calculando va siempre al final, incluso con el
orden invertido — por el mismo motivo que el punto anterior.

**Solo se encolan los pesos de lo visible.** Entrar en una carpeta con
quinientas subcarpetas no debe lanzar quinientos escaneos sobre un disco USB.
Se encola el viewport más un margen, y más al hacer scroll.

**La cancelación es por contador de generación.** Un `AtomicU64` se incrementa al
cambiar de directorio; los workers comparan cada 512 entradas y abortan. Sin
esto, salir de una carpeta con `node_modules` deja cuatro hilos machacando el
disco durante minutos.

**El paralelismo del sizer es entre trabajos, no dentro de uno.** Cuatro hilos
calculan cuatro carpetas a la vez, cada uno secuencialmente. Así `dir_size` es
una función pura y testeable, y no se satura el disco con E/S aleatoria. Cuatro
y no más: en un disco externo, más hilos lo hacen *más lento*.

**El subárbol se recorre una sola vez por sesión de búsqueda.** Al escribir más
caracteres se refiltra en memoria lo ya recogido; nunca se vuelve a tocar el
disco. Es el modelo de fzf y es lo que mantiene la búsqueda usable en árboles
grandes.

**Todos los filtros de `ignore` van desactivados.** El crate respeta
`.gitignore` por defecto, y eso escondería `target/` y `node_modules/` — justo
las carpetas que más pesan y que el usuario más quiere encontrar. Un gestor de
archivos enseña lo que hay en disco. Hay un test que lo fija, verificado por
mutación. La única excepción deliberada es el contenido de `.git`.

**La vista previa tiene debounce de 80 ms**, con `Instant` y no con el contador
de fotogramas: un tick y una tecla pueden llegar en el mismo lote de eventos, y
una comprobación por frontera de fotograma dispararía con mucho menos de 80 ms
transcurridos.

**Ninguna operación toca el disco sin confirmación.** Las cuatro llamadas que
mutan el disco fuera de `fs/ops.rs` son alcanzables únicamente desde
`App::confirm`, y este solo desde un `Enter` sobre un diálogo aceptado. Si
tocas `app/` —y en particular `app/operations.rs`, que es donde vive esa
puerta—, mantén esa propiedad: es la razón de ser de toda la capa de modales.

**`App::open_files` existe para que los tests no lancen aplicaciones.** Está a
`true` en producción y a `false` en los helpers de test. Sin él, un test que
pulse `l` sobre un archivo abre TextEdit en el escritorio de quien ejecute la
suite. Ya pasó una vez.

**La interfaz está en inglés y el código se comenta en español.** Todo literal
que acabe en pantalla —títulos y cuerpos de diálogo, toasts, pistas de la
barra de estado, la tabla de `?`, los `#[error(...)]` de `OpError`, `--help`—
va en inglés; los comentarios y doc-comments van en español **sin excepción**,
y también los mensajes de `assert!` de los tests, que son diagnóstico para
quien programa y no interfaz. Al traducir se perdió la concordancia de número
del castellano: en inglés «moved», «deleted», «marked» y «cut» son
invariables, así que solo pluralizan los sustantivos (`text::items`, que
sustituyó a la antigua `conteo`, y «result»/«results» en la cabecera de
búsqueda).

## 6. Trampas del entorno

**macOS distingue mayúsculas o no según el volumen.** APFS y exFAT son
insensibles por defecto, pero APFS y HFS+ sensibles son formatos soportados y
seleccionables. Renombrar tiene que preguntarse **«¿el destino es el mismo
archivo?»** (dispositivo + inodo), nunca **«¿los nombres difieren solo en
mayúsculas?»**. La segunda pregunta destruye archivos en volúmenes sensibles.

**`fs::rename` falla con `CrossesDevices` entre volúmenes.** Mover del T9 al
disco interno cae siempre ahí, así que el fallback de copia + borrado no es
opcional. `std::io::ErrorKind::CrossesDevices` es estable en esta toolchain; no
hace falta `libc`. Y el origen solo puede borrarse si la copia terminó entera.

**`DirEntry::metadata()` no sigue enlaces simbólicos** (semántica `lstat`).
`std::fs::metadata` sí. Usar la primera al recorrer es lo que evita ciclos
infinitos con un enlace que apunte a su propio ancestro.

**El corte de 8 KB de la vista previa puede caer en mitad de un carácter
multibyte.** Una secuencia truncada al final del buffer sigue siendo texto;
`Utf8Error::error_len()` devuelve `None` exactamente en ese caso. Sin esa
distinción, cualquier archivo con acentos se muestra como binario según su
longitud.

**Ancho visual, no bytes ni caracteres.** Un glifo CJK o un emoji ocupan dos
celdas de terminal. `.len()` cuenta bytes y desborda paneles. Todo el truncado
pasa por `unicode_width`.

**Altura sobre filas ajustadas, no sobre líneas lógicas.** El alto de un modal
se calcula tras el ajuste de línea. Con la fórmula ingenua, el modal de ayuda
perdía su última línea en una terminal de 90×25 — justo la que distingue la
Papelera del borrado permanente.

## 7. Cobertura: qué está probado y qué no

136 tests pasando y 1 ignorado. Los unitarios viven junto a su módulo; los de
integración en `tests/`.

| Suite | Tests | Cubre |
|---|---|---|
| `fs::ops` (inline) | 18 | Renombrado, colisiones, capitalización, movimientos entre volúmenes reales, borrado |
| `tests/operaciones.rs` | 21 | Que ninguna operación se ejecute sin confirmación aceptada |
| `tests/busqueda.rs` | 19 | Regla del asterisco, recorrido único, cancelación, truncado |
| `tests/navegacion.rs` | 11 | Teclas, entrar y salir, marcas, anclaje del cursor |
| `fs::sizer` (inline) | 9 | Suma, enlaces simbólicos, cancelación real, caché, carreras |
| `tests/ui_*.rs` | 23 | Layout, truncado, barrido de anchos 1..157, los seis modales |
| Resto inline | 35 | Formateo, listado, búsqueda difusa, vista previa, tema |

**Lo que NO está cubierto por tests, y conviene saberlo:**

- El tope de 200.000 rutas de la búsqueda: verificado por inspección y con un
  límite inyectado, no generando 200.000 archivos reales.
- La cancelación del recorrido paralelo de búsqueda: verificada empíricamente
  (parada en ~2.181 de 20.080 entradas) pero no en la suite, por ser
  intrínsecamente sensible a carreras.
- El renombrado en volúmenes sensibles a mayúsculas: hay un test, pero está
  `#[ignore]` porque `cargo test` no puede ejecutarlo en un macOS normal.
  Para correrlo hay que montar un volumen sensible, apuntar `TMPDIR` a él y
  usar `cargo test -- --ignored`. Se dejó ignorado a propósito: antes se
  saltaba a sí mismo en silencio y se leía como cobertura sin serlo.
- El camino de iconos Nerd Font (`--icons`).

## 8. Limitaciones conocidas

- **Una operación larga no se puede cancelar.** No hay punto de cancelación en
  `fs::ops`, e interrumpir un `remove_dir_all` o una copia entre volúmenes a
  medias deja peor estado que esperar. Sí se puede **salir** (`q` o Ctrl-C),
  pero salir durante un movimiento entre volúmenes deja una copia parcial en el
  destino, porque el hilo muere sin ejecutar su limpieza.
- **La búsqueda recursiva re-ordena en el hilo principal.** Está limitada por un
  throttle adaptativo, pero cada pulsación sigue costando una pasada O(n) sobre
  las rutas acumuladas. El destino correcto es un hilo trabajador que sea dueño
  del vector acumulado; es una tarea en sí misma.
- **Sin auto-refresco.** Los cambios hechos desde fuera de la aplicación
  requieren `R`.
- **Enlaces duros:** renombrar un enlace duro sobre el nombre de otro se rechaza
  como «mismo archivo», igual que hace `mv`.
- **Sin copiar ni crear carpetas.** Quedó fuera del alcance de la primera
  versión a propósito; con la infraestructura de modales y de cortar/pegar ya
  hecha, ambos son baratos de añadir (`c` + `p` y `a`).

## 9. Cómo se construyó

Diseño → especificación → plan → ejecución, con la especificación y el plan
guardados en `docs/superpowers/`. La implementación se repartió en quince tareas
en cinco olas; las independientes se ejecutaron **en paralelo por agentes en
worktrees aislados**, con revisión tras cada tarea y una revisión completa de la
rama al final.

La clave que hizo posible el paralelismo: la primera tarea creó **todos** los
tipos y firmas con cuerpos `todo!()`, de modo que el proyecto compilaba desde el
minuto cero y cada agente posterior solo rellenaba cuerpos en su propio archivo.

**Los agentes encontraron once defectos en el plan original.** Ninguno era
visible releyéndolo. Vale la pena conocer los tres patrones, porque volverán a
aparecer:

1. **Comprobar una propiedad aproximada en lugar de la real.** «¿Los nombres
   difieren solo en mayúsculas?» en vez de «¿son el mismo archivo?». «¿Son estos
   bytes UTF-8 válido?» en vez de «¿son inválidos, o solo están cortados?». La
   aproximación funciona siempre en el caso común y destruye algo en el raro.
2. **Confundir la representación con lo que se ve.** Bytes contra columnas de
   terminal; líneas lógicas contra filas ajustadas. El mismo error conceptual se
   cometió dos veces en dos módulos distintos.
3. **Tests que no prueban nada.** Uno cuyo árbol de prueba nunca alcanzaba el
   punto de comprobación; otro que se saltaba a sí mismo en silencio. Los dos
   pasaban en verde y no miraban nada. Si un test importa, verifica por mutación
   que falla cuando debe fallar.

## 10. Qué haría a continuación

Por orden de valor:

1. **Copiar (`c` + `p`) y crear carpeta (`a`).** Ya está toda la infraestructura;
   son las dos ausencias que más se notan al usarlo.
2. **Mover el re-ranking de la búsqueda a un hilo trabajador**, para cerrar la
   última limitación de rendimiento.
3. **Auto-refresco con el crate `notify`**, para no depender de `R`.
4. **Resaltado de sintaxis en la vista previa** con `syntect`, si compensa el
   peso de la dependencia.

(«Dividir `app.rs`» estaba aquí y ya está hecho: ver §4.)
