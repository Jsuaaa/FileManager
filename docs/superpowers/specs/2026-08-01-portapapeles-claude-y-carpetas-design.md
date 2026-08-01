# Portapapeles del sistema, Claude Code en una pestaña y carpetas de un tirón

**Fecha:** 2026-08-01 · **Rama:** `feature/portapapeles-claude-y-carpetas` · **Base:** `main` (`07fed3c`)

Tres funciones nuevas, cada una con su tecla, y ninguna cambia lo que ya hay:

| Tecla | Qué hace |
|---|---|
| `y` | Copia al portapapeles del sistema lo marcado —o lo que hay bajo el cursor—, igual que un ⌘C de Finder |
| `C` | Abre una pestaña de terminal en la carpeta actual y arranca Claude Code en ella |
| `A` | Pide un nombre y crea una carpeta |

---

## 1. Por qué estas tres

**`y`.** Un gestor de archivos que no sabe poner un archivo en el portapapeles obliga a
abrir Finder para algo que ya está en pantalla y bajo el cursor. El caso concreto que lo
motivó: coger un PDF, una imagen o un SVG y pegarlo en el navegador —un chat, un formulario,
un correo— sin salir de la terminal.

**`C`.** `t` ya abre una pestaña de terminal en la carpeta que se está mirando; abrirla
para escribir siempre el mismo comando es un paso de más que se repite muchas veces al día.

**`A`.** `a` crea carpetas si el nombre acaba en `/`, pero hay que acordarse de la barra.
Una tecla que solo hace carpetas quita esa regla de la cabeza de quien la usa y hereda
gratis lo mejor de `ops::create`: `docs/2026/enero` se crea entero de una pulsación.

## 2. Decisiones de diseño y lo que las respalda

Las cuatro recetas de este documento están **verificadas en vivo** antes de escribirlas, no
deducidas de la documentación. Es la misma disciplina que trajo el AppleScript de Ghostty:
las trampas de esta capa no se ven leyendo.

### 2.1 El portapapeles se escribe con `NSPasteboard`, no con `osascript`

Se probaron tres vías. La que gana no es la más obvia:

| Vía | Multi-archivo | Testeable | Veredicto |
|---|---|---|---|
| `osascript` + `set the clipboard to POSIX file` | **No**: una lista de furls sale como un tipo opaco `dyn.…` que nadie entiende | No | Descartada |
| `osascript -l JavaScript` + `writeObjects` | Sí | No | Descartada: el puente ObjC de JXA convierte `clearContents()` en una propiedad y falla con `is not a function` |
| `NSPasteboard` nativo (`objc2`) | Sí | **Sí** | **Elegida** |

Lo verificado de la vía elegida:

- Deja **exactamente los mismos tipos que un ⌘C de Finder**: `public.file-url`,
  `NSFilenamesPboardType`, `Apple URL pasteboard type` y los `dyn.…` derivados. Es lo que
  hace que pegue en Chrome, en Slack, en Mail y en el propio Finder.
- **Sobrevive a la muerte del proceso**: el escritor terminó y otro proceso leyó las dos
  rutas correctas de `NSFilenamesPboardType`. No son promesas perezosas.
- **No necesita un solo bloque `unsafe`**: `generalPasteboard`, `clearContents`,
  `fileURLWithPath` y `writeObjects` están todas marcadas como seguras en `objc2` 0.6.

Y la razón que decide, porque es la que el repositorio ya paga cara en otros sitios: los
tests pueden escribir en un `NSPasteboard::pasteboardWithUniqueName()` y leerlo de vuelta.
Se verifica el efecto real —los tipos, las rutas, el orden, cuántas hay— **sin tocar el
portapapeles de quien ejecuta la suite**. Con `osascript` no habría más cobertura que
construir una cadena y confiar; este repositorio ya tiene escrito lo que piensa de los tests
que no miran nada.

### 2.2 El módulo se llama `pasteboard`, no `clipboard`

`App::clipboard` ya existe y es otra cosa: el cortar/pegar interno de `fm`, lo que llena `x`
y vacía `p`, que nunca sale de la aplicación. Un `clipboard.rs` al lado obligaría a
preguntar cuál de los dos es cada vez. `pasteboard` es como llama macOS al del sistema y la
ambigüedad desaparece sin renombrar nada.

Cuelga de la raíz y no de `fs/` por el mismo motivo que `terminal.rs`: no es una operación
de sistema de archivos, es cómo se le pide algo al sistema operativo. Lee las rutas, no las
modifica.

### 2.3 Ghostty ejecuta el comando con `initial input`

Ghostty trae diccionario AppleScript propio (`Ghostty.sdef`), y su `surface configuration`
admite `initial working directory`, `command`, `initial input` y `wait after command`. Se
probaron las dos que podían servir:

