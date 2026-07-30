# Diseño: `fm` — gestor de archivos para terminal

**Fecha:** 2026-07-29
**Estado:** aprobado
**Repositorio:** `/Volumes/T9/projects/FileManager` (cargo nuevo, edition 2024, sin dependencias)

## 1. Objetivo

Un gestor de archivos que se maneja entero desde el teclado dentro de la terminal, con la
estética de lazygit. Su rasgo diferencial frente a `ranger`, `nnn` o `lf` es que **muestra el
peso real en disco de cada carpeta**, no solo el de los archivos, calculado en segundo plano
sin bloquear la navegación.

Casos de uso que debe resolver bien:

- Navegar el disco externo T9 y el disco interno con la misma agilidad que en Finder.
- Ver de un vistazo qué carpeta está ocupando espacio y ordenar por peso.
- Renombrar, mover y borrar sin salir de la aplicación, siempre con confirmación.
- Encontrar un archivo rápido, tanto dentro de la carpeta actual como en todo el subárbol.

## 2. Alcance

### Dentro de la versión 1

Navegación con teclado, listado de tres columnas, peso recursivo de carpetas, vista previa,
búsqueda local y recursiva, selección múltiple, renombrar, mover (cortar/pegar), envío a la
Papelera, borrado permanente, ordenación, archivos ocultos, ayuda en pantalla.

### Fuera de la versión 1

Copiar archivos, crear carpetas o archivos nuevos, deshacer, resaltado de sintaxis en la vista
previa, fichero de configuración, auto-refresco ante cambios externos, papelera propia,
marcadores o favoritos, pestañas, integración con git.

Copiar (`c` + `p`) y crear carpeta (`a`) son extensiones baratas una vez existan la
infraestructura de modales y el mecanismo de cortar/pegar; quedan fuera por disciplina de
alcance, no por dificultad.

## 3. Decisiones tomadas

| Decisión | Elección | Motivo |
|---|---|---|
| Disposición | Tres columnas Miller: padre │ actual │ vista previa | Patrón de ranger/yazi; ves el contexto de origen y el contenido del destino antes de entrar |
| Peso de carpetas | Cálculo en segundo plano con caché y progreso parcial | Única opción que permite ordenar por peso sin congelar la interfaz en un disco externo |
| Borrado | Papelera de macOS por defecto; permanente como atajo aparte reforzado | Red de seguridad recuperable desde Finder |
| Búsqueda | Un único buscador; el prefijo `*` la vuelve recursiva | Un solo atajo que escala mentalmente, en vez de dos modos separados |
| Mover | Cortar (`x`) → navegar → pegar (`p`) | La aplicación ya es un navegador; llegar al destino es más rápido que escribir su ruta |
| Nombre del binario | `fm` (el paquete sigue siendo `FileManager`) | Ergonomía al invocarlo |
| Iconos | Glifos unicode por defecto; nerd fonts con `--icons` | Se ve correcto en cualquier fuente sin configuración previa |

## 4. Stack

**Rust + ratatui + crossterm.** Se descartaron dos alternativas: Go con gocui (lo que usa
lazygit) obligaría a tirar el proyecto existente y ofrece mucho menos control de layout;
tokio es innecesario porque la carga pesada es E/S de disco bloqueante, que un pool de hilos
normales resuelve con la mitad de complejidad.

### Dependencias

| Crate | Uso |
|---|---|
| `ratatui` | Widgets, layout, tema |
| `crossterm` | Backend de terminal, eventos de teclado |
| `crossbeam-channel` | Canal unificado de eventos entre hilos |
| `ignore` | Recorrido paralelo de directorios (pesos y búsqueda recursiva) |
| `nucleo-matcher` | Coincidencia y puntuación fuzzy |
| `trash` | Envío a la Papelera de macOS vía `NSFileManager` |
| `open` | Abrir un archivo con la aplicación por defecto |
| `anyhow` | Errores en la capa de aplicación |
| `thiserror` | Tipo de error de las operaciones de archivo |
| `unicode-width` | Truncado correcto de nombres con CJK o emoji |
| `dirs` | Localizar el directorio home |
| `tempfile` (dev) | Árboles de prueba en los tests |

