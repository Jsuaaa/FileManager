//! The pieces of text that `App` puts together and that need nothing from
//! `App` to be put together: the reason behind a listing error, the name of a
//! path, where the cursor lands when renaming and the item count.

use std::path::Path;

/// Why a directory could not be read, given as four reasons of our own and not
/// as the wording of `io::Error`: the operating system's is long, differs
/// between platforms and does not fit inside the frame of the middle column.
pub(super) fn reason_for(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::PermissionDenied => "permission denied",
        std::io::ErrorKind::NotFound => "no longer exists",
        std::io::ErrorKind::NotADirectory => "not a folder",
        _ => "could not be read",
    }
    .to_string()
}

/// The file name, or the whole path when there is none (the root).
pub(super) fn name_of(path: &Path) -> String {
    match path.file_name() {
        Some(n) => n.to_string_lossy().to_string(),
        None => path.to_string_lossy().to_string(),
    }
}

/// Where the cursor starts when renaming: right before the extension, because
/// renaming is nearly always changing the name and not the suffix. A dot at
/// position 0 does not count —".gitignore" is a hidden file, not a nameless
/// extension—, so there the cursor goes to the end.
pub(super) fn cursor_before_extension(name: &str) -> usize {
    match name.rfind('.') {
        Some(i) if i > 0 => i,
        _ => name.len(),
    }
}

/// "1 item" / "5 items": the only thing still pluralising in the text that
/// `App` puts together.
///
/// It replaces the old `conteo(n, plural)`, which took the participle in the
/// plural and stripped the "s" off its first word to turn it back into the
/// singular ("3 movidos" → "1 movido", "3 enviados a la Papelera" → "1 enviado
/// a la Papelera"). That agreement in number was a demand of Spanish and it
/// has gone away with it: in English the participle of the summaries is
/// invariable —"moved", "deleted", "moved to Trash", "failed"—, so the summary
/// is put together with a plain `format!("{n} {label}")` and all that is left
/// here is the noun, which does pluralise.
pub(super) fn items(n: usize) -> String {
    if n == 1 { "1 item".to_string() } else { format!("{n} items") }
}
