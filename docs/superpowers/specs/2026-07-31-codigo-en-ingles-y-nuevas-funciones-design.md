# Diseño: código en inglés, ayuda legible y tres funciones nuevas

**Fecha:** 2026-07-31 · **Rama:** `feature/codigo-en-ingles-y-nuevas-funciones`

Cuatro encargos en una sola pasada:

1. Todo el código pasa a inglés: identificadores, comentarios, doc-comments,
   nombres de test y mensajes de `assert!`.
2. Esa regla queda escrita donde se lea sola en cada sesión.
3. El cuadro de atajos (`?`) se rediseña para que se entienda de un vistazo.
4. Tres funciones nuevas: crear archivos, abrir una pestaña de terminal en la
   carpeta que se está mirando, y previsualizar imágenes y SVG.

---

## 1. El código, en inglés

Hoy el proyecto tiene la interfaz en inglés y el código comentado en español.
La regla se invierte: **todo el código en inglés, la conversación en español**.

**Entra:** identificadores (funciones, tipos, variables, campos), comentarios,
doc-comments, nombres de las funciones de test, mensajes de `assert!` y los
nombres de los archivos de `tests/`.

**No entra:** `README.md` ni `docs/context/README.md`. Son documentación del
proyecto para quien lo usa, no código, y su idioma es el del usuario. Sí se
actualizan las citas literales que hagan del código.

Los identificadores que cruzan de módulo son solo siete, y se fijan aquí para
que varios traductores trabajando a la vez coincidan:

| Ahora | En inglés | Dónde se usa |
|---|---|---|
| `text::motivo_de` | `text::reason_for` | `app/navigation.rs` |
| `text::nombre_de` | `text::name_of` | `app/{mod,navigation,operations}.rs` |
| `text::cursor_antes_de_la_extension` | `text::cursor_before_extension` | `app/operations.rs` |
| `editing::insertar` | `editing::insert` | `app/keys.rs` |
| `editing::borrar_atras` | `editing::delete_back` | `app/keys.rs` |
| `editing::mover_izquierda` | `editing::move_left` | `app/keys.rs` |
| `editing::mover_derecha` | `editing::move_right` | `app/keys.rs` |

Todo lo demás es privado a su archivo y lo nombra quien lo traduce.

Los archivos de test se renombran con `git mv`: `busqueda.rs` → `search.rs`,
`navegacion.rs` → `navigation.rs`, `operaciones.rs` → `operations.rs`. Los tres
`ui_*.rs` ya están en inglés.

**Regla de oro del refactor:** ni un literal de texto cambia y ni un test
cambia de significado. Traducir es renombrar y reescribir prosa, no tocar
comportamiento. Los comentarios se traducen **enteros**: son el porqué de cada
decisión y son lo más valioso del repositorio; resumirlos es perderlos.

## 2. Dónde vive la regla

`CLAUDE.md` en la raíz del proyecto, que es lo que Claude Code carga en cada
sesión sin que nadie tenga que acordarse. Dice, en una línea: los prompts van
en español, el código va en inglés — todo, sin excepción.

## 3. El cuadro de atajos

Hoy es una tabla de tres pares tecla-acción por fila comprimida en 66 columnas.
Cuando una fila no cabe, `Wrap` la parte por la mitad y la alineación —lo único
que le daba estructura— desaparece: en la captura del usuario, «go home» acaba
en la línea de abajo y «leave/enter» queda suelto sin dueño.

Se rediseña con estas reglas:

- **Una acción por línea.** Nunca tres.
- **Dos columnas de secciones** lado a lado, para que quepa de alto.
- **Secciones con nombre** (`MOVE`, `FIND`, `VIEW`, `FILES`, `SELECT`, `APP`),
  resaltadas, para poder buscar con la vista en vez de leerlo todo.
- **La tecla, en color de acento**; la acción, en texto normal.
- **Verbos, no jerga.** «out / into» en vez de «leave/enter»; «delete forever»
  en vez de «permanent deletion»; «filter this folder» y «search subtree» en
  vez de «search (* at the start = recursive)», que obligaba a descifrar una
  regla para entender un atajo.
- **Ninguna línea pasa del interior del cuadro**, para que `Wrap` no entre
  nunca en acción.

Boceto (ancho del cuadro 72, interior 68, la fila más larga 64):

```
╭ Shortcuts ────────────────────────────────────────────────────────╮
│                                                                    │
│  MOVE                          FILES                               │
│  j  k        down / up         a         new file                  │
│  h  l        out / into        r         rename                    │
│  enter       open              x         cut                       │
│  g  G        first / last      p         paste here                │
│  ^d ^u       half page         d         move to Trash             │
│  ~           home folder       D         delete forever            │
│                                                                    │
│  FIND                          SELECT                              │
│  /           filter here       space     select / deselect         │
│  /*          search subtree    ^a        select all                │
│  n  N        next / previous   esc       clear selection           │
│                                                                    │
│  VIEW                          APP                                 │
│  .           hidden files      t         terminal here             │
│  s  S        sort / reverse    ?         this help                 │
│  R           reload            q  ^c     quit                      │
│                                                                    │
╰────────────────────────────────────────────────────────────────────╯
```

`Modal::Help` no cambia de forma (sigue sin estado); lo que cambia es cómo se
dibuja: en vez de un `&str` con columnas alineadas a mano, una tabla de datos
(`&[(&str, &str)]` por sección) que el renderizador convierte en `Line`s con
estilo. Que la alineación la calcule el código y no los espacios de un literal
es lo que impide que se vuelva a torcer.

## 4. Tres funciones nuevas

### 4.1 Crear archivos y carpetas — `a`

`a` abre un `Modal::Input` titulado «New file» con el buffer vacío. Al
confirmar:

