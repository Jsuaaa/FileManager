//! Las piezas de texto que arma `App` y que no necesitan nada de `App` para
//! armarse: el motivo de un error de listado, el nombre de una ruta, dónde
//! cae el cursor al renombrar y el recuento con su concordancia.

use std::path::Path;

/// Por qué no se pudo leer un directorio, en castellano: el texto que trae
/// `io::Error` lo escribe el sistema operativo y viene en inglés.
pub(super) fn motivo_de(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => "permiso denegado",
        std::io::ErrorKind::NotFound => "ya no existe",
        std::io::ErrorKind::NotADirectory => "no es una carpeta",
        _ => "no se pudo leer",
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

/// «1 movido» / «3 movidos». El participio llega en plural y aquí se pasa a
/// singular quitándole la ese a su primera palabra, que es la que concuerda
/// («enviados a la Papelera» → «enviado a la Papelera»).
pub(super) fn conteo(n: usize, plural: &str) -> String {
    if n != 1 {
        return format!("{n} {plural}");
    }
    let (primera, resto) = match plural.split_once(' ') {
        Some((p, r)) => (p, format!(" {r}")),
        None => (plural, String::new()),
    };
    format!("1 {}{resto}", primera.strip_suffix('s').unwrap_or(primera))
}