El formateo de tamaños (`4.2 MB`, `1.1 GB`) se implementa a mano: son unas quince líneas y
permite controlar el estilo exacto. Las versiones se fijan con `cargo add` al implementar.

## 5. Arquitectura

El núcleo de sistema de archivos no depende de la interfaz, de modo que se puede testear
entero sin abrir una terminal. La interfaz se testea renderizando al `TestBackend` de ratatui
y afirmando sobre el buffer resultante.

```
src/
  main.rs          arranque, guard de terminal, panic hook, parseo de argumentos
  app.rs           estado global, traducción de eventos a acciones
  event.rs         canal unificado: teclado, redimensionado, mensajes de workers, tick
  fs/
    entry.rs       Entry y EntryKind
    listing.rs     lectura de directorio, ordenación, filtro de ocultos
    sizer.rs       servicio de pesos: cola, hilos, caché, generación, cancelación
    search.rs      filtro fuzzy local y recorrido recursivo
    ops.rs         renombrar, mover, papelera, borrado permanente
    format.rs      formateo de tamaños, fechas y permisos
  ui/
    theme.rs       paleta, símbolos, colores por magnitud de tamaño
    panes.rs       las tres columnas
    preview.rs     vista previa
    modal.rs       diálogos de confirmación, entrada de texto y ayuda
    statusbar.rs   barra inferior y toasts
```

Cada módulo tiene una responsabilidad única y una superficie pública pequeña. `ui/` consume
`fs/` pero nunca al revés.

### Estado

```rust
struct App {
    cwd: PathBuf,
    entries: Vec<Entry>,        // directorio actual, ya ordenado y filtrado
    cursor: usize,
    offset: usize,              // scroll de la columna central
    parent: ParentPane,         // listado del padre e índice del cwd dentro de él
    preview: Preview,
    marks: HashSet<PathBuf>,    // se vacía al cambiar de directorio
    clipboard: Option<Cut>,     // elementos cortados pendientes de pegar
    mode: Mode,
    sizes: SizeService,
    sort: SortKey,
    reverse: bool,
    show_hidden: bool,
    toast: Option<Toast>,
}

enum Mode {
    Normal,
    Search { query: String, results: SearchResults },
    Modal(Modal),
}

enum Modal {
    Confirm { title: String, body: Vec<String>, action: PendingAction, severity: Severity },
    Input { title: String, buffer: String, cursor: usize, action: PendingAction },
    TypeToConfirm { expected: String, buffer: String, action: PendingAction },
    Help,
    Progress { label: String, done: u64, total: u64 },
}

struct Cut { items: Vec<PathBuf>, origin: PathBuf }
```

La selección múltiple **se vacía al cambiar de directorio**: marcar en una carpeta y operar en
otra sería sorprendente, y el caso de mover entre carpetas ya lo cubre el portapapeles de
cortar/pegar, que sí sobrevive a la navegación por diseño.

### Bucle de eventos

Un hilo lee eventos de crossterm y los reenvía a un `crossbeam_channel` único; los workers
escriben en ese mismo canal. El bucle principal hace un `recv()` bloqueante, drena lo pendiente
con `try_recv()` para agrupar ráfagas, y renderiza una sola vez por lote. Un hilo de tick emite
cada 120 ms para animar los spinners; el render se omite si nada está sucio y no hay spinner
activo.

```rust
enum AppEvent {
    Key(KeyEvent),
    Resize(u16, u16),
    Size { path: PathBuf, state: SizeState },
    SearchBatch { paths: Vec<PathBuf>, done: bool },
    OpProgress { done: u64, total: u64 },
    OpDone { outcomes: Vec<OpOutcome> },
    Tick,
}
```

## 6. Servicio de pesos