- `notas.md` → crea el archivo.
- `docs/` → crea la carpeta (la barra final es lo que lo decide).
- `docs/notas.md` → crea las carpetas intermedias que falten y luego el archivo.

**Elegir la extensión:** `Tab` dentro del diálogo cicla por una lista de
extensiones frecuentes (`md`, `txt`, `rs`, `toml`, `json`, `yaml`, `sh`, `py`,
`js`, `ts`, `html`, `css`). Si el nombre ya termina en una de ellas, pasa a la
siguiente; si no, añade la primera. El cursor queda antes del punto, igual que
al renombrar, que es donde se sigue escribiendo. Es «escoger la extensión» sin
salir del diálogo ni memorizar nada.

La creación pasa por la misma puerta que las otras cuatro operaciones:
`PendingAction::Create` → `App::confirm` → `fs::ops::create`. La invariante de
que nada toca el disco sin un diálogo aceptado se mantiene intacta.

`fs::ops::create` rechaza el nombre vacío, el nombre inválido (`/`, `\0`, `.`,
`..`) y el destino ya existente, con los mismos `OpError` que ya hay. Tras
crear, el listado se relee y el cursor se posa sobre lo nuevo.

### 4.2 Una pestaña de terminal aquí — `t`

`t` abre una pestaña nueva de la terminal en `app.cwd` — la carpeta de la
columna central, la que se está mirando.

Con Ghostty en macOS se hace por AppleScript, que es lo único que abre una
**pestaña** en la ventana que ya existe (probado: `open -a Ghostty <dir>` solo
trae la aplicación al frente, y `ghostty +new-window` no está soportado en
macOS):

```applescript
on run argv
  tell application "Ghostty"
    activate
    new tab in (front window) with configuration {initial working directory:(item 1 of argv)}
  end tell
end run
```

La ruta viaja **como argumento** (`item 1 of argv`), no interpolada en el
script: una carpeta llamada `a" & (do shell script "…") & "b` no puede ejecutar
nada. Si no hay ventana abierta, se cae a `new window with configuration {…}`.

Se reconocen tres terminales, por `TERM_PROGRAM`: `ghostty`, `iTerm.app` y
`Apple_Terminal`. Para cualquier otra, y para quien quiera mandar sobre la
detección, la variable de entorno **`FM_TERMINAL`** acepta un comando con `{}`
en el sitio de la carpeta (`FM_TERMINAL='wezterm start --cwd {}'`). Se ejecuta
con la ruta como argumento posicional, nunca concatenada.

Vive en `src/terminal.rs`, fuera de `fs/` porque no es sistema de archivos. La
elección del lanzador y la construcción del comando son funciones puras y se
testean; lo único que no se testea es el `spawn`, detrás del flag
`App::spawn_terminal`, apagado en los tests por el mismo motivo que
`open_files`: una suite no abre ventanas en el escritorio de quien la ejecuta.

### 4.3 Vista previa de imágenes y SVG

Al poner el cursor sobre una imagen, la tercera columna la muestra.

- **Formatos:** PNG, JPEG, GIF, WebP, BMP (crate `image`) y SVG (crate `resvg`,
  rasterizado a mapa de bits).
- **Cómo se dibuja:** crate `ratatui-image`. En Ghostty usa el protocolo gráfico
  de Kitty —píxeles de verdad— y cae a medios bloques unicode (`▀`, color
  arriba y abajo por celda) en terminales que no lo soportan. El protocolo se
  detecta una vez al arrancar (`Picker::from_query_stdio`) y se guarda en `App`;
  en los tests se fuerzan los medios bloques, que sí se ven en el `TestBackend`.
  `FM_IMAGE_PROTOCOL=halfblocks` fuerza el modo compatible.
- **Cuándo:** por la extensión del archivo, y solo si pesa menos de
  `PREVIEW_IMAGE_MAX_BYTES` (32 MB). Por encima se enseña el panel de metadatos
  de siempre: decodificar 200 MB para un recuadro de 40×20 celdas no compensa.
- **Dónde encaja:** una variante `Preview::Image` más, calculada en el mismo
  sitio y con el mismo debounce de 80 ms que el resto. Rasterizar necesita saber
  el tamaño en celdas del panel, que hoy no se conoce al calcular: `ui::render`
  lo anota en `App::preview_cells` al dibujar, igual que ya hace con `viewport`.

**Limitación aceptada:** la decodificación ocurre en el hilo del bucle. Con el
debounce y el tope de 32 MB no se nota al navegar, pero un JPEG de 20 MP puede
costar ~100 ms. Moverlo a un hilo trabajador —con el mismo patrón de generación
y cancelación que el sizer— es una tarea propia, no un retoque; queda anotada.

**Limitación aceptada:** `resvg` se compila sin soporte de texto, para no
arrastrar la carga de fuentes del sistema. Un SVG con `<text>` se ve sin ese
texto; a 40×20 celdas tampoco se leería.

## 5. Cómo se ejecuta

Cuatro olas. Las tareas de una misma ola tocan archivos disjuntos y corren en
paralelo con un agente cada una.

| Ola | Qué | Paralelo |
|---|---|---|
| **A** | Traducir el código a inglés, repartido por archivos | Sí, 6 agentes |
| **B** | Andamiaje: dependencias, constantes, campos de `App` y firmas nuevas con `todo!()` | No, el orquestador |
| **C** | Rellenar: ayuda, crear archivos + terminal, imágenes | Sí, 3 agentes |
| **D** | End-to-end, documentación y cierre | No |

La ola B existe por lo aprendido en la construcción original del proyecto: si
el andamiaje —tipos, campos y firmas— está puesto antes, el proyecto compila
desde el minuto cero y cada agente de la ola C solo rellena cuerpos dentro de
sus propios archivos, sin tocar los de nadie.
