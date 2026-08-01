# `fm` por dentro

Este documento recoge, palabra por palabra, el detalle de funcionamiento que
antes vivía en el `README.md`. El README pasó a ser el escaparate del proyecto
—qué es, cómo se instala y qué teclas tiene, en inglés y para quien llega de
fuera—, y todo lo que explica **por qué** cada función se comporta como se
comporta se mudó aquí sin resumirse: es la única copia escrita de esas
decisiones, y un resumen la habría perdido.

Si lo que buscas es la arquitectura, el mapa de archivos, las trampas del
entorno o la cobertura de tests, eso está en
[`docs/context/README.md`](context/README.md). Aquí se explica el
comportamiento visible; allí, cómo está construido.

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

## Una terminal en la carpeta que estás mirando

`T` abre una terminal en la carpeta de la columna central y `C` la abre con
Claude Code corriendo dentro. Ninguna de las dos decide sola dónde: las dos
levantan el mismo cuadro de una tecla —`t` pestaña, `l` split a la derecha,
`j` split abajo— porque trabajar con Claude al lado del gestor es partir el
panel que ya está, no taparlo con una pestaña. Las direcciones son las de
`hjkl`, que es la gramática que la aplicación ya usa en todas partes.

Con Ghostty se hace por AppleScript, que es lo único que consigue una pestaña
**en la ventana que ya está abierta**: `open -a Ghostty <dir>` se limita a
traer la aplicación al frente, y `ghostty +new-window` contesta que no está
soportado en macOS. La ruta viaja como argumento del script y nunca dentro
de su texto, así que una carpeta cuyo nombre lleve comillas y un
`do shell script` incrustado es un dato, y un dato no se ejecuta.

Los splits son de Ghostty y de nadie más, y no por capricho: su diccionario
declara `split <terminal> direction right|down with configuration {…}`, y esa
receta está **medida contra un Ghostty en marcha**, abriendo paneles de verdad
y comprobando que el comando se ejecutaba dentro. iTerm2 anuncia `split
vertically` en el suyo, pero aquí no hay dónde comprobarlo, y este repositorio
ya aprendió por qué eso importa: `command:` parecía lo correcto leyendo el
diccionario y cerraba la pestaña sin ejecutar nada. Así que pedirle un split a
iTerm2, a Terminal.app o a un `FM_TERMINAL` abre una pestaña **y lo dice**.

Ahí está el motivo de que `Opened` sea un struct de dos campos en vez de un
enum: que el comando llegara y que se abriera donde se pidió son dos respuestas
independientes, y un `FM_TERMINAL` sin `{cmd}` al que se le pide un split falla
en las dos a la vez. Con un enum habría que callarse una de ellas.

Y de que haya cuatro constantes de script para los splits en lugar de una con
un hueco: `right` y `down` son palabras clave de AppleScript, no cadenas, y una
palabra clave no puede llegar como `item 3 of argv`. Que salgan de `Placement`
—un enum cerrado del programa, no algo leído del disco— es lo que hace que eso
no sea la concatenación que el resto del archivo evita.

iTerm2 y Terminal.app se reconocen por el mismo camino, leyendo
`TERM_PROGRAM`. Con Terminal.app sale una ventana y no una pestaña: sus
pestañas solo se alcanzan mandando pulsaciones por System Events, que exige
permiso de accesibilidad para algo que nadie ha pedido.

Para cualquier otra terminal —y para mandar sobre esa detección— está
`FM_TERMINAL`, que acepta el comando entero con `{}` en el sitio donde va la
carpeta:

```sh
FM_TERMINAL='wezterm start --cwd {}' fm
```

No hay ninguna shell de por medio: el comando se parte por espacios y la
carpeta ocupa un único argumento —también escrita pegada, como `--cwd={}`—,
así que una ruta con espacios, comillas o `&` llega entera e inerte. Un
comando sin `{}` recibe la carpeta al final. Y si no se reconoce la terminal,
`fm` lo dice en un aviso que nombra `FM_TERMINAL` y sigue funcionando: no
poder abrir una pestaña es una molestia, nunca un motivo para tumbar un gestor
de archivos.

## Un comando sin salir de la aplicación

`t` ya no abre nada: pide un comando y lo ejecuta en la carpeta de la columna
central. Es la tecla que más se usa y por eso es la minúscula; la pestaña de
terminal se mudó a `T`.