- **`command:`** funciona (el marcador apareció en disco), pero lanza el programa **en lugar
  de** la shell: hay que decirle a mano cuál usar para que herede el `PATH` de login, y al
  salir de Claude Code no queda una shell viva sino una pestaña que se cierra sola. La
  primera prueba, con `command:"claude"` a secas, cerró la pestaña sin ejecutar nada: el
  `PATH` de Ghostty no incluye `~/.local/bin`, que es donde vive el binario en esta máquina.
- **`initial input:`** también ejecuta —el marcador apareció igual—, y lo hace **dentro de la
  shell de siempre**: hereda su `PATH`, su prompt y su configuración, y al salir de Claude
  Code la pestaña sigue ahí, en la carpeta correcta, lista para seguir trabajando. Es lo que
  alguien espera de «ábreme una terminal con Claude».

Gana `initial input`. El salto de línea que dispara la ejecución lo pone el script
(`& return`), no el argumento: el comando sigue siendo dato.

### 2.4 La carpeta viaja por `argv`; el comando, no

La invariante de `terminal.rs` no se toca: la ruta entra como `item 1 of argv` y nunca se
concatena dentro del script, que es lo que impide que una carpeta llamada
`a" & (do shell script "rm -rf ~") & "b` ejecute nada.

El comando es distinto y conviene decir por qué: es una constante del programa o el valor de
`FM_CLAUDE`, es decir algo que escribe quien usa `fm`, no algo que se encuentra en el disco.
En iTerm2 y en Terminal.app acaba concatenado en la línea que se le escribe a la shell,
porque ahí no hay otra forma de decir «ejecuta esto»; en Ghostty va también por `argv`. Que
un usuario pueda ejecutar comandos en su propia terminal a través de una variable de entorno
suya no es una escalada de nada: `FM_TERMINAL` ya funciona así.

### 2.5 `A` reutiliza `ops::create` sin tocarlo

`ops::create(dir, name)` ya distingue archivo de carpeta por la barra final y crea los
directorios intermedios que falten. `A` no necesita una función nueva en `fs/`: necesita un
diálogo que sepa que lo que va a crear es una carpeta. Eso es una variante más de
`PendingAction` y una barra añadida al confirmar.

Separar `CreateDir` de `Create` en vez de meter un booleano dentro tiene una consecuencia
concreta que se quiere: el `Tab` que cicla extensiones sigue atado a `Create` y no aparece en
el diálogo de carpeta, donde ofrecer `.md` no tendría sentido.

## 3. Qué se construye

### 3.1 `src/pasteboard.rs` (nuevo)

```rust
/// Copies these paths to the system pasteboard, exactly as Finder's ⌘C does.
/// Returns how many made it. Paths that no longer exist are left out.
pub fn copy_files(paths: &[PathBuf]) -> Result<usize, String>
```

Detrás, una función que toma el `NSPasteboard` como parámetro para que los tests puedan
darle uno con nombre único. Fuera de macOS, `copy_files` devuelve `Err` con un mensaje que
lo dice; las dependencias van bajo `[target.'cfg(target_os = "macos")'.dependencies]` y el
crate sigue compilando en cualquier otro sitio.

Reglas:

- Una ruta que ya no existe no se copia. El listado puede estar desactualizado, y pegar un
  archivo fantasma es peor que un aviso.
- Si no queda ninguna, es un error y se dice en un toast.
- Las carpetas se copian igual que los archivos: Finder también las copia.

Tests (sobre `pasteboardWithUniqueName`, sin tocar el portapapeles real): un archivo; varios,
en orden; una carpeta; una ruta con espacios y comillas; una ruta inexistente que se
descarta; todas inexistentes, que es error; y que los tipos escritos incluyen
`public.file-url` y `NSFilenamesPboardType`, que son los que hacen que pegue en otras
aplicaciones.

### 3.2 `src/terminal.rs` (ampliado)

```rust
pub fn command_for(launcher: &Launcher, dir: &Path, run: Option<&str>) -> (String, Vec<String>)
pub fn open_here(dir: &Path) -> Result<(), String>                  // = run_here(dir, None)
pub fn run_here(dir: &Path, run: Option<&str>) -> Result<(), String>
```

Un script por emulador y por caso, sin inventar variantes: los tres que ya hay se quedan
como están para `run = None`, y hay tres nuevos para `run = Some(cmd)`.