Es la pieza no trivial del proyecto. Requisitos: nunca bloquear el teclado, cachear, cancelar
el trabajo obsoleto y mostrar progreso mientras calcula.

```rust
enum SizeState {
    Pending,
    Computing(u64),                      // progreso parcial en vivo
    Done { bytes: u64, approx: bool },   // approx = hubo subdirectorios ilegibles
    Partial(u64),                        // cancelado a mitad; se muestra como "> 890 MB"
    Failed,
}

struct SizeService { /* handle sobre el pool y la caché */ }

impl SizeService {
    fn new(threads: usize, tx: Sender<AppEvent>) -> Self;
    fn request(&self, paths: &[PathBuf]);  // encola solo lo visible
    fn bump_generation(&self);             // invalida el trabajo en vuelo al cambiar de cwd
    fn get(&self, path: &Path) -> SizeState;
    fn invalidate(&self, path: &Path);     // el path y todos sus ancestros
}
```

Comportamiento:

- Pool de cuatro hilos como máximo. Más hilos sobre un disco externo degradan el rendimiento
  por contención de E/S aleatoria.
- **Solo se encolan las carpetas visibles** en el viewport más un pequeño margen. Entrar en un
  directorio con quinientas subcarpetas no lanza quinientos escaneos; se encolan al hacer
  scroll.
- **Progreso parcial**: cada worker reporta su acumulado cada 100 ms, de modo que la interfaz
  muestra `⠙ 340 MB` creciendo hasta el total.
- **Cancelación por generación**: un `AtomicU64` se incrementa al cambiar de directorio; los
  workers comparan la generación de su trabajo con la actual cada 512 entradas y abortan si es
  obsoleta. Lo acumulado se guarda como `Partial` y se muestra `> 890 MB` si se vuelve a esa
  carpeta, donde el cálculo se reanuda desde cero.
- **Caché** `Arc<Mutex<HashMap<PathBuf, CacheEntry>>>` con el `mtime` del directorio; si el
  `mtime` cambió al releer, la entrada se invalida. Tras cualquier operación propia se
  invalidan los ancestros de los paths afectados.
- **No sigue enlaces simbólicos**, para evitar ciclos infinitos; el tamaño mostrado es el del
  propio enlace y se marca con `→`.
- Los subdirectorios sin permiso de lectura se omiten y el total se marca con `~` para indicar
  que es aproximado, en vez de reportar una cifra falsa como exacta.
- El tamaño es lógico (`metadata.len()` agregado), no bloques en disco. Coincide con lo que
  muestra Finder.
- El walker de `ignore` se configura con **todos sus filtros desactivados** (`git_ignore`,
  `git_exclude`, `hidden`, `parents`, `ignore`). Es un detalle fácil de pasar por alto y que
  arruinaría la función: el valor de esta aplicación está justamente en ver lo que pesan
  `target/` y `node_modules/`, que son lo primero que un `.gitignore` excluiría.

### Ordenar por peso mientras se calcula

Ordenar por peso con cálculos en vuelo tiene una trampa: la lista se reordena sola cada vez
que llega un resultado y el cursor acabaría saltando de un elemento a otro mientras lo miras.

- Los tamaños todavía desconocidos (`Pending`, `Computing`, `Failed`) se ordenan al final,
  entre ellos por nombre.
- **El cursor se ancla al path, no al índice**: tras cada reordenación se reubica sobre el
  mismo elemento que estaba señalando. La lista se reorganiza bajo el cursor, no al revés.

## 7. Búsqueda

Un único atajo, `/`, con la regla del asterisco:

| Consulta | Comportamiento |
|---|---|
| `carg` | Filtro fuzzy sobre `entries` de la carpeta actual, en memoria, instantáneo |
| `*carg` | Recorrido paralelo de todo el subárbol desde `cwd`, resultados en streaming |

- El filtro local reordena la lista por puntuación y deja el cursor en la mejor coincidencia.
  `Enter` acepta y cierra manteniendo el cursor; `Esc` cancela y restaura el listado original.
