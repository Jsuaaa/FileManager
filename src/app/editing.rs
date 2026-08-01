//! Editing the text buffer of an input modal: typing, deleting and moving the
//! cursor.

// `cursor` is a BYTE index into the buffer, and the modal splits the text
// there to draw it: if it fell in the middle of a multibyte character,
// `split_at` would panic and take the terminal down with it. The four
// functions in this file are the only ones that move it —`insert` and
// `delete_back` write to `*cursor` too, not just the two that move it—, and
// they always do so by whole characters.

pub(super) fn insert(buffer: &mut String, cursor: &mut usize, c: char) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    buffer.insert(i, c);
    *cursor = i + c.len_utf8();
}

pub(super) fn delete_back(buffer: &mut String, cursor: &mut usize) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    let Some(previous) = buffer[..i].chars().next_back() else { return };
    let start = i - previous.len_utf8();
    buffer.remove(start);
    *cursor = start;
}

pub(super) fn move_left(buffer: &str, cursor: &mut usize) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    if let Some(c) = buffer[..i].chars().next_back() {
        *cursor = i - c.len_utf8();
    }
}

pub(super) fn move_right(buffer: &str, cursor: &mut usize) {
    let i = (*cursor).min(buffer.len());
    if !buffer.is_char_boundary(i) {
        return;
    }
    if let Some(c) = buffer[i..].chars().next() {
        *cursor = i + c.len_utf8();
    }
}