- **Ghostty:** `new tab … with configuration {initial working directory:(item 1 of argv), initial input:((item 2 of argv) & return)}`.
- **iTerm2:** el `write text` que ya hace `cd`, más `& "; " & (item 2 of argv)`.
- **Terminal.app:** el `do script` que ya hace `cd`, más lo mismo.
- **`FM_TERMINAL`:** gana un segundo marcador opcional, `{cmd}`. Si está, recibe el comando;
  si no está y había comando que ejecutar, la pestaña se abre igual en la carpeta y el toast
  dice que el comando no se ejecutó y por qué. Callarse dejaría a alguien esperando una
  sesión de Claude que nunca arrancó.

`FM_CLAUDE` sustituye el comando; por defecto es `claude`, que vive en `config.rs` como
`CLAUDE_COMMAND`.

### 3.3 `src/app/` — las tres teclas

- **`y`** → `pasteboard::copy_files(&self.targets())`. Usa `targets()` como `x`, `d` y `D`,
  o sea las marcas si las hay y si no lo que está bajo el cursor. **No** limpia las marcas:
  copiar no consume nada, a diferencia de cortar. Éxito y fracaso se cuentan en un toast.
- **`C`** → `terminal::run_here(&self.cwd, Some(&claude_command()))`, bajo el mismo flag
  `self.spawn_terminal` que apaga `t` en los tests. Una suite no abre pestañas en el
  escritorio de quien la ejecuta.
- **`A`** → `ask_create_dir()`, que abre `Modal::Input` titulado «New folder» con
  `PendingAction::CreateDir(cwd)`. Al confirmar, `create_now` recibe el nombre con la barra
  final asegurada.

Ninguna de las tres rompe la invariante: `y` y `C` no tocan el disco, y `A` pasa por
`App::confirm` como las cinco operaciones que ya había.

### 3.4 El cuadro de atajos

`FILES` pasa a ocho filas y `APP` a cuatro:

```
MOVE                        FILES
j  k      down / up         a         new file
h  l      out / into        A         new folder
enter     open              r         rename
g  G      first / last      y         copy to clipboard
^d ^u     half page         x         cut
~         home folder       p         paste here
                            d         move to Trash
                            D         delete forever

FIND                        SELECT
…                           …

VIEW                        APP
.         hidden files      t         terminal here
s  S      sort / reverse    C         Claude Code here
R         reload            ?         this help
                            q  ^c     quit
```

`copy to clipboard` mide 17 columnas y `HELP_ACTION_WIDTH` son 18: cabe sin tocar anchos. El
test que mide fila a fila que ninguna se sale del cuadro sigue siendo el que lo garantiza.

## 4. Qué NO se hace

- **No se copia el contenido ni la ruta como texto.** Se decidió que `y` haga una sola cosa
  —poner el archivo, como Finder— en lugar de adivinar si quien pega quería el archivo, su
  texto o su ruta. Añadir una representación más es barato el día que se eche de menos.
- **No se copia desde la búsqueda.** `y` vive en el mapa de teclas de la vista normal; en
  modo búsqueda las teclas son otras. Es coherente con `x`, `d` y `D`, que tampoco están.
- **No se toca `fs/ops.rs`.** `create` ya hace todo lo que `A` necesita.
- **No hay portapapeles en Linux.** El módulo compila y devuelve un error explicativo.

## 5. Reparto del trabajo

Seis tareas en cuatro olas, con la misma receta que funcionó en la rama anterior: el
andamiaje primero y por separado —es el único trozo que toca archivos de todos—, y después
agentes que no comparten ni un archivo.

| Ola | Tareas | Paralelo | Qué |
|---|---|---|---|
| A | 1 | no | Andamiaje: dependencias, `CLAUDE_COMMAND`, `PendingAction::CreateDir`, `pasteboard.rs` y `terminal::run_here` con `todo!()` |
| B | 2, 3 | sí | `pasteboard.rs` + sus tests · `terminal.rs` + sus tests |
| C | 4, 5 | sí | Las tres teclas en `app/` · el cuadro de atajos en `ui/` |
| D | 6 | no | `--help`, documentación, end-to-end real y cierre |

Cada agente de las olas B y C trabaja en su propio worktree: los archivos son disjuntos,
pero todos compilan el crate entero y nadie debe tropezar con el archivo a medio escribir de
otro.

## 6. Verificación

Además de `cargo test` y `cargo clippy --all-targets -- -D warnings` en verde, el cierre
exige ejercitar el binario de release de verdad:

- copiar un PNG con `y` y comprobar desde otro proceso que el portapapeles lleva su ruta;
- copiar tres archivos marcados y comprobar que están los tres y en orden;
- pulsar `C` y comprobar que la pestaña nueva está en la carpeta correcta y con Claude Code
  corriendo;
- crear `docs/2026/enero` con `A` de una sola pulsación;
- abrir la ayuda y comprobar que ninguna fila se parte a los anchos habituales.
