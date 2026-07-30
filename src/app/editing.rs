//! Edición del buffer de texto de un modal de entrada: escribir, borrar y
//! mover el cursor.

// `cursor` es un índice de BYTES dentro del buffer, y el modal parte el texto
// por ahí para dibujarlo: si cayera en medio de un carácter multibyte,
// `split_at` entraría en pánico y se llevaría por delante la terminal. Las
// cuatro funciones de este archivo son las únicas que lo mueven —`insertar` y
// `borrar_atras` también escriben en `*cursor`, no solo las dos de mover—, y
// siempre por caracteres enteros.

pub(super) fn insertar(buffer: &mut String, cursor: &mut usize, c: char) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    buffer.insert(i, c);
    *cursor = i + c.len_utf8();
}

pub(super) fn borrar_atras(buffer: &mut String, cursor: &mut usize) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    let Some(anterior) = buffer[..i].chars().next_back() else { return };
    let inicio = i - anterior.len_utf8();
    buffer.remove(inicio);
    *cursor = inicio;
}

pub(super) fn mover_izquierda(buffer: &str, cursor: &mut usize) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    if let Some(c) = buffer[..i].chars().next_back() {
        *cursor = i - c.len_utf8();
    }
}

pub(super) fn mover_derecha(buffer: &str, cursor: &mut usize) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    if let Some(c) = buffer[i..].chars().next() {
        *cursor = i + c.len_utf8();
    }
}
