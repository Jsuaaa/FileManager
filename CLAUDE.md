# fm

Gestor de archivos para terminal en Rust: tres columnas al estilo Miller,
manejado entero desde el teclado, con el peso recursivo real de cada carpeta
calculado en segundo plano.

## Idioma: conversación en español, código en inglés

**Hablamos en español. El código se escribe en inglés. Siempre, sin excepción.**

En inglés va **todo** lo que se escribe en un archivo del repositorio:

- nombres de variables, funciones, tipos, campos, módulos y archivos;
- comentarios y doc-comments;
- nombres de las funciones de test y mensajes de `assert!`;
- los literales que acaban en pantalla (títulos de diálogo, toasts, pistas,
  la tabla de `?`, los `#[error(...)]` de `OpError`, `--help`).

…y también el `README.md`, que es el escaparate público del proyecto en
GitHub, y los **mensajes de commit**, que se leen desde GitHub y desde
cualquier `git log`.

En español van la conversación y la documentación de `docs/`, que es interna:
se escribe para quien ya trabaja en el proyecto, no para quien llega de fuera.

Que el prompt venga en español no cambia nada de lo anterior.

## Comandos

```bash
export CARGO_TARGET_DIR=/tmp/fm-target   # ver abajo: obligatorio en esta máquina
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
```

**El repositorio vive en `/Volumes/T9`, un volumen exFAT donde cargo no puede
usar enlaces duros:** sin `CARGO_TARGET_DIR` apuntando al disco interno, cada
compilación copia el árbol entero y avisa de ello, y todo va notablemente más
lento.

## Cómo está organizado

Tres capas sin ciclos: `fs/` es el núcleo y no sabe que existe una terminal;
`ui/` solo lee estado y dibuja; `app/` es el **único** sitio donde un evento se
convierte en una mutación. `config.rs` reúne los números que ajustan el
comportamiento y `ui/theme.rs` la paleta.

El mapa completo de archivos, las decisiones de diseño no obvias y las trampas
del entorno están en `docs/context/README.md`. Vale la pena leerlo antes de
tocar `fs/sizer.rs`, `fs/ops.rs` o `app/operations.rs`. El porqué del
comportamiento visible —los topes de la vista previa, el AppleScript de la
pestaña de terminal, qué queda en disco al salir de una operación larga— está
en `docs/internals.md`.

## Dos invariantes que no se rompen

1. **Nada toca el disco sin un diálogo aceptado.** Todas las llamadas que mutan
   el disco salen de `App::confirm`, y a `confirm` solo se llega con un `Enter`
   sobre un modal. Es la razón de ser de toda la capa de modales.
2. **Los comentarios explican el porqué, no el qué.** Este repositorio los usa
   para dejar escrito qué defecto evita cada decisión. Al mover o traducir
   código, viajan enteros: resumirlos es perder la única copia de esa
   información.
