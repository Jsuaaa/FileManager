# fm — gestor de archivos para terminal

`fm` es un gestor de archivos que se maneja entero desde el teclado, con
tres columnas al estilo Miller (padre · carpeta actual · vista previa) como
`ranger`, `nnn` o `lf`. Navegas, buscas, marcas, renombras, mueves y borras
sin soltar el teclado y sin salir de la terminal.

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

Dentro de la aplicación, `?` abre en cualquier momento la lista completa de
atajos.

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

## Atajos de teclado

Los mismos que enseña `?` dentro de la aplicación —que, como toda la
interfaz, los lista en inglés— y agrupados igual (`^x` significa Ctrl+x).

**Navegar**

| Tecla | Acción |
|---|---|
| `j` `k` `↑` `↓` | mover el cursor |
| `h` `l` `←` `→` | salir de la carpeta / entrar en ella |
| `enter` | abrir (entra si es carpeta, la abre con la app del sistema si es archivo) |
| `g` `G` | ir al principio / al final del listado |
| `^d` `^u` | media página abajo / arriba |
| `~` | ir al home |

**Vista**

| Tecla | Acción |
|---|---|
| `.` | mostrar u ocultar los archivos ocultos |
| `s` | cambiar el criterio de orden, que la barra de estado nombra `name` → `size` → `date` → `kind` |
| `S` | invertir el orden actual |
| `R` | recargar la carpeta actual desde el disco |
| `?` | abrir la ayuda |

**Buscar**

| Tecla | Acción |
|---|---|
| `/` | buscar (`*` al principio = recursiva) |
| `n` `N` | siguiente / anterior coincidencia de la última búsqueda local |

**Marcar**

| Tecla | Acción |
|---|---|
| `espacio` | marcar o desmarcar el elemento bajo el cursor |
| `^a` | marcar todo lo visible |
| `esc` | limpiar las marcas |

**Operar**

| Tecla | Acción |
|---|---|
| `r` | renombrar |
| `x` | cortar (marca el origen; no toca el disco todavía) |
| `p` | pegar en la carpeta actual |
| `d` | mover a la Papelera |
| `D` | borrado **permanente** |

**Salir**

| Tecla | Acción |
|---|---|
| `q` | salir, también con una operación en curso |
| `^c` | salir desde cualquier modo |

Las cuatro operaciones que tocan el disco —renombrar, pegar, Papelera y
borrado permanente— siempre pasan antes por un diálogo de confirmación que
dice qué se va a hacer y con qué elementos, y `Esc` lo cierra sin ejecutar
nada. El borrado permanente es el único que no se confirma con una tecla:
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

## Desarrollo

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

El núcleo (`fs/`, `app/`) no depende de la terminal y se testea sin abrir
ninguna; la interfaz se testea renderizando sobre el `TestBackend` de
ratatui y comprobando el búfer resultante.

La interfaz está **en inglés** y el código se comenta **en español**: los
literales que acaban en pantalla van en inglés, y los comentarios y
doc-comments —incluidos los mensajes de `assert!` de los tests, que son
diagnóstico para quien programa— siguen en español.