- Al aceptar con `Enter`, la consulta queda memorizada y `n` / `N` saltan a la siguiente y
  anterior coincidencia sin reabrir el buscador. La consulta se olvida al cambiar de directorio.
- En modo recursivo el subárbol se recorre **una sola vez** por sesión de búsqueda: seguir
  escribiendo refiltra en memoria lo ya recogido, sin volver a tocar el disco (modelo fzf).
- Los resultados llegan por lotes; la cabecera muestra el conteo y un spinner mientras el
  recorrido sigue vivo.
- `Enter` sobre un resultado navega a su carpeta contenedora con el cursor puesto encima.
- Límite de 200 000 rutas recogidas; al alcanzarlo el recorrido se detiene y se avisa en la
  cabecera del buscador.
- El recorrido respeta el estado del toggle de ocultos y siempre omite el contenido de `.git`.
  **No respeta `.gitignore`**: esto es un gestor de archivos, no una herramienta de código, y
  un archivo que existe en disco debe poder encontrarse.
- `Esc` cancela el recorrido en vuelo.

## 8. Operaciones de archivo

Todas pasan por un modal centrado, sin excepción. Operan sobre la selección múltiple si hay
elementos marcados y, si no, sobre el elemento bajo el cursor.

```rust
#[derive(thiserror::Error, Debug)]
enum OpError {
    AlreadyExists(PathBuf),
    IntoOwnDescendant,     // mover una carpeta dentro de sí misma
    PermissionDenied(PathBuf),
    NotFound(PathBuf),
    Io(#[from] std::io::Error),
}

fn rename(from: &Path, to: &Path) -> Result<(), OpError>;
fn move_items(items: &[PathBuf], dest: &Path, progress: impl Fn(u64, u64)) -> Vec<OpOutcome>;
fn trash(items: &[PathBuf]) -> Vec<OpOutcome>;
fn delete_permanent(items: &[PathBuf]) -> Vec<OpOutcome>;
```

### Renombrar (`r`)

Modal de entrada precargado con el nombre actual y el cursor colocado justo antes de la
extensión. Rechaza nombres vacíos, que contengan `/`, o que ya existan en el directorio.

**Caso borde de macOS:** los volúmenes APFS y exFAT son insensibles a mayúsculas, así que
renombrar `Foo` a `foo` puede resultar en un no-op silencioso. Se detecta comparando en
minúsculas y, cuando solo cambia la capitalización, se hace el rename en dos pasos a través
de un nombre temporal.

### Mover (`x` → navegar → `p`)

`x` marca los elementos como cortados y lo indica en la barra de estado. Se navega al destino
y `p` los mueve, previo modal que muestra origen, destino y conteo.

**Movimientos entre discos:** `fs::rename` falla con `EXDEV` entre sistemas de archivos
distintos, que es exactamente el caso T9 → disco interno. Hay fallback automático a copia
recursiva seguida de borrado del origen, con modal de progreso. La copia preserva `mtime` y
permisos donde el sistema de archivos destino lo soporte. El origen solo se borra si la copia
terminó completa y sin errores.

Se rechaza mover una carpeta dentro de sí misma o de uno de sus descendientes, mover al mismo
directorio en el que ya está, y sobrescribir un nombre existente en destino.

### Papelera (`d`)

Envío a la Papelera de macOS vía `NSFileManager`, que resuelve correctamente el caso del disco
externo colocando los elementos en el `.Trashes` del propio volumen sin cruzar discos. Modal
de confirmación con nombre y peso.

### Borrado permanente (`D`)

Modal reforzado en rojo. Exige **escribir el nombre exacto** del elemento para confirmar; si
son varios, escribir `borrar`.

### Fallos parciales

Las operaciones en lote devuelven un `OpOutcome` por elemento. El resumen aparece como toast
(«3 movidos, 1 falló») y, si hubo errores, un modal desplazable con el detalle por elemento.

## 9. Interfaz

### Disposición

