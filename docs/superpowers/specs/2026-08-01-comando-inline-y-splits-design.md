# Comando inline y splits de terminal

Fecha: 2026-08-01 · Rama: `feature/comando-inline-y-splits` · Base: `main`

## Qué se pide

Dos cosas, en el orden en que las pidió quien usa el programa:

1. **`t` deja de abrir una pestaña.** Pasa a abrir un diálogo donde se escribe un
   comando, que se ejecuta en la carpeta de la columna central y devuelve su
   salida dentro de `fm`, sin abrir nada fuera. La pestaña de terminal se muda a
   **`T`**.
2. **`T` y `C` preguntan dónde.** Además de una pestaña nueva, pueden abrirse
   como un **split** de la pestaña actual —que es como se trabaja de verdad con
   Claude Code al lado del gestor—, y la elección se hace en el momento.

## Decisiones

### El diálogo de elección, y no cuatro teclas más

`T` y `C` abren un cuadro que se resuelve con una sola tecla: `t` pestaña, `l`
split a la derecha, `j` split abajo, `esc` cancela. Las teclas de dirección son
las de la navegación del propio programa —`l` es «a la derecha» y `j` es «abajo»
en todas las demás pantallas—, así que no hay una segunda gramática que
recordar.

Lo descartado y por qué: una tecla dedicada por destino gasta cuatro del mapa
(`T`, `V`, `C` y una cuarta que ya no existe sin recurrir a modificadores) y
obliga a memorizarlas; una variable de entorno tipo `FM_SPLIT` no deja escoger
en el momento, que es justo lo que se pidió. La pulsación de más es el precio, y
es el mismo que ya paga cualquier otra acción del programa: aquí todo pasa por
un modal.

### El comando corre en un hilo y se cancela con `Esc`

Un comando puede tardar lo que quiera —un build, un `npm install`— así que no
hay tope de tiempo: mientras corre se ve un cuadro «Running…» con el spinner, y
`Esc` mata el proceso. Un tope fijo tendría que acertar con un número que mata
builds legítimos; no tenerlo y no poder cancelar dejaría a `fm` colgado de un
`sleep 1000`.

**Lo que `Esc` mata es el hijo directo, que es la shell.** Un comando que ya
había delegado en otros procesos —`npm install` lanzando su propio árbol— puede
dejar nietos vivos. Matar el grupo entero pide `libc::kill(-pgid)` y un bloque
`unsafe`, y este repositorio no tiene ninguno; queda escrito aquí y en el
README, que es lo contrario de que se descubra por sorpresa.

### La invariante se cumple, y hay que decir por qué

«Nada toca el disco sin un diálogo aceptado» sigue en pie: `rm -rf` escrito en
el diálogo de `t` llega a `Command::spawn` desde `App::confirm`, exactamente
igual que un borrado permanente, y sólo tras un `Enter` sobre el modal. La
diferencia es que aquí el texto del diálogo **es** la acción: no hay resumen que
leer porque lo que se lee es el comando tal cual se va a ejecutar.

### `$SHELL -lc`, no `sh -c`

El comando se ejecuta con la shell de quien usa el programa y como shell de
**login**. `-l` y no `-i`: en zsh, `-l` lee `.zprofile`/`.zlogin` —de donde sale
el grueso del `PATH`— y no `.zshrc`, que es el de las interactivas y el que
suele imprimir banners que ensuciarían la salida. Sin `SHELL`, se cae a
`/bin/sh -lc`.

**Corregido después de escribir esto, y merece quedar escrito porque el error
era mío.** El borrador decía que `-l` era lo que encontraba `claude` en
`~/.local/bin`. Es falso, y la medición que lo «confirmaba» estaba contaminada:
se hizo desde una shell que ya traía ese `PATH` heredado. Con el entorno limpio:

```
env -i HOME=$HOME /bin/zsh -lc 'command -v claude'   → no lo encuentra
env -i HOME=$HOME /bin/zsh -ic 'command -v claude'   → ~/.local/bin/claude
```

Ese directorio lo pone un `mise activate` de `.zshrc`, que sólo leen las
interactivas. `-l` sigue siendo la elección correcta —trae `/etc/paths` y
`.zprofile`, que es lo que le falta a un `fm` lanzado desde el escritorio— pero
el porqué es ese y no el otro, y el límite hay que decirlo: una herramienta que
llega al `PATH` por una línea del `.zshrc` no está ahí. Para eso están `T` y
`C`, que abren una shell interactiva de verdad.