**Cumple la invariante, y merece la pena decir por qué.** «Nada toca el disco
sin un diálogo aceptado» sigue en pie: un `rm -rf` escrito ahí llega a
`Command::spawn` desde `App::confirm`, igual que un borrado permanente, y solo
tras un `Enter` sobre el modal. Lo que cambia es que aquí el texto del diálogo
**es** la acción — no hay resumen que leer, porque lo que se lee es el comando
tal cual se va a ejecutar.

Corre con `$SHELL -lc`. `-l` y no `-i` porque una shell interactiva lee el
`.zshrc`, que es donde la gente imprime banners, y esos banners aparecerían en
el informe como si los hubiera escrito el comando.

Lo que `-l` trae **y lo que no**, medido con `env -i` y no desde una shell que
ya lo tenía todo heredado —el primer intento se midió así y dio un falso
positivo—:

```
env -i HOME=$HOME /bin/zsh -lc 'command -v claude'   → no lo encuentra
env -i HOME=$HOME /bin/zsh -ic 'command -v claude'   → ~/.local/bin/claude
```

O sea: `-l` trae `/etc/paths` y `.zprofile` —Homebrew, cargo, el sistema—, que
es exactamente lo que le falta a un `fm` abierto desde el escritorio con el
`PATH` pelado de una aplicación con ventana. Lo que no trae es lo que añade una
línea del `.zshrc`: un `mise activate`, un `nvm`. Así que una herramienta que
llegue por ahí no está, igual que no están los alias ni las funciones, y sin
terminal interactiva tampoco funcionan `vim` ni `top`. Para todo eso están `T`
y `C`, que abren una shell de verdad.

**Se cancela con `Esc`, y no hay tope de tiempo.** Un tope fijo tendría que
acertar con un número que mata builds legítimos; no tenerlo y no poder cancelar
dejaría la aplicación colgada de un `sleep 1000`. Mientras corre hay un spinner
—no una barra de progreso: una shell no dice cuánto le queda— y el hijo se
guarda tras un `Mutex` para que la tecla pueda alcanzarlo. Por eso el hilo que
espera hace `try_wait` en bucle en vez de `wait`: un `wait` se queda con el hijo
hasta que termine solo, que es justo lo contrario de lo que se quiere.

Lo que `Esc` mata es la shell, no a sus nietos: un `npm install` que ya había
lanzado su propio árbol puede dejar procesos vivos. Matar el grupo entero pide
`libc::kill(-pgid)` y un bloque `unsafe`, y este repositorio no tiene ninguno.
Queda escrito aquí y en el README, que es lo contrario de que se descubra por
sorpresa.

La salida se recoge por dos tuberías y se muestra stdout primero y stderr
detrás, sin entrelazar: hacerlo de verdad pide un pty o duplicar un descriptor,
y concatenar ` 2>&1` al comando cambiaría lo que se escribió (`a && b 2>&1` solo
redirige `b`). Se recorta por líneas y por ancho de línea, y cuando recorta lo
dice: una salida cortada en silencio se lee igual que una completa. Un comando
que termina bien y no escribe nada no abre ningún cuadro —abrir uno vacío
después de un `chmod +x` es ruido—, pero la carpeta se relee igual, porque el
comando ha podido cambiarla.

## Los diálogos, y por qué son la razón de ser de la aplicación

Las cinco operaciones que tocan el disco —crear, renombrar, pegar, Papelera
y borrado para siempre— pasan antes por un diálogo, y `Esc` lo cierra sin
ejecutar nada. Cuatro de esos diálogos dicen qué se va a hacer y con qué
elementos; el de crear pide el nombre, que es la única información que
falta. El borrado para siempre es el único que no se confirma con una tecla:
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

**Los SVG se ven sin su texto.** `resvg` se compila aquí sin soporte de
texto, y a propósito: activarlo obliga a cargar las fuentes del sistema, y
ese coste lo pagaría cada arranque de `fm` a cambio de algo que solo aparece
en algunos SVG. Un `<text>` se rasteriza a nada; en un panel de unas 40×20
celdas tampoco se habría podido leer.

**Sin auto-refresco.** Los cambios hechos desde fuera de la aplicación
requieren `R`.

**Sin copiar.** Crear ya está (`a`, que hace archivos y carpetas); copiar
sigue fuera. Con la infraestructura de modales y de cortar/pegar ya hecha, es
barato de añadir: `c` que llene el portapapeles sin marcar el origen para
borrarlo, y el `p` de siempre.