Tres columnas horizontales al 20 % / 45 % / 35 % del ancho, más una barra inferior de dos
líneas (atajos y toast). La columna central siempre tiene el foco: se distingue con el color
de acento en su borde mientras las laterales se atenúan.

```
╭ ~/projects ────╮╭ FileManager ───────────╮╭ Cargo.toml ───╮
│  Documents     ││ ▸ .git          4.2 MB ││ [package]     │
│  Downloads     ││ ▸ src            12 KB ││ name = "fm"   │
│ ❯FileManager   ││ ▸ target      ⠙ 890 MB ││ version="0.1" │
│  Music         ││ ▸ node_modules ⠹ ...   ││ edition="2024"│
│  Pictures      ││   Cargo.toml      82 B ││               │
╰────────────────╯╰────────────────────────╯╰───────────────╯
 5 items · 1.1 GB    j/k · / buscar · r renombrar · d borrar
```

### Tema

Bordes redondeados y fondo transparente, heredando el de la terminal. Acento cian. Carpetas en
azul brillante y negrita, ejecutables en verde, enlaces simbólicos en cian cursiva, archivos
normales en el color por defecto, tamaños en gris tenue.

**Los tamaños se colorean por magnitud** (gris bajo 100 MB, amarillo sobre 1 GB, rojo sobre
10 GB), de modo que las carpetas pesadas saltan a la vista sin necesidad de ordenar.

La fila del cursor lleva fondo de acento con texto oscuro, como lazygit. Los elementos marcados
llevan el prefijo `●` en amarillo y fondo tenue.

El título de la columna central muestra la ruta abreviada con `~`, truncada por la izquierda
con `…` cuando no cabe.

### Vista previa

Se calcula de forma perezosa y **con un debounce de 80 ms**, para no leer archivos mientras el
cursor vuela con `j` mantenido.

- Directorio → listado de sus hijos con el mismo formato de la columna central.
- Texto → primeras líneas que quepan. La detección lee los primeros 8 KB y decide binario si
  hay bytes nulos o el contenido contiene bytes UTF-8 **inválidos**. Es imprescindible
  distinguir «inválido» de «cortado»: el corte de 8 KB cae en cualquier sitio, incluso en
  mitad de un carácter multibyte, y una secuencia truncada al final del buffer sigue siendo
  texto. `Utf8Error::error_len()` devuelve `None` exactamente en ese caso. Sin esta
  distinción, cualquier archivo con acentos se muestra como binario según su longitud.
- Binario → panel de metadatos: tipo por extensión, tamaño, fecha y permisos.
- Archivo vacío → `(vacío)`.
- Sin permiso de lectura → mensaje explicativo, no un error críptico.

### Barra de estado

Izquierda: `12 elementos · 1.1 GB · 3 marcados`, más el modo de ordenación activo. Derecha:
atajos contextuales según el modo. Segunda línea reservada a toasts, que desaparecen a los
cuatro segundos.

### Modales

Centrados sobre un widget `Clear`, con borde redondeado y color de título según severidad:
cian para entrada de texto, amarillo para confirmación, rojo para borrado permanente. `Esc`
siempre cancela y `Enter` siempre confirma la acción por defecto.

`?` abre un modal de ayuda casi a pantalla completa con todos los atajos agrupados por
categoría.

## 10. Atajos

```
Navegar    j k ↑↓   mover        h l ←→  salir/entrar      Enter  abrir
           g G      inicio/fin   ^d ^u   media página      ~      ir a home
Vista      .        ocultos      s       ordenar           S      invertir
           R        recargar     ?       ayuda             q      salir
Buscar     /        buscar (* = recursivo)                 n N    siguiente/anterior
Marcar     Espacio  marcar       ^a      marcar todo       Esc    limpiar
Operar     r        renombrar    x       cortar            p      pegar aquí
           d        a la Papelera        D                 borrado permanente
```

`l` o `Enter` sobre un archivo lo abre con la aplicación por defecto de macOS. El ciclo de
ordenación de `s` es nombre → peso → fecha → tipo. Las carpetas siempre se listan antes que los
archivos, en cualquier ordenación.

