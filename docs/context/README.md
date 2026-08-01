# Contexto del proyecto `fm`

Documento de traspaso. Recoge en qué estado quedó el proyecto, qué decisiones
se tomaron y por qué, y qué trampas conviene conocer antes de tocar el código.

**Última actualización:** 2026-08-01 · **Estado:** terminado. La rama
`feature/codigo-en-ingles-y-nuevas-funciones` —que pasó **todo** el código a inglés, rehízo el
cuadro de atajos y añadió tres funciones: crear archivos y carpetas (`a`), abrir una pestaña de
terminal en la carpeta actual (`t`) y previsualizar imágenes y SVG— ya está fusionada en `main`
(PR #1, `07fed3c`).

**Este documento es el traspaso interno.** El comportamiento visible y su porqué —los topes de
la vista previa, la regla del asterisco, el AppleScript de la pestaña de terminal, qué queda en
disco si sales durante una operación larga— vive en [`docs/internals.md`](../internals.md), que
recogió ese material cuando el `README.md` pasó a ser el escaparate público del proyecto, en
inglés.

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
la búsqueda la convierte en recursiva** sobre todo el subárbol. Después de él,
los que más se notan: `a` (crear un archivo, o una carpeta si el nombre acaba
en `/`, con `Tab` ciclando las extensiones frecuentes), `A` (una carpeta y sus
intermedias), `y` (copiar al portapapeles del sistema, como un ⌘C de Finder),
`t` (escribir un comando y ejecutarlo aquí, con su salida de vuelta dentro de
`fm`), `T` y `C` (una terminal en la carpeta que se está mirando, la segunda
con Claude Code arrancando dentro) y pasar el cursor sobre una imagen, que la
enseña en la tercera columna.

`T` y `C` no deciden solas dónde: preguntan con un cuadro de una tecla —`t`
pestaña, `l` split a la derecha, `j` split abajo—, que es lo que permite dejar
Claude al lado del gestor en vez de encima.

Tres variables de entorno gobiernan lo que depende de la terminal concreta:
`FM_TERMINAL`, un comando con `{}` en el sitio de la carpeta —y un `{cmd}`
opcional en el del comando— que manda sobre la detección de `T` y `C`;
`FM_CLAUDE`, el comando que arranca `C` (por defecto `claude`); y
`FM_IMAGE_PROTOCOL=halfblocks`, que fuerza el dibujado de imágenes con medios
bloques unicode. Las tres están en `fm --help`, y hay un test que exige que
toda variable que la aplicación lea aparezca ahí.

## 3. Cómo desarrollarlo

```bash
cargo test                                    # 262 tests + 3 ignorados
cargo clippy --all-targets -- -D warnings     # debe salir limpio
cargo build --release
tests/e2e/run.sh                              # el binario entero, tecla a tecla
```

El último no es un test de cargo y por eso se invoca aparte: necesita el
binario de release y `expect`, y lo que hace es teclear sobre la interfaz de
verdad en un pty propio y leer la pantalla que dibuja. Cubre diez cosas que la
suite no puede mirar porque no dibuja nada. Si se le pasa otro binario:
`BIN=/tmp/fm-target/release/fm tests/e2e/run.sh`.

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
  main.rs          193   arranque, guard de terminal, panic hook, argumentos, --help
  lib.rs            14   expone el crate para los tests de integración
  command.rs       350   ejecutar una línea de shell aquí y traerse lo que escribió
  config.rs        196   los números que ajustan la aplicación: tiempos, topes, anchos
  event.rs          85   canal único: teclado + tick + mensajes de los workers
  terminal.rs      512   abrir una terminal —pestaña o split— con o sin comando dentro
  pasteboard.rs    141   poner archivos en el portapapeles del sistema
  app/
    mod.rs         435   la struct App, su constructor, on_event y los toasts
    state.rs       147   Mode, Modal, PendingAction, Toast, Cut, Flow, Severity
    keys.rs        335   el mapa de teclas: vista normal, modales y ciclo de extensión
    navigation.rs  291   cursor, entrar y salir, releer y reordenar el listado
    operations.rs  760   los diálogos, la puerta a fs::ops y a la shell, y sus hilos
    search.rs      227   teclas del buscador, filtro local y recorrido recursivo
    text.rs         52   las piezas de texto que no necesitan nada de App
    editing.rs      49   el buffer de un modal, editado por caracteres enteros
  fs/
    mod.rs           6   solo declara los módulos
    entry.rs        83   Entry y EntryKind
    listing.rs     190   leer directorio, ordenar, filtrar ocultos
    format.rs      174   tamaños, fechas, permisos, truncado por ancho visual
    sizer.rs       474   servicio de pesos: hilos, caché, generación, cancelación
    search.rs      389   filtro difuso local y recorrido recursivo
    ops.rs         964   crear, renombrar, mover, papelera, borrado permanente
  ui/
    mod.rs          25   render raíz, solo delega
    theme.rs       147   paleta y color del peso por magnitud
    panes.rs       185   las tres columnas
    preview.rs     751   vista previa: texto, carpeta, metadatos e imagen
    statusbar.rs   120   barra inferior y toasts
    modal.rs       411   los ocho diálogos y la tabla de atajos
    image.rs       236   decodificar una imagen y rasterizar un SVG
```

`command.rs` cuelga de la raíz por lo mismo que `terminal.rs` y
`pasteboard.rs`: no es una operación de sistema de archivos, es cómo se le pide
algo al sistema operativo. Son el par de la misma pregunta —«llévame a una
terminal» y «ejecuta esto y cuéntame»— y por eso están al mismo nivel.

`pasteboard.rs` cuelga de la raíz por lo mismo que `terminal.rs`: no es una
operación de sistema de archivos, es cómo se le pide algo al sistema
operativo. Y no se llama `clipboard.rs` porque `App::clipboard` ya existe y es
otra cosa —el cortar/pegar interno, lo que llena `x` y vacía `p`—; `pasteboard`
es como llama macOS al del sistema y la ambigüedad se evita sin renombrar
nada.

`app.rs` tenía 1503 líneas y era con diferencia el archivo más grande; ya está
partido en `app/`, con `mod.rs` reducido a la struct `App`, su constructor y
`on_event`, y un archivo por responsabilidad. Los tipos de estado se
reexportan desde `app`, así que `crate::app::Modal` y compañía siguen
resolviendo igual y ni `ui/` ni `tests/` tuvieron que cambiar de import. El
archivo más grande que queda es `fs/ops.rs`, que es sobre todo tests inline.

Los dos archivos nuevos están donde están por lo mismo. `terminal.rs` cuelga de
la raíz y no de `fs/` porque no toca el sistema de archivos: lo único que sabe
es cómo se le pide una pestaña a cada emulador, que es una pregunta con una
respuesta distinta por emulador y por plataforma. Y `ui/image.rs` no sabe que
existe una terminal: devuelve un `DynamicImage` y es `ui/preview.rs` quien
decide cómo llega a la pantalla, que es lo que permite ejercitar la
decodificación sin abrir ninguna.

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

**Ninguna operación toca el disco sin confirmación.** Las cinco llamadas que
mutan el disco fuera de `fs/ops.rs` —crear se sumó a las cuatro originales—
son alcanzables únicamente desde `App::confirm`, y este solo desde un `Enter`
sobre un diálogo aceptado. Si tocas `app/` —y en particular
`app/operations.rs`, que es donde vive esa puerta—, mantén esa propiedad: es la
razón de ser de toda la capa de modales. Crear no fue una excepción por ser
inofensivo: `a` abre un `Modal::Input` y `PendingAction::Create` pasa por la
misma puerta que el borrado permanente.

**`App::open_files` existe para que los tests no lancen aplicaciones.** Está a
`true` en producción y a `false` en los helpers de test. Sin él, un test que
pulse `l` sobre un archivo abre TextEdit en el escritorio de quien ejecute la
suite. Ya pasó una vez.

**Todo el código está en inglés; la conversación y esta documentación, en
español.** La regla anterior era la contraria —interfaz en inglés, código
comentado en español— y se invirtió: hoy va en inglés todo lo que se escribe
dentro de un archivo del repositorio, es decir los identificadores, los
comentarios y doc-comments, los nombres de las funciones de test, los mensajes
de `assert!` y los literales que acaban en pantalla. Se quedan en español la
conversación, los mensajes de commit y los dos README, que son documentación
para quien usa el proyecto y no código. La regla vive en `CLAUDE.md` porque es
lo que se carga en cada sesión sin que nadie tenga que acordarse; escrita solo
aquí, se habría perdido a la primera. Al traducir la interfaz se perdió además
la concordancia de número del castellano: en inglés «moved», «deleted»,
«marked» y «cut» son invariables, así que solo pluralizan los sustantivos
(`text::items`, que sustituyó a la antigua `conteo`, y «result»/«results» en la
cabecera de búsqueda).

**La tabla de atajos es un dato, no un literal alineado a mano.** Antes era un
único `&str` con tres pares tecla-acción por fila y los espacios contados a
ojo. Cuando una fila rozaba el ancho del cuadro, `Wrap` la partía en dos y la
alineación —lo único que decía qué tecla iba con qué acción— se deshacía en
pantalla. Ahora `HELP` es un array de secciones con sus filas y `help_lines()`
calcula el relleno contra los anchos de `config`; una acción por línea y dos
columnas de secciones es lo que ya no puede crecer de más. Si añades un atajo,
añade una fila: no toques espacios. El test que mide fila a fila que ninguna se
pasa del interior del cuadro es lo que impide que vuelva a torcerse.

**El portapapeles se escribe con AppKit, no con `osascript`.** Se probaron las
tres vías antes de decidir. El `set the clipboard to POSIX file …` de
AppleScript no sabe llevar más de un archivo: una lista de furls sale como un
tipo opaco `dyn.…` que nadie sabe pegar. El puente ObjC de
`osascript -l JavaScript` convierte `clearContents()` en una propiedad y muere
con «is not a function». Queda AppKit, que además escribe exactamente lo que
escribe un ⌘C de Finder —`public.file-url` y `NSFilenamesPboardType`, que son
los que hacen que el pegado funcione en Chrome, Slack, Mail y Finder—. Y la
razón que decide: por AppKit los tests pueden escribir en un pasteboard propio
y leerlo de vuelta, así que se comprueba el efecto real y no una cadena que la
suite se construyó a sí misma.

**Y la lista de archivos se escribe dos veces, a propósito.** Lo que deja
`writeObjects` es una promesa, y quien la cumple es el proceso que la hizo: con
tres archivos copiados y el escritor muerto en el acto, solo uno seguía en el
portapapeles; manteniéndolo vivo un segundo, los tres. Medido, no deducido. Por
eso `NSFilenamesPboardType` se escribe además a mano con `setPropertyList`, que
copia los bytes al servidor en el momento. `fm` no se muere después de copiar
—vuelve a su bucle— pero un `y` seguido de un `q` antes de pegar no es raro ni
perdonable. El test que lo fija necesita un proceso que muera de verdad y va
`#[ignore]` porque escribe en el portapapeles de quien ejecute la suite: sobre
un pasteboard con nombre propio **el defecto no se reproduce**, y una primera
versión del test pasaba en verde sin mirar nada. Lo cazó la verificación por
mutación, que es justo para lo que está.

**Ghostty ejecuta el comando de `C` con `initial input`, no con `command`.** Su
diccionario AppleScript ofrece las dos, y la obvia es la mala: `command:` lanza
el programa **en lugar de** la shell, así que no hereda el `PATH` de login
—`command:"claude"` cerró la pestaña sin ejecutar nada, porque el binario vive
en `~/.local/bin`— ni la configuración de la shell, y al salir del programa no
queda nada detrás. `initial input:` escribe el mismo comando **dentro de la
shell de siempre**: mismo `PATH`, mismo prompt, y al cerrar Claude la pestaña
sigue ahí, en la carpeta correcta. El salto de línea que lo ejecuta lo pone el
script (`& return`) y no el argumento, que sigue siendo un dato.

**`A` no necesitó ni una línea de `fs/ops.rs`.** `ops::create` ya distinguía
archivo de carpeta por la barra final y ya creaba los intermedios; lo único que
hacía falta era un diálogo que supiera de antemano que va a crear una carpeta.
Que `CreateDir` sea una variante propia de `PendingAction` y no un booleano
dentro de `Create` tiene una consecuencia buscada: el `Tab` que cicla
extensiones sigue atado a `Create` y no aparece en el diálogo de carpeta, donde
ofrecer `.md` no significaría nada.

**`Picker::from_query_stdio()` va antes de `ratatui::init()`.** No es cuestión
de gusto: la consulta escribe en stdout, lee la respuesta de la terminal con el
modo crudo activado y lo desactiva al terminar. Ejecutada después de `init`,
ese último paso dejaría a ratatui convencido de que la terminal sigue en crudo
cuando ya no lo está, y la aplicación dejaría de leer teclas. Si alguna vez hay
que mover esa línea, este es el motivo por el que está donde está.

**El resolutor de `<image href>` de usvg va desactivado.** Por defecto hace un
`std::fs::read` de la ruta que diga el SVG, sea cual sea. La vista previa se
dispara al mover el cursor, sobre un archivo que nadie ha dicho que quiera
abrir: con el resolutor puesto, pasar por encima de un SVG hostil habría leído
el archivo que ese SVG quisiera. Las URL `data:` siguen funcionando, porque
llevan sus propios bytes. Hay un test que lo fija.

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
perdía sus últimas líneas en una terminal de 90×25 — justo las que distinguían
la Papelera del borrado irreversible y las que decían cómo salir. Rehacer el
cuadro de atajos quitó la causa de que se envolvieran las filas, no el motivo
de contar filas ajustadas: `draw_modal` los sigue contando, y hace bien.

**La TUI real sí se puede pilotar desde fuera, y hasta ahora se creía que no.**
Quedó anotado como limitación porque el `send key` de Ghostty acepta el comando
y no entrega nada, y su `input text` va envuelto en *bracketed paste*. La vía
que sí funciona no pasa por Ghostty: `expect` levanta su propio pty y manda las
teclas por ahí. Lo que faltaba era una línea, `set stty_init "rows 30 cols
100"` **antes** del `spawn`: sin tamaño de pty, ratatui calcula un área vacía y
no dibuja ni un byte, y el volcado sale de cero bytes sin ningún error que lo
explique.

Con eso hay otra trampa detrás: **buscar una cadena en el flujo en bruto falla**.
Ratatui redibuja por diferencias, así que manda solo las celdas que cambian y
un texto cuya primera letra ya coincidía con lo que había debajo llega partido
por un posicionamiento. Hay que aplicar los `ESC[fila;colH` y reconstruir la
rejilla para leer lo que de verdad se ve. Son treinta líneas de Python y es lo
que convierte «probé el binario» en algo comprobable.

## 7. Cobertura: qué está probado y qué no

262 tests pasando y 3 ignorados: la columna suma los 265 que hay escritos. Los
unitarios viven junto a su módulo; los de integración en `tests/`.

| Suite | Tests | Cubre |
|---|---|---|
| `tests/operations.rs` | 51 | Que ninguna operación se ejecute sin confirmación aceptada, el ciclo de extensiones de `Tab`, el ciclo entero del comando de `t` —incluida su cancelación— y que `T` y `C` pregunten antes de abrir nada |
| `tests/ui_*.rs` | 33 | Layout, truncado, barrido de anchos 1..157, los ocho modales, que ninguna fila del cuadro de atajos se salga del cuadro y cuánto margen le queda |
| `tests/terminal.rs` | 30 | Detección por `TERM_PROGRAM`, `FM_TERMINAL` con y sin `{}` y `{cmd}`, que cada dirección produzca su script y no el de la otra, y que ni una carpeta ni un comando con comillas se cuelen en el AppleScript |
| `fs::ops` (inline) | 24 | Crear archivos, carpetas y caminos intermedios, renombrado, colisiones, capitalización, movimientos entre volúmenes reales, borrado |
| `tests/command.rs` | 19 | La shell elegida, las dos tuberías, los topes de salida y que se digan, la carpeta de trabajo, y que cancelar se distinga de estrellarse |
| `tests/search.rs` | 19 | Regla del asterisco, recorrido único, cancelación, truncado |
| `tests/navigation.rs` | 11 | Teclas, entrar y salir, marcas, anclaje del cursor |
| `tests/pasteboard.rs` | 9 | Qué tipos y qué rutas se escriben, en qué orden, el descarte de lo que ya no está, y que la lista entera sobreviva al proceso que la copió |
| `fs::sizer` (inline) | 9 | Suma, enlaces simbólicos, cancelación real, caché, carreras |
| `ui::image` (inline) | 9 | Decodificar por contenido y no por nombre, rasterizar SVG dentro de su caja, topes, y que un `<image href>` no lea del disco |
| Resto inline | 48 | Formateo, listado, búsqueda difusa, vista previa (texto, metadatos e imagen), tema, `--help` |

Dos de esos tests miden **tiempo** y no solo resultado, y conviene saber por
qué antes de tocarlos: el de la cancelación de un comando falla si la espera
vuelve a aguardar a que cierren las dos tuberías, porque un `sleep` nieto las
mantiene abiertas y medir eso costó 29,74 segundos reales con el cuadro
«Running» puesto. El otro es el del cuadro de atajos, que compara las filas que
mide la tabla con las que caben de verdad en 90×25 y falla con los dos números
en la cara.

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
- El tope de reserva de memoria al decodificar una imagen (el segundo
  `#[ignore]`, en `ui::image`): el test existe y pasa, pero construir la
  muestra —un PNG de 1,5 MB de un color plano que se despliega en 324 MB—
  cuesta esos mismos 324 MB y unos siete segundos en debug, tres veces lo que
  tarda la suite entera. Verificado a mano: con el tope puesto, `load` dice que
  no en menos de medio milisegundo y sin reservar nada.
- El `spawn` de la terminal. `detect`, `command_for` y `outcome_for` son puras
  y sí se testean; lanzar el proceso no, y por eso existe el flag
  `App::spawn_terminal`, apagado en los tests por el mismo motivo que
  `open_files`. Lo que sí se ejercita fuera de la suite, sobre el binario de
  release y pilotando la TUI de verdad, es el **end-to-end**: diez
  comprobaciones que van desde «`t` no ejecuta nada hasta el `Enter`» hasta
  que la última fila del cuadro de atajos sigue dentro del cuadro en 90×25.
  Y a mano, porque abre ventanas: `T`→`l` dejó un panel a la derecha en la
  carpeta pedida, y `C`→`j` uno debajo con un proceso `claude` vivo dentro y
  el panel titulado «claude». Los dos se cerraron después, y el recuento de
  paneles volvió al de antes.
- **`claude_command()`**, que resuelve `FM_CLAUDE`. `std::env::set_var` es
  `unsafe` en la edición 2024 y las variables son globales a todos los hilos de
  la suite, así que un test de esto ensuciaría a los demás. La lógica es un
  calco de la que `detect` aplica a `FM_TERMINAL`, que sí está cubierta.
- ~~**Pilotar la interfaz real tecleando desde fuera.**~~ **Ya se puede, y esta
  entrada se queda como estaba escrita para que se vea qué la desbloqueó.** Lo
  que no sirve sigue sin servir: el `send key` de Ghostty acepta el comando
  —rechaza los nombres de tecla inválidos— pero no entrega nada a la
  aplicación, y su `input text` va envuelto en bracketed paste, que la TUI lee
  como escapes sueltos (en una rama anterior eso llegó a renombrar un
  directorio sin querer). Lo que sí sirve es no pasar por Ghostty: `expect`
  levanta su propio pty y teclea ahí. Ver §6 para las dos trampas que lo hacían
  parecer imposible —el pty sin tamaño y el redibujado por diferencias—. Las
  teclas se siguen probando además mandando `AppEvent::Key` a una `App` real
  sobre un árbol temporal, que es más rápido y más preciso; el end-to-end es lo
  que comprueba que el binario entero, dibujado incluido, hace lo que la suite
  dice que hace.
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
- **Las imágenes se decodifican en el hilo del bucle.** El debounce de 80 ms y
  el tope de 32 MB por archivo hacen que no se note al navegar, pero el peor
  caso medido es de unos 187 ms sobre una foto de 24 megapíxeles, y en esos
  187 ms la aplicación no atiende el teclado. El destino correcto es un hilo
  trabajador con el mismo patrón de generación y cancelación que el sizer; es
  una tarea en sí misma, no un retoque.
- **Los SVG se ven sin su texto.** `resvg` se compila sin soporte de texto a
  propósito (ver el comentario de `Cargo.toml`): activarlo obliga a cargar las
  fuentes del sistema en cada arranque, y eso lo pagaría toda sesión de `fm` a
  cambio de algo que solo aparece en algunos SVG. Un `<text>` se rasteriza a
  nada; en un panel de unas 40×20 celdas tampoco se habría leído.
- **El portapapeles es solo de macOS.** `y` habla con `NSPasteboard`; fuera de
  ahí contesta que no hay portapapeles al que escribir. Las dependencias de
  AppKit están declaradas por target, así que el crate sigue compilando. Lo que
  falta para Linux no es un `#[cfg]` más: `wl-copy` y `xclip` son otra API y
  otro modelo —en X11 el portapapeles muere con el proceso que lo llenó—.
- **`Esc` sobre un comando mata la shell, no a sus nietos.** Un `npm install`
  que ya había lanzado su propio árbol deja procesos vivos. Matar el grupo
  entero pide `libc::kill(-pgid)` y un bloque `unsafe`, y este repositorio no
  tiene ninguno. Por lo mismo, la espera vuelve en cuanto el hijo sale y hay
  cancelación, sin aguardar a que cierren las dos tuberías: medido, un `sleep`
  nieto las mantiene abiertas 29,74 segundos con el cuadro «Running» puesto y
  el `Esc` ya gastado.
- **El comando de `t` no tiene terminal interactiva.** `vim`, `top` y todo lo
  que quiera adueñarse de la pantalla no funcionan ahí; `stdin` va a `/dev/null`
  precisamente para que un comando que pregunta no se quede esperando una
  respuesta que no puede llegar. Para eso están `T` y `C`. Tampoco hay alias ni
  nada que el `.zshrc` ponga en el `PATH` (ver §6).
- **Los splits son solo de Ghostty.** No por límite técnico sino por regla de
  la casa: no se da por buena una receta de AppleScript sin haberla visto
  funcionar, y iTerm2 no está en esta máquina. Pedirle un split abre una
  pestaña y lo dice.
- **stdout y stderr no llegan entrelazados** en el orden real: se muestra uno
  y detrás el otro. Entrelazarlos de verdad pide un pty o duplicar un
  descriptor, y concatenar ` 2>&1` al comando cambiaría lo que se escribió
  (`a && b 2>&1` solo redirige `b`).
- **Sin auto-refresco.** Los cambios hechos desde fuera de la aplicación
  requieren `R`. Tras un comando de `t` sí se relee, porque el comando ha
  podido cambiar la carpeta.
- **Enlaces duros:** renombrar un enlace duro sobre el nombre de otro se rechaza
  como «mismo archivo», igual que hace `mv`.
- **Sin copiar *dentro* de la aplicación.** `y` copia al portapapeles del
  sistema, que es otra cosa: sirve para pegar fuera, no para duplicar un
  archivo en otra carpeta de `fm`. Eso sigue fuera y sigue siendo barato con la
  infraestructura de modales y de cortar/pegar ya hecha: una tecla que llene
  `App::clipboard` sin marcar el origen para borrarlo, y el `p` de siempre.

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
   que falla cuando debe fallar. La rama del portapapeles añadió un cuarto
   ejemplar, y del tipo más engañoso: el test estaba bien escrito y comprobaba
   lo correcto, pero **sobre un escenario donde el defecto no ocurre** —un
   pasteboard con nombre propio en vez del general—, así que pasaba igual de
   verde con el arreglo puesto que quitado. Solo la mutación lo delató.

La rama que trajo el inglés y las tres funciones nuevas se hizo con la misma
receta y once tareas en cuatro olas: seis traductores en paralelo, una ola de
andamiaje que no se paraleliza —dependencias, constantes, campos de `App` y
firmas con `todo!()`, todo puesto por el orquestador— y tres agentes rellenando
cuerpos sin compartir ni un archivo. El andamiaje se separó a propósito de las
tareas que lo usan: es el único trozo que toca archivos de todos, y hacerlo
aparte es lo que permitió que la ola siguiente no colisionara.

La de `y`, `C` y `A` repitió el patrón con seis tareas en cuatro olas y cuatro
agentes en paralelo, cada uno en su worktree y con su propio
`CARGO_TARGET_DIR`: los archivos eran disjuntos, pero todos compilan el crate
entero y nadie debe tropezar con el archivo a medio escribir de otro. Lo que
más rindió esta vez fue **verificar en vivo antes de escribir el plan**: las
cuatro recetas del spec —qué API escribe el portapapeles, qué propiedad de
Ghostty ejecuta un comando, qué tipos hay que dejar para que el pegado
funcione— salieron de medir, no de leer documentación, y dos de ellas
contradecían la opción obvia. Los agentes encontraron además tres cosas que el
plan no decía: que al cuadro de atajos solo le queda una línea de margen, que
`cargo fmt` reformatearía el repositorio entero (no forma parte del flujo) y
que la cabecera de `app/operations.rs` llevaba una cuenta de teclas mal desde
antes.

## 10. Qué haría a continuación

Por orden de valor:

1. **Copiar dentro de la aplicación (`c` + `p`).** Ya está toda la
   infraestructura y es la ausencia que más se nota al usarlo. No lo cubre `y`,
   que copia al portapapeles del sistema para pegar **fuera**.
2. **Decodificar las imágenes en un hilo trabajador.** Es la limitación de las
   nuevas que más se puede llegar a sentir —187 ms sin teclado sobre una foto
   grande—, y el patrón de generación y cancelación del sizer ya está escrito y
   probado: se copia, no se inventa.
3. **Mover el re-ranking de la búsqueda a un hilo trabajador**, la otra
   limitación de rendimiento que queda.
4. **Auto-refresco con el crate `notify`**, para no depender de `R`.
5. **Resaltado de sintaxis en la vista previa** con `syntect`, si compensa el
   peso de la dependencia.
6. **Colgar el end-to-end de `cargo test`.** Ya está en `tests/e2e/` y pasa
   (ver §3 y §7), pero se ejecuta a mano: hace falta un binario de release y
   `expect`, que es lo que impide que sea un test más. Un `#[test] #[ignore]`
   que lo invoque lo convertiría en algo que se ejecuta solo en vez de algo que
   hay que acordarse de ejecutar.
7. **Matar el árbol de procesos al cancelar un comando**, no solo la shell. Pide
   `process_group` al lanzar y un `kill` de grupo, que hoy significa `libc` y un
   bloque `unsafe`: la primera vez que este repositorio tendría uno, así que es
   una decisión, no un retoque.

(«Dividir `app.rs`» estaba aquí y ya está hecho: ver §4. «Crear carpeta»
también, dos veces: `a` la crea si el nombre acaba en `/`, y `A` la crea
siempre. Y «un end-to-end que teclee sobre la interfaz real», que era el punto
6: la corazonada de que lo siguiente que había que probar era un pty propio
resultó ser la buena.)
