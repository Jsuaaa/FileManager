//! Las piezas de texto que arma `App` y que no necesitan nada de `App` para
//! armarse: el motivo de un error de listado, el nombre de una ruta, dónde
//! cae el cursor al renombrar y el recuento de elementos.

use std::path::Path;

/// Por qué no se pudo leer un directorio, en cuatro motivos nuestros y no en
/// la frase de `io::Error`: la del sistema operativo es larga, cambia entre
/// plataformas y no cabe en el marco de la columna central.
pub(super) fn motivo_de(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => "permission denied",
        std::io::ErrorKind::NotFound => "no longer exists",
        std::io::ErrorKind::NotADirectory => "not a folder",
        _ => "could not be read",
    }
    .to_string()
}

/// El nombre de archivo, o la ruta entera si no lo tiene (la raíz).
pub(super) fn nombre_de(path: &Path) -> String {
    match path.file_name() {
        Some(n) => n.to_string_lossy().to_string(),
        None => path.to_string_lossy().to_string(),
    }
}

/// Dónde arranca el cursor al renombrar: justo antes de la extensión, porque
/// renombrar casi siempre es cambiar el nombre y no el sufijo. Un punto en la
/// posición 0 no cuenta —«.gitignore» es un oculto, no una extensión sin
/// nombre—, así que ahí el cursor va al final.
pub(super) fn cursor_antes_de_la_extension(nombre: &str) -> usize {
    match nombre.rfind('.') {
        Some(i) if i > 0 => i,
        _ => nombre.len(),
    }
}

/// «1 item» / «5 items»: lo único que sigue pluralizando en los textos que
/// arma `App`.
///
/// Sustituye a la antigua `conteo(n, plural)`, que recibía el participio en
/// plural y le quitaba la ese a su primera palabra para volverlo singular
/// («3 movidos» → «1 movido», «3 enviados a la Papelera» → «1 enviado a la
/// Papelera»). Esa concordancia era una exigencia del castellano y ha
/// desaparecido con él: en inglés el participio de los resúmenes es
/// invariable —«moved», «deleted», «moved to Trash», «failed»—, así que el
/// resumen se arma con un `format!("{n} {label}")` a secas y aquí solo queda
/// el sustantivo, que sí pluraliza.
pub(super) fn items(n: usize) -> String {
    if n == 1 { "1 item".to_string() } else { format!("{n} items") }
}
