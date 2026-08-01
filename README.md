# fm — gestor de archivos para terminal

`fm` es un gestor de archivos que se maneja entero desde el teclado, con
tres columnas al estilo Miller (padre · carpeta actual · vista previa) como
`ranger`, `nnn` o `lf`. Navegas, buscas, marcas, creas, renombras, mueves y
borras sin soltar el teclado y sin salir de la terminal.

## Qué lo distingue

Frente a `ranger`, `nnn` o `lf`, la diferencia es esta: **`fm` muestra el
peso real en disco de cada carpeta**, no solo el de los archivos sueltos.
Ese peso se calcula recorriendo el subárbol completo en un grupo de hilos en
segundo plano, así que nunca bloquea la navegación; mientras se calcula, la
columna enseña un spinner y el total parcial acumulado hasta ese instante, y
el resultado final queda en caché hasta que algo dentro de la carpeta
cambia. Ordenar por peso (`s`) es entonces una operación real: las carpetas
más pesadas —los `node_modules`, los `target`, la carpeta de fotos que
nadie ha vuelto a mirar— se ven de un vistazo, no hay que entrar en cada una
a mano para saber cuál conviene borrar.

> **El truco menos evidente de la aplicación:** la búsqueda (`/`) filtra la
> carpeta actual por defecto; escribir un `*` **al principio** la convierte
> en una búsqueda recursiva de todo el subárbol. Es una sola tecla que
> escala mentalmente en vez de dos modos separados — ver [La búsqueda](#la-búsqueda-y-la-regla-del-asterisco) más abajo.

## Captura

Esto es un volcado real de la interfaz: una `App` construida sobre un
directorio de ejemplo, renderizada sobre un `TestBackend` de ratatui de
96×18 y volcada a texto tal cual queda el búfer (por eso no lleva color:
en la terminal de verdad las carpetas se ven en azul negrita, los pesos
cambian de tono según su magnitud, y lo marcado se resalta en amarillo).

```
╭ …te/tmp/fm-demo ╮╭ /private/tmp/fm-demo/proyecto ──────────╮╭ fotos ─────────────────────────╮
│ archivado       ││  ▸ fotos                        2.8 MB  ││ atardecer.jpg  879 KB          │
│ proyecto        ││  ▸ src                           420 B  ││ perfil.png  244 KB             │
│                 ││  ▸ target                       3.3 MB  ││ playa.jpg  1.7 MB              │
│                 ││    Cargo.toml                     28 B  ││                                │
│                 ││    notas.txt                      49 B  ││                                │
│                 ││    README.md                      65 B  ││                                │
│                 ││                                         ││                                │
│                 ││                                         ││                                │
│                 ││                                         ││                                │
│                 ││                                         ││                                │
│                 ││                                         ││                                │
│                 ││                                         ││                                │
│                 ││                                         ││                                │
│                 ││                                         ││                                │
╰─────────────────╯╰─────────────────────────────────────────╯╰────────────────────────────────╯
 6 items · 6.2 MB · name                       j/k move · / search · r rename · d trash · ? help
                                                                                                
```

La columna izquierda es la carpeta padre, la central es la carpeta actual
—con el peso ya resuelto de `fotos/`, `src/` y `target/`, cada uno recorrido
de verdad—, y la derecha es la vista previa de lo que hay bajo el cursor.

## Instalación

Hace falta un compilador de Rust con edition 2024 (Rust 1.85 o superior):

```sh
cargo install --path .
```

Esto instala el binario `fm` (el paquete se llama `FileManager`, pero el
binario y la librería son `fm`). Se ha desarrollado y probado en macOS; el
código usa permisos y enlaces simbólicos de Unix, así que debería compilar
igual en Linux, pero no en Windows.

## Uso

```sh
fm                # abre la carpeta actual
fm ~/Descargas    # abre la carpeta indicada
fm --icons        # usa iconos de Nerd Font en vez de glifos unicode
fm --help         # imprime la ayuda y termina, sin entrar en la interfaz
```

Sin `--icons`, las carpetas se marcan con `▸` y los archivos no llevan
glifo: así se ve correcto en cualquier fuente, sin configuración previa. Con
`--icons` las carpetas y los tipos más comunes (Rust, TOML/YAML/JSON,
Markdown, imágenes, comprimidos) usan los glifos de Nerd Fonts, así que hace
falta tener una instalada y seleccionada en la terminal.

Tres variables de entorno gobiernan lo que depende de qué terminal estés
usando: `FM_TERMINAL` dice cómo abrir una pestaña nueva, `FM_CLAUDE` qué
comando arranca en ella y `FM_IMAGE_PROTOCOL` cómo dibujar una imagen.
`fm --help` las resume, y más abajo se explica qué resuelve cada una.

Dentro de la aplicación, `?` abre en cualquier momento la lista completa de
atajos: seis secciones con nombre —moverse, archivos, buscar, marcar, vista
y aplicación—, una acción por línea.

## La búsqueda y la regla del asterisco

Un único atajo, `/`, y lo que escribas después decide el alcance:

- **Sin `*`:** filtra la carpeta que se está mirando, al instante y en
  memoria. Es un filtro difuso (fuzzy), no una coincidencia de subcadena:
  `crg` encuentra `Cargo.toml`.
- **Con `*` al principio:** recorre el subárbol **entero** a partir de la
  carpeta actual, en segundo plano, y puntúa los resultados conforme van
  llegando. El recorrido del disco ocurre **una sola vez** por sesión de
  búsqueda — seguir escribiendo solo vuelve a puntuar en memoria lo que ya
  se recogió, así que afinar la búsqueda no relanza nada. Por encima de
  200 000 rutas el recorrido se corta y la cabecera de resultados lo avisa.

En cualquiera de los dos modos, `↓`/`↑` mueven la selección y `Enter` la
abre (en modo recursivo, entra en la carpeta que contiene el resultado
elegido, con el cursor ya puesto encima). `Esc` cancela y devuelve la
columna central exactamente a como estaba. Fuera del buscador, `n`/`N`
repiten la última búsqueda local aceptada sin volver a abrir la barra.

## La vista previa de imágenes

Poner el cursor sobre un PNG, un JPEG, un GIF, un WebP, un BMP o un SVG lo
enseña en la tercera columna, en el mismo sitio donde un archivo de texto
enseña sus primeras líneas. En una terminal que hable el protocolo gráfico
de Kitty —Ghostty lo habla— son píxeles de verdad; en las demás se dibuja
con medios bloques unicode (`▀`, un color arriba y otro abajo dentro de cada
celda), que es menos nítido pero no exige nada de la terminal. Cuál de los
dos se usa se decide una sola vez, preguntándoselo a la terminal al
arrancar, y `FM_IMAGE_PROTOCOL=halfblocks` fuerza el modo compatible para
cuando lo que la terminal contesta no se corresponde con lo que después
hace.

Un SVG se rasteriza antes de dibujarse: un vector no tiene resolución
propia, así que se le da una —512 píxeles de lado como mucho— y desde ahí se
escala al panel. Eso mismo es lo que hace que un SVG que se declara de
40000 unidades de ancho acabe ocupando lo que cualquier otro.

Hay dos topes deliberados. Un archivo de más de 32 MB no se decodifica y
sigue enseñando el panel de metadatos de siempre, porque leer doscientos
megabytes para llenar un recuadro de unas 40×20 celdas no es un intercambio
que nadie quiera hacer; y ninguna decodificación puede reservar más de
256 MiB, que es lo que impide que un PNG de un kilobyte anunciando un lienzo
de 40000×40000 se lleve por delante el hilo del bucle. Un archivo con
extensión de imagen y otra cosa dentro no cuenta como fallo: cae al mismo
panel de metadatos que cualquier binario.

Un SVG puede pedir con `<image href="…">` que se cargue otro archivo, y el
resolutor de usvg lo lee del disco sin preguntar a nadie. Aquí va
desactivado. La vista previa se dispara al mover el cursor, sobre un archivo
que nadie ha dicho que quiera abrir, y no puede convertirse en leer un
segundo archivo que el usuario nunca señaló; un SVG hostil habría leído lo
que hubiera querido. Las URL `data:` siguen funcionando, porque llevan sus
propios bytes y no tocan nada. Hay un test que lo fija.

## Crear archivos y carpetas

`a` abre un diálogo vacío que pregunta el nombre, y el nombre es lo que
decide qué se crea: `notas.md` crea el archivo, `docs/` —con la barra al
final— crea la carpeta, y `docs/notas.md` crea las carpetas que falten por
el camino y después el archivo. Nunca se sobrescribe nada: un nombre ya
ocupado es una colisión, no un destino, y el diálogo lo dice sin tocar lo
que había.

Dentro del diálogo, `Tab` cicla las extensiones más frecuentes (`md`, `txt`,
`rs`, `toml`, `json`, `yaml`, `sh`, `py`, `js`, `ts`, `html`, `css`) y deja
el cursor justo antes del punto, que es donde se sigue escribiendo el
nombre. Es elegir la extensión sin salir del diálogo, sin un segundo menú y
sin acordarse de cómo se escribía.

`A` es el mismo diálogo, pero titulado «New folder» y decidido de antemano:
lo que escribas será una carpeta, con barra final o sin ella. Sigue creando
los directorios intermedios, así que `docs/2026/enero` deja el árbol entero
hecho de una pulsación. Y `Tab` no hace nada aquí: ciclar extensiones tiene
sentido cuando se está nombrando un archivo, y ofrecer `.md` para una
carpeta no es lo que nadie pidió al pulsarlo.

## Copiar al portapapeles del sistema

`y` copia lo marcado —o lo que esté bajo el cursor si no hay marcas— al
portapapeles del sistema, **exactamente como un ⌘C de Finder**. Después,
⌘V pega el archivo donde quieras: como adjunto en el navegador, en Slack o
en un correo, o como archivo en el propio Finder. Vale para cualquier cosa,
un PDF, una imagen, un SVG o un `.txt`, porque lo que se copia es el archivo
y no su contenido. Las marcas no se limpian: copiar no consume nada, a
diferencia de cortar.

Debajo hay AppKit y no `osascript`, y esa fue una decisión medida: el
`set the clipboard to POSIX file …` de AppleScript no sabe llevar más de un
archivo —una lista sale como un tipo opaco que nadie sabe pegar—. Lo que se
escribe son los mismos tipos que deja Finder, que es lo que hace que el
pegado funcione en todas partes.

Un archivo que ya no esté en el disco se queda fuera y el aviso lo cuenta
(«2 copied to the clipboard, 1 no longer on disk»): el listado en pantalla
puede estar desactualizado, y poner en el portapapeles una ruta que no lleva
a ninguna parte falla más tarde y lejos de aquí.

## Una terminal en la carpeta que estás mirando (y Claude Code en ella)

`t` abre una pestaña de terminal en la carpeta de la columna central, y `C`
abre esa misma pestaña con **Claude Code** ya arrancando dentro. Con
Ghostty se hace por AppleScript, que es lo único que consigue una pestaña
**en la ventana que ya está abierta**: `open -a Ghostty <dir>` se limita a
traer la aplicación al frente, y `ghostty +new-window` contesta que no está
soportado en macOS. La ruta viaja como argumento del script y nunca dentro
de su texto, así que una carpeta cuyo nombre lleve comillas y un
`do shell script` incrustado es un dato, y un dato no se ejecuta.

iTerm2 y Terminal.app se reconocen por el mismo camino, leyendo
`TERM_PROGRAM`. Con Terminal.app sale una ventana y no una pestaña: sus
pestañas solo se alcanzan mandando pulsaciones por System Events, que exige
permiso de accesibilidad para algo que nadie ha pedido.

El comando de `C` **no reemplaza a la shell, se escribe en ella**. La
diferencia importa: arrancado como programa en lugar de la shell, `claude` no
heredaría el `PATH` de tu configuración —si el binario vive en
`~/.local/bin`, la pestaña se cerraría sin ejecutar nada— y al salir de la
sesión no quedaría una shell detrás. Escrito en la shell de siempre, la
pestaña sigue ahí cuando cierras Claude, en la carpeta correcta y lista para
seguir. `FM_CLAUDE` cambia ese comando: `claude --continue` para retomar la
última sesión, o cualquier otra cosa.

Para cualquier otra terminal —y para mandar sobre esa detección— está
`FM_TERMINAL`, que acepta el comando entero con `{}` en el sitio donde va la
carpeta y, si quieres que `C` también funcione, `{cmd}` donde va el comando:

```sh
FM_TERMINAL='wezterm start --cwd {}' fm                  # t sí, C abre la pestaña sin arrancar nada
FM_TERMINAL='wezterm start --cwd {} -- zsh -ic {cmd}' fm # las dos
```

No hay ninguna shell de por medio: el comando se parte por espacios y la
carpeta ocupa un único argumento —también escrita pegada, como `--cwd={}`—,
así que una ruta con espacios, comillas o `&` llega entera e inerte. Un
comando sin `{}` recibe la carpeta al final. Conviene poner `{cmd}` al final
de la plantilla: cuando se pulsa `t` no hay nada que ejecutar, y entonces la
palabra que lo llevaba desaparece entera —dejar un `""` suelto sería pedirle
al emulador que ejecute un programa sin nombre—, así que un `-e {cmd}` se
queda con el `-e` colgando. Si la plantilla no trae `{cmd}`, `C` abre la
pestaña igual y avisa de que el comando no llegó a ejecutarse: quedarse
callado dejaría esperando una sesión que nunca arrancó. Y si no se reconoce la
terminal, `fm` lo dice en un aviso que nombra `FM_TERMINAL` y sigue
funcionando: no poder abrir una pestaña es una molestia, nunca un motivo para
tumbar un gestor de archivos.

## Atajos de teclado

Los mismos que enseña `?` dentro de la aplicación —que, como toda la
interfaz, los lista en inglés— y en las mismas seis secciones (`^x` significa
Ctrl+x).

**MOVE — moverse**

| Tecla | Acción |
|---|---|
| `j` `k` `↑` `↓` | mover el cursor |
| `h` `l` `←` `→` | salir de la carpeta / entrar en ella |
| `enter` | abrir (entra si es carpeta, la abre con la app del sistema si es archivo) |
| `g` `G` | ir al principio / al final del listado |
| `^d` `^u` | media página abajo / arriba |
| `~` | ir al home |

**FILES — archivos**

| Tecla | Acción |
|---|---|
| `a` | crear un archivo o una carpeta (`Tab` cicla las extensiones) |
| `A` | crear una carpeta, con los directorios intermedios que falten |
| `r` | renombrar |
| `y` | copiar al portapapeles del sistema, para pegarlo con ⌘V donde sea |
| `x` | cortar (marca el origen; no toca el disco todavía) |
| `p` | pegar en la carpeta actual |
| `d` | mover a la Papelera |
| `D` | borrar **para siempre** |

**FIND — buscar**

| Tecla | Acción |
|---|---|
| `/` | filtrar la carpeta que se está mirando |
| `/*` | buscar en todo el subárbol (el `*` va al principio de lo que escribes) |
| `n` `N` | siguiente / anterior coincidencia de la última búsqueda local |

**SELECT — marcar**

| Tecla | Acción |
|---|---|
| `espacio` | marcar o desmarcar el elemento bajo el cursor |
| `^a` | marcar todo lo visible |
| `esc` | limpiar las marcas |

**VIEW — vista**

| Tecla | Acción |
|---|---|
| `.` | mostrar u ocultar los archivos ocultos |
| `s` | cambiar el criterio de orden, que la barra de estado nombra `name` → `size` → `date` → `kind` |
| `S` | invertir el orden actual |
| `R` | recargar la carpeta actual desde el disco |

**APP — aplicación**

| Tecla | Acción |
|---|---|
| `t` | abrir una pestaña de terminal en esta carpeta |
| `C` | abrir una pestaña de terminal con Claude Code en esta carpeta |
| `?` | abrir esta ayuda |
| `q` `^c` | salir; `q` responde también con una operación en curso |

Todo lo que toca el disco —crear un archivo, crear una carpeta, renombrar,
pegar, Papelera y borrado para siempre— pasa antes por un diálogo, y `Esc` lo
cierra sin ejecutar nada. Cuatro de esos diálogos dicen qué se va a hacer y
con qué elementos; los dos de crear piden el nombre, que es la única
información que falta. `y` no pasa por ninguno, y no es una excepción: copiar
al portapapeles deja el disco exactamente como estaba. El borrado para siempre es el único que no se confirma con una tecla:
hay que escribir el nombre exacto del elemento (o la palabra «delete» si son
varios), y el diálogo lista cada nombre con su peso antes de pedirlo.

## Limitaciones conocidas

**Una operación larga no se puede cancelar, pero de la aplicación siempre se
puede salir.** Mover un árbol grande entre volúmenes distintos, o un borrado
permanente de una carpeta enorme, muestra una barra de progreso
(`Modal::Progress`) que ninguna tecla interrumpe: a diferencia del cálculo de
pesos o de la búsqueda recursiva —que sí tienen un punto de cancelación
interno—, `fs::ops` no tiene ninguno. Cancelar de verdad queda fuera de esta
pasada de pulido a propósito: interrumpir a medias un borrado o una copia
entre discos puede dejar un árbol a medio escribir, que es un resultado peor
que esperar a que termine, y hacerlo bien exige un canal de cancelación por
lote, una semántica clara para lo que ya se alcanzó a hacer, y una tecla
nueva en el modal de progreso — el tamaño de una tarea propia, no el de un
retoque.

Lo que sí funciona con la barra puesta es **salir**: `q` y `^c` cierran la
aplicación en cualquier momento, y la propia barra de estado lo recuerda
(«working… · q quit (leaves the job half-done)») porque una operación
larga se parece demasiado a una aplicación colgada. Es la salida de
emergencia para cuando el hilo se atasca contra un volumen de red o un árbol
enorme; sin ella, la única forma de recuperar la terminal era matar el
proceso desde otra.

Ahora bien, **no es una cancelación ni una parada limpia**, y conviene saber
qué queda detrás antes de pulsarla. Salir mata el proceso en el acto, con el
hilo de la operación dentro: los elementos que ya se hubieran terminado están
terminados, pero el que estuviera en curso se queda a medio hacer. En un
movimiento entre volúmenes distintos —el único que copia byte a byte— eso
significa que en el destino queda un archivo truncado o una carpeta a medio
copiar, y encima sin el aviso que sí da un fallo normal: la limpieza que
borra esa copia a medias vive en el hilo, y el hilo ya no está. El original
no se toca —solo se borra cuando la copia ha terminado entera, así que no se
pierde nada—, pero los restos del destino hay que borrarlos a mano.

**Cuando el disco cambia bajo los pies.** Si la carpeta que se está mirando
desaparece —la borran desde otra terminal, se desmonta el volumen—, `fm` sube
sola al primer ancestro que siga existiendo y lo dice en la barra de estado,
en vez de quedarse en una columna vacía sin explicación. Y una carpeta que
existe pero no se deja leer (sin permiso de lectura) enseña un panel con el
motivo en la columna central, que es lo que la distingue de una carpeta
vacía de verdad.

**Las imágenes se decodifican en el hilo del bucle.** Entre el debounce de
80 ms —que impide decodificar nada mientras se mantiene `j` pulsado— y el
tope de 32 MB por archivo, navegar no se resiente; pero el peor caso medido
es de unos 187 ms sobre una foto de 24 megapíxeles, y durante esos 187 ms la
aplicación no atiende el teclado. Llevar la decodificación a un hilo
trabajador, con el mismo patrón de generación y cancelación que ya usa el
cálculo de pesos, es una tarea propia y no un retoque: por eso está anotada
y no hecha.

**El portapapeles es solo de macOS.** `y` habla con `NSPasteboard`, que es
AppKit; en cualquier otro sistema la tecla contesta que ahí no hay
portapapeles al que escribir y no hace nada más. El resto de `fm` compila
igual: las dependencias de AppKit están declaradas solo para macOS. Lo que
falta para Linux es una implementación con `wl-copy` o `xclip`, que además de
otra API es otro modelo —en X11 el portapapeles muere con el proceso que lo
llenó—, así que es una tarea propia y no un `#[cfg]` más.

**Los SVG se ven sin su texto.** `resvg` se compila aquí sin soporte de
texto, y a propósito: activarlo obliga a cargar las fuentes del sistema, y
ese coste lo pagaría cada arranque de `fm` a cambio de algo que solo aparece
en algunos SVG. Un `<text>` se rasteriza a nada; en un panel de unas 40×20
celdas tampoco se habría podido leer.

## Desarrollo

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

El núcleo (`fs/`, `app/`) no depende de la terminal y se testea sin abrir
ninguna; la interfaz se testea renderizando sobre el `TestBackend` de
ratatui y comprobando el búfer resultante.

**Todo el código está en inglés y la conversación en español.** En inglés va
todo lo que se escribe dentro de un archivo del repositorio: los
identificadores, los comentarios y doc-comments, los nombres de las
funciones de test, los mensajes de `assert!` y —como ya ocurría antes— los
literales que acaban en pantalla. En español se quedan la conversación, los
mensajes de commit y esta documentación, que se escribe para quien usa el
proyecto y no para quien lo compila. La regla vive en `CLAUDE.md`, que es lo
que se lee al empezar cada sesión.