Consecuencia que hay que documentar: **no hay alias ni funciones de `.zshrc`**, y
**no hay terminal interactiva**, así que un `vim` o un `top` no funcionan ahí. Es
justo para eso para lo que existen `T` y `C`.

### La salida: stdout y detrás stderr

Se capturan por dos tuberías distintas y se muestran una detrás de otra, no
entrelazadas en el orden real en que se escribieron. Entrelazarlas de verdad
pide un pty o duplicar un descriptor, que es `unsafe` o una dependencia nueva;
concatenar ` 2>&1` al comando de quien escribe cambia lo que escribió (`a && b
2>&1` sólo redirige `b`). Con una sola de las dos —que es el caso corriente— no
se nota nada.

### Los splits sólo donde están verificados

Ghostty tiene `split` en su diccionario y la receta está probada en vivo (ver
abajo). iTerm2 anuncia `split vertically` en el suyo, pero no hay dónde
comprobarlo en esta máquina, y este repositorio no da por buena una receta de
AppleScript sin haberla visto funcionar: fue midiendo, y no leyendo, como se
descubrió que `command:` no servía.

Así que pedir un split con cualquier launcher que no sea Ghostty **abre una
pestaña y lo dice** en un toast. Es la misma forma de no callarse que ya tiene
`FM_TERMINAL` sin `{cmd}`, y deja el hueco listo para iTerm2 el día que alguien
pueda verificarlo.

### `Opened` pasa a ser un struct de dos respuestas

Hoy es un enum con dos casos, y con los splits hay dos cosas independientes que
pueden salir a medias: que el comando llegara y que se abriera donde se pidió.
Un `FM_TERMINAL` sin `{cmd}` al que además se le pide un split falla en las dos,
y un enum obligaría a callarse una.

```rust
pub struct Opened {
    /// El comando viajó con la pestaña (o no había ninguno que perder).
    pub ran_command: bool,
    /// Se abrió donde se pidió. `false` es un split que salió pestaña.
    pub as_placed: bool,
}
```

## Diseño

### `src/terminal.rs` — dónde se abre

```rust
pub enum Placement { Tab, SplitRight, SplitDown }

pub fn command_for(launcher: &Launcher, dir: &Path, run: Option<&str>, at: Placement)
    -> (String, Vec<String>);
pub fn outcome_for(launcher: &Launcher, run: Option<&str>, at: Placement) -> Opened;
pub fn run_here(dir: &Path, run: Option<&str>, at: Placement) -> Result<Opened, String>;
```

Cuatro constantes nuevas de AppleScript para Ghostty (derecha y abajo, con y sin
comando), siguiendo la regla que ya rige el archivo: un script por caso, legible
entero, con la carpeta y el comando viajando por `argv` y nunca concatenados. La
dirección **sí** va escrita en el texto del script, y por eso hay cuatro: `right`
y `down` son palabras clave de AppleScript, no cadenas, y no pueden llegar como
argumento. Que sean palabras de un enum cerrado del programa —y no algo leído
del disco— es lo que hace que eso no sea una inyección.

`open_here(dir)` se queda como está y delega en `run_here(dir, None,
Placement::Tab)`.

### `src/command.rs` — el módulo nuevo

```rust
/// Lo que dejó un comando al terminar.
pub struct Output {
    pub lines: Vec<String>,
    pub status: Finish,   // Ok(code) | Killed | Cancelled
    pub truncated: bool,
}

/// Lanza el comando y devuelve el hijo con sus dos tuberías ya tomadas.
pub fn spawn(dir: &Path, command: &str) -> Result<Child, String>;

/// La shell y sus argumentos: `$SHELL -lc` o `/bin/sh -lc`.
pub fn shell() -> (String, Vec<&'static str>);

/// Junta lo que escribieron las dos tuberías, con los topes de `config`.
pub fn collect(child: &mut Child, ...) -> Output;
```

Topes en `config.rs`: `COMMAND_OUTPUT_MAX_LINES` (la salida entera de un
`find /` no cabe en un modal ni hace falta) y `COMMAND_LINE_MAX_CHARS` (una
línea de un megabyte sin saltos rompe el ancho del cuadro). Ambos se dicen en el
cuadro cuando recortan: una salida cortada en silencio se lee como una salida
completa.

### Estado (`src/app/state.rs`)