Los archivos `._*` (sidecars de metadatos de macOS en volúmenes exFAT como el T9) y `.DS_Store`
se tratan como ocultos.

## 11. Errores

- Toda operación devuelve `Result`. Los fallos aparecen como toast rojo en la barra de estado
  y, en operaciones por lotes, como modal desplazable con el detalle.
- **Panic hook** que restaura la terminal (sale del modo raw y de la pantalla alternativa) pase
  lo que pase. Sin esto, un panic deja la shell del usuario inutilizable.
- El guard de terminal restaura también en su `Drop`, cubriendo las salidas normales y los
  early return por error.
- Directorios ilegibles durante la navegación muestran un panel con el motivo, no un panic.
- Un `cwd` que deja de existir mientras la aplicación corre provoca un ascenso automático al
  primer ancestro que sí exista.

## 12. Pruebas

El núcleo se testea sin terminal, con `tempfile` para construir árboles de prueba:

- `listing`: orden por cada clave, carpetas antes que archivos, filtro de ocultos incluyendo
  `._*` y `.DS_Store`.
- `sizer`: total correcto sobre un árbol conocido, no seguimiento de enlaces simbólicos,
  marcado `approx` ante un directorio sin permisos, invalidación de ancestros.
- `search`: parseo del prefijo `*`, ranking del matcher fuzzy, respeto del límite de rutas.
- `ops`: colisión de nombres al renombrar, cambio de solo capitalización, rechazo de mover una
  carpeta dentro de sí misma, copia recursiva del fallback entre discos, borrado permanente.
- `format`: unidades y redondeo de tamaños.

La interfaz se testea con el `TestBackend` de ratatui: se renderiza un estado fijo a un buffer
y se afirma sobre su contenido, lo que detecta regresiones de layout y de truncado de nombres
largos o con caracteres anchos.

## 13. Hitos de implementación

| # | Hito | Verificable por |
|---|---|---|
| 0 | Andamiaje: guard de terminal, panic hook, bucle de eventos, `q` sale | Arranca y sale dejando la terminal intacta |
| 1 | Núcleo de listado: `Entry`, `read_dir`, ordenación, ocultos | Tests unitarios con tempfile |
| 2 | Tres columnas y navegación `h j k l g G ^d ^u ~` | Tests de TestBackend + uso manual |
| 3 | Tema lazygit, barra de estado, modal de ayuda | Inspección visual |
| 4 | Servicio de pesos: caché, hilos, generación, progreso parcial | Tests del cálculo y la invalidación |
| 5 | Pesos en la interfaz: spinner, color por magnitud, orden por peso | Uso manual sobre el T9 |
| 6 | Vista previa con debounce | Tests + uso manual |
| 7 | Búsqueda local y recursiva con `*` | Tests del parseo y el ranking |
| 8 | Selección múltiple e infraestructura de modales | Tests de TestBackend |
| 9 | Operaciones: renombrar, cortar/pegar, papelera, permanente | Tests de casos borde |
| 10 | Pulido: toasts, informe de errores en lote, `--icons`, README | Revisión final |

## 14. Riesgos conocidos

- **exFAT en el T9**: sin permisos Unix reales ni soporte pleno de enlaces simbólicos. Los
  permisos se muestran igualmente pero pueden ser poco informativos en ese volumen.
- **Renombrado insensible a mayúsculas** en APFS y exFAT: mitigado con el rename en dos pasos.
- **Escaneos enormes** en `/` o `~/Library`: mitigado por el encolado limitado al viewport y la
  cancelación por generación.
- **Directorios con más de cien mil entradas**: `read_dir` y la ordenación se resuelven en
  milisegundos, y ratatui solo renderiza la ventana visible, pero conviene medirlo en el hito 2.
- **Papelera en volumen externo**: `trash` delega en `NSFileManager`, que crea `.Trashes` en el
  propio volumen; conviene verificarlo explícitamente sobre el T9 en el hito 9.