```rust
PendingAction::RunCommand(PathBuf)                              // el diálogo de `t`
PendingAction::OpenTerminal { dir: PathBuf, command: Option<String> }  // el de `T` y `C`

Modal::Choice { title, options: Vec<(char, String)>, picked: Option<char>, action }
Modal::Running { command: String, frames: usize }
```

`picked` es lo que permite que la elección viaje a `App::confirm` por el mismo
canal que ya usa el texto de un `Input`: `on_key_modal` escribe la tecla y
devuelve `Response::Confirm`, y `confirm` la lee como si fuera lo tecleado. Sin
esto habría que ensanchar la firma de la única puerta que da al disco, que es lo
último que conviene tocar.

`frames` se incrementa en `on_event(Tick)` —igual que hace el toast con el
suyo— para que el spinner se anime sin que `render_modal` necesite recibir nada
más que el modal.

### Flujo

```
t → Modal::Input("Run command", RunCommand(cwd))
      └ Enter → confirm() → spawn_command()
                              ├ Modal::Running{…}   ← Esc: kill()
                              └ AppEvent::CommandDone → Modal::Report | toast
                                    └ al cerrar: reload() (el comando pudo
                                      cambiar la carpeta)

T → Modal::Choice("Open terminal here", OpenTerminal{cwd, None})
C → Modal::Choice("Claude Code here",   OpenTerminal{cwd, Some(claude)})
      └ t|l|j → confirm() → terminal::run_here(dir, cmd, placement)
```

Un comando que termina bien y no escribió nada no abre cuadro: un toast «Done»
y a seguir. Abrir un modal vacío después de un `chmod +x` es ruido.

### Interfaz (`src/ui/modal.rs`)

Dos variantes nuevas que dibujar y el cuadro de `?` con una fila más en «APP»:

```
t      run command
T      terminal here
C      Claude Code here
?      this help
q  ^c  quit
```

**Aviso medido, no supuesto:** el cuadro de atajos ocupa hoy veinte líneas
lógicas y en una terminal de 90×25 caben veintiuna. Esta fila es la última que
cabe. La tarea que la añada tiene que ejecutar el test que mide fila a fila en
90×25 y comprobar con sus ojos que «q ^c quit» sigue dentro del cuadro.

## Recetas verificadas en vivo (2026-08-01, esta máquina)

Split de Ghostty, probado abriendo uno de verdad y comprobando que el comando se
ejecutó dentro:

```applescript
set s to split (focused terminal of selected tab of front window) ¬
    direction right ¬
    with configuration {initial working directory:(item 1 of argv), ¬
                        initial input:((item 2 of argv) & return)}
```

Sobre `$SHELL -lc`, ver la corrección de más arriba: lo que trae `-l` es el
`PATH` de `/etc/paths` y `.zprofile`, no el que `.zshrc` completa.

## Riesgos y límites que se documentan

| Límite | Por qué se acepta |
|---|---|
| `Esc` mata la shell, no a sus nietos | Matar el grupo pide `unsafe`; el repositorio no tiene ninguno |
| Sin alias ni comandos interactivos | `-lc` no es una shell interactiva; para eso están `T` y `C` |
| stdout y stderr no entrelazados | Entrelazar de verdad pide un pty o `unsafe` |
| Splits sólo en Ghostty | Es donde se ha podido verificar la receta |
| El cuadro de `?` queda sin margen | Medido: veintiuna líneas de veintiuna |

## Cobertura

- `tests/command.rs`: la shell elegida; que la salida se captura; que stderr
  llega; que el estado distingue éxito de fracaso; que los topes recortan y lo
  dicen; que matar al hijo se reporta como cancelado.
- `tests/terminal.rs`: los veintidós tests actuales con la firma nueva, más que
  cada dirección produce su script, que la carpeta hostil sigue sin colarse en
  el AppleScript de un split, y que pedir un split a quien no sabe hacerlos abre
  pestaña y lo reporta.
- `tests/operations.rs`: que `t` abre diálogo y no ejecuta nada; que `Esc` lo
  cierra sin ejecutar; que un comando de verdad (`echo`) devuelve su salida al
  Report; que `T` y `C` abren el cuadro de elección sin abrir nada; que una
  tecla que no está entre las opciones no lo cierra.
- `tests/ui_modal.rs`: que las dos variantes nuevas se dibujan; que las teclas
  nuevas están en el cuadro de `?`; que ninguna fila se sale en 90×25.
