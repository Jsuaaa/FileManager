//! Preview of the selected entry: the listing of a folder, the first lines of
//! a text file, or the metadata of a binary.

use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Padding, Paragraph};
use ratatui_image::picker::Picker;
use ratatui_image::protocol::Protocol;

use crate::app::App;
use crate::config::PREVIEW_SNIFF;
use crate::fs::entry::Entry;
use crate::fs::format;
use crate::fs::listing::{ListOptions, read_dir};
use crate::ui::theme;

/// Everything a preview needs that does not come from the entry itself.
///
/// It travels as one struct and not as loose parameters because two of its
/// fields exist only for images —the panel size in cells and the protocol
/// picker— and threading them through every call site would make the text
/// path pay for the image one.
pub struct PreviewCtx<'a> {
    pub opts: &'a ListOptions,
    /// Text lines that fit; the height of the middle column.
    pub max_lines: usize,
    /// Usable size of the preview panel, in terminal cells, borders and
    /// padding already discounted. `ui::panes` measures it on every draw:
    /// rasterizing an image needs to know the box it has to fill, and that
    /// is not known until there is a frame to draw on.
    pub cells: (u16, u16),
    /// How images get onto the screen: Kitty's graphics protocol where the
    /// terminal supports it (Ghostty does), unicode halfblocks otherwise.
    pub picker: &'a Picker,
}

/// An image already rasterized to the size of the panel, ready to be drawn.
///
/// It wraps `ratatui_image`'s `Protocol`, which does not implement `Debug`,
/// so that [`Preview`] can keep deriving it: a failing assertion prints the
/// preview, and losing that would make every image test mute.
#[derive(Clone)]
pub struct ImagePreview {
    pub protocol: Protocol,
    /// Size in pixels of the original image, for the panel's caption.
    pub dims: (u32, u32),
}

impl std::fmt::Debug for ImagePreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImagePreview").field("dims", &self.dims).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default)]
pub enum Preview {
    #[default]
    None,
    Dir(Vec<Entry>),
    Text(Vec<String>),
    /// A raster or vector image, already decoded and scaled to the panel.
    /// Boxed because the protocol carries the pixels: without it this one
    /// variant would set the size of every `Preview` ever moved around.
    Image(Box<ImagePreview>),
    // The metadata travels with the variant itself instead of being re-read
    // from `App::selected()` when drawing: that was the only thing that made
    // the preview of a binary work by sheer luck when whatever was focused and
    // `selected()` happened to coincide, and it stopped being true as soon as
    // they stopped doing so (see `App::focused_path`, recursive search
    // results).
    Binary { kind: String, len: u64, modified: Option<SystemTime>, mode: u32 },
    Empty,
    Denied,
}

/// Decides what to show for `entry` without risking dumping binary bytes into
/// the terminal: only the first `PREVIEW_SNIFF` bytes are read as text, and
/// only if they are valid UTF-8 and contain no null byte.
pub fn compute(entry: &Entry, ctx: &PreviewCtx) -> Preview {
    if entry.is_dir() {
        return match read_dir(&entry.path, ctx.opts) {
            Ok(v) => Preview::Dir(v),
            Err(_) => Preview::Denied,
        };
    }
    if entry.len == 0 {
        return Preview::Empty;
    }
    if let Some(image) = image_preview(entry, ctx) {
        return image;
    }

    let Ok(mut f) = std::fs::File::open(&entry.path) else {
        return Preview::Denied;
    };
    let mut buf = vec![0u8; PREVIEW_SNIFF.min(entry.len as usize)];
    let Ok(n) = f.read(&mut buf) else {
        return Preview::Denied;
    };
    buf.truncate(n);

    // A null byte: this is not text, and reading it as such would litter the
    // terminal with control characters.
    if buf.contains(&0) {
        return binary_preview(entry);
    }

    // The PREVIEW_SNIFF cut can land in the middle of a multibyte character
    // (an accent, an "ñ"...): that is still valid text, only truncated, and it
    // must not be confused with genuinely invalid UTF-8. `error_len()` is the
    // way to tell them apart: it gives `None` exactly when the error is an
    // unexpected end of input (the start of a sequence that a later
    // continuation —never read, because it fell after the cut— would have
    // completed), and `Some` when the sequence is already invalid with the
    // bytes that are there.
    match std::str::from_utf8(&buf) {
        Ok(_) => {}
        Err(e) if e.error_len().is_none() => {
            // Those trailing incomplete bytes cannot be rebuilt from what was
            // read: they are dropped, instead of being shown as the "�"
            // replacement character of `from_utf8_lossy`.
            buf.truncate(e.valid_up_to());
        }
        Err(_) => return binary_preview(entry),
    }

    let text = String::from_utf8_lossy(&buf);
    Preview::Text(
        text.lines()
            .take(ctx.max_lines)
            .map(|l| l.replace('\t', "    "))
            .collect(),
    )
}

/// The image, decoded and scaled to the panel, when `entry` is one and is
/// worth decoding; `None` when it is not an image at all, when it weighs more
/// than `PREVIEW_IMAGE_MAX_BYTES`, or when it cannot be decoded — a file named
/// `.png` that holds anything else is a normal case, not a failure, and it
/// falls back to the panel that any other binary gets.
fn image_preview(entry: &Entry, ctx: &PreviewCtx) -> Option<Preview> {
    let _ = (entry, ctx);
    // Scaffolding: filled in by wave C, task 10. Returning `None` here keeps
    // every other preview working exactly as before.
    None
}

/// The metadata panel that replaces the contents when `entry` cannot (or must
/// not) be shown as text.
fn binary_preview(entry: &Entry) -> Preview {
    let kind = match entry.extension().as_str() {
        "" => "binary".to_string(),
        ext => format!("{} file", ext.to_uppercase()),
    };
    Preview::Binary { kind, len: entry.len, modified: entry.modified, mode: entry.mode }
}

/// Like [`compute`], but starting from a bare path instead of an `Entry` that
/// has already been read. It is needed during a recursive search: what the
/// results cursor highlights is a `PathBuf` from `results.ranked`, not an
/// entry of the normal listing.
pub fn compute_path(path: &Path, ctx: &PreviewCtx) -> Preview {
    match Entry::from_path(path) {
        Ok(entry) => compute(&entry, ctx),
        // It may have been deleted, or stopped being readable, between being
        // listed and its turn to be previewed.
        Err(_) => Preview::Denied,
    }
}

pub fn render_preview(frame: &mut Frame, area: Rect, app: &App) {
    // `focused_path`, not `selected()`: during a recursive search what has to
    // be titled is the highlighted result, not the row of the normal listing
    // (which during the search is not even visible).
    let title = app
        .focused_path()
        .map(|p| match p.file_name() {
            Some(n) => n.to_string_lossy().to_string(),
            None => p.to_string_lossy().to_string(),
        })
        .unwrap_or_else(|| "preview".to_string());

    let available = area.width.saturating_sub(4) as usize;
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border_style(false))
        .padding(Padding::horizontal(1))
        .title(Line::styled(
            format!(" {} ", format::truncate_right(&title, available)),
            theme::title_style(false),
        ));

    let body: Vec<Line> = match &app.preview {
        Preview::None => vec![Line::raw("")],
        Preview::Empty => vec![Line::styled("(empty)", theme::border_style(false))],
        Preview::Denied => vec![Line::styled(
            "no read permission",
            theme::severity_style(crate::app::Severity::Warn),
        )],
        // The three labels take up exactly nine columns —padding included— so
        // that the values line up in the same column.
        Preview::Binary { kind, len, modified, mode } => vec![
            Line::styled(kind.clone(), theme::title_style(false)),
            Line::raw(""),
            Line::from(vec![Span::raw("Size     "), Span::raw(format::size(*len))]),
            Line::from(vec![Span::raw("Modified "), Span::raw(format::modified(*modified))]),
            Line::from(vec![Span::raw("Perms    "), Span::raw(format::mode(*mode))]),
        ],
        // Unreachable until `image_preview` starts building this variant
        // (wave C, task 10), which is also what fills this branch in.
        Preview::Image(_) => todo!("wave C, task 10"),
        Preview::Text(lines) => lines
            .iter()
            .map(|l| Line::raw(format::truncate_right(l, available)))
            .collect(),
        Preview::Dir(entries) => entries
            .iter()
            .map(|e| {
                let size_text = if e.is_dir() {
                    format::size_state(app.sizes.get(&e.path), app.frame)
                } else {
                    format::size(e.len)
                };
                // The same value that was just formatted above: the recursive
                // size for folders (`e.len` is the size of the inode itself,
                // irrelevant) and the file size for everything else. Just like
                // `row()` in `ui::panes`.
                let bytes = if e.is_dir() { app.sizes.get(&e.path).bytes() } else { Some(e.len) };
                Line::from(vec![
                    Span::styled(
                        format::truncate_right(&e.name, available.saturating_sub(10)),
                        theme::entry_style(e, false),
                    ),
                    Span::raw("  "),
                    Span::styled(size_text, theme::size_style(bytes)),
                ])
            })
            .collect(),
    };

    frame.render_widget(Paragraph::new(body).block(block), area);
}

#[cfg(test)]
mod tests {
    use ratatui_image::picker::Picker;

    /// The context every test that is not about images needs: halfblocks —the
    /// only protocol a `TestBackend` can show— and a panel big enough that
    /// nothing gets clipped for being narrow.
    fn test_ctx<'a>(opts: &'a ListOptions, max_lines: usize, picker: &'a Picker) -> PreviewCtx<'a> {
        PreviewCtx { opts, max_lines, cells: (40, 20), picker }
    }

    use std::fs;
    use tempfile::TempDir;
    use super::*;
    use crate::fs::entry::Entry;
    use crate::fs::listing::ListOptions;

    #[test]
    fn a_folder_is_previewed_with_its_contents() {
        let d = TempDir::new().unwrap();
        fs::create_dir(d.path().join("dir")).unwrap();
        fs::write(d.path().join("dir/inside.txt"), b"x").unwrap();
        let e = Entry::from_path(&d.path().join("dir")).unwrap();
        match compute(&e, &test_ctx(&ListOptions::default(), 50, &Picker::halfblocks())) {
            Preview::Dir(v) => assert_eq!(v[0].name, "inside.txt"),
            other => panic!("expected Dir, got {other:?}"),
        }
    }

    #[test]
    fn a_text_file_is_previewed_clipped_to_the_line_cap() {
        let d = TempDir::new().unwrap();
        let content: String = (0..500).map(|i| format!("line {i}\n")).collect();
        fs::write(d.path().join("a.txt"), content).unwrap();
        let e = Entry::from_path(&d.path().join("a.txt")).unwrap();
        match compute(&e, &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())) {
            Preview::Text(v) => {
                assert_eq!(v.len(), 10);
                assert_eq!(v[0], "line 0");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[test]
    fn a_binary_is_not_read_as_text() {
        let d = TempDir::new().unwrap();
        // A single null byte is enough to classify it as binary.
        fs::write(d.path().join("a.bin"), [0x00, 0xff, 0x42, 0x00]).unwrap();
        let e = Entry::from_path(&d.path().join("a.bin")).unwrap();
        assert!(matches!(compute(&e, &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())), Preview::Binary { .. }));
    }

    #[test]
    fn an_empty_file_is_marked_as_such() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("empty.txt"), b"").unwrap();
        let e = Entry::from_path(&d.path().join("empty.txt")).unwrap();
        assert!(matches!(compute(&e, &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())), Preview::Empty));
    }

    // Added on top of the four from the brief: binary detection does not rest
    // on the null byte alone. A JPEG usually has none in its first bytes, and
    // it still has to be recognized as binary by the other half of the
    // condition: invalid UTF-8.
    #[test]
    fn a_binary_without_null_bytes_is_also_detected_by_invalid_utf8() {
        let d = TempDir::new().unwrap();
        // JPEG header: 0xC3 followed by 0x28 is not a valid UTF-8 sequence,
        // and there is not a single 0x00 in the sample.
        fs::write(d.path().join("a.jpg"), [0xFF, 0xD8, 0xFF, 0xE0, 0xC3, 0x28]).unwrap();
        let e = Entry::from_path(&d.path().join("a.jpg")).unwrap();
        match compute(&e, &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())) {
            Preview::Binary { kind, len, modified, mode: _ } => {
                assert_eq!(kind, "JPG file");
                // The metadata travels with the variant itself: there is no
                // need to look at `entry` again (nor to re-read
                // `App::selected()`, which is what `render_preview` used to
                // do) in order to draw it.
                assert_eq!(len, 6);
                assert!(modified.is_some());
            }
            other => panic!("expected Binary, got {other:?}"),
        }
    }

    #[test]
    fn compute_path_previews_from_a_bare_path() {
        // What the preview needs during a recursive search: there all there is
        // is a `PathBuf` from `results.ranked`, not an `Entry` already read.
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"content").unwrap();
        match compute_path(&d.path().join("a.txt"), &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())) {
            Preview::Text(v) => assert_eq!(v, vec!["content".to_string()]),
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[test]
    fn compute_path_does_not_panic_if_the_path_is_already_gone() {
        let d = TempDir::new().unwrap();
        let ghost = d.path().join("does-not-exist.txt");
        assert!(matches!(
            compute_path(&ghost, &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())),
            Preview::Denied
        ));
    }

    // Finding 1: a multibyte character split right at the PREVIEW_SNIFF cut
    // (8 KB) was still valid UTF-8 text, but `from_utf8(&buf).is_err()` did
    // not tell "truncated mid-character" apart from "genuinely invalid", so
    // any .txt whose accent happened to fall right there showed up as binary.
    // With accented characters —most files, in Spanish— this could depend on
    // nothing but the length of the file.
    #[test]
    fn valid_text_is_not_mistaken_for_binary_when_the_8kb_cut_splits_a_character() {
        let d = TempDir::new().unwrap();
        // Reproduces the reported case: an 8212-byte .txt whose only accent is
        // split by the 8 KB read cut (PREVIEW_SNIFF). The first byte of "é" is
        // the byte at position PREVIEW_SNIFF-1 (the last one that is read);
        // its continuation falls at position PREVIEW_SNIFF, the first one left
        // outside the sniff.
        let filler = "a".repeat(PREVIEW_SNIFF - 1);
        let mut content = format!("{filler}é");
        // Inert filler after the cut: it is never read (the sniff stops at
        // PREVIEW_SNIFF bytes), it only reproduces the exact size from the
        // report in case `entry.len` ever enters the computation.
        content.push_str(&"x".repeat(8212 - content.len()));
        assert_eq!(content.len(), 8212, "reproduces the exact size from the report");
        fs::write(d.path().join("accent.txt"), &content).unwrap();

        let e = Entry::from_path(&d.path().join("accent.txt")).unwrap();
        match compute(&e, &test_ctx(&ListOptions::default(), 500, &Picker::halfblocks())) {
            Preview::Text(lines) => {
                // The character split by the cut —of which only half was read—
                // cannot be rebuilt from the available bytes: it is dropped,
                // instead of being shown as the "�" replacement character of
                // `from_utf8_lossy`. What was read in full (the 8191 "a") has
                // to survive intact.
                assert_eq!(lines.len(), 1, "unexpected lines: {lines:?}");
                assert_eq!(
                    lines[0],
                    "a".repeat(PREVIEW_SNIFF - 1),
                    "the contents before the split accent must be kept whole and with no \
                     replacement character at the end"
                );
            }
            other => panic!(
                "a valid UTF-8 .txt must not look like a binary just because the 8 KB cut \
                 splits a multibyte character in half: {other:?}"
            ),
        }
    }

    // Finding 2: when previewing a folder, the size of each child was colored
    // with `size_style(Some(e.len))` —the size of the entry's own inode,
    // irrelevant for a directory— instead of the recursive size, which is what
    // is actually shown as the size (`size_state`). A 50 GB folder looked gray
    // in the preview and red in the middle column, for the very same folder.
    #[test]
    fn the_size_of_a_subfolder_in_the_preview_is_colored_by_its_recursive_size() {
        use ratatui::backend::TestBackend;
        use ratatui::style::Color;

        // "big" lives outside `cwd` (in a separate TempDir) on purpose: were
        // it a real child of `cwd`, `App::reload` would queue it in
        // `request_visible_sizes` and a `SizeService` thread would compute its
        // real size (0, since it is empty) racing against the `set` below,
        // clobbering it at random. Here the only writer of that size is the
        // test.
        let cwd = TempDir::new().unwrap();
        let other = TempDir::new().unwrap();
        fs::create_dir(other.path().join("big")).unwrap();
        let big = Entry::from_path(&other.path().join("big")).unwrap();
        // The size of an empty directory's own inode is tiny: if the color
        // came from there, it would be gray no matter what.
        assert!(big.len < 1024, "precondition: the folder's inode is small");

        let (tx, _rx) = crossbeam_channel::unbounded();
        let mut app = crate::app::App::new(cwd.path().to_path_buf(), false, tx).unwrap();
        app.sizes.set(
            &big.path,
            crate::fs::sizer::SizeState::Done { bytes: 50 * 1024 * 1024 * 1024, approx: false },
        );
        app.preview = Preview::Dir(vec![big]);

        let mut t = ratatui::Terminal::new(TestBackend::new(60, 10)).unwrap();
        t.draw(|f| render_preview(f, f.area(), &app)).unwrap();

        let buf = t.backend().buffer();
        let area = buf.area();
        let rows: Vec<String> = (0..area.height)
            .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect();
        let (y, row) = rows
            .iter()
            .enumerate()
            .find(|(_, l)| l.contains("50 GB"))
            .unwrap_or_else(|| panic!("the \"50 GB\" size is not visible in the preview: {rows:?}"));
        let cells: Vec<char> = row.chars().collect();
        let needle: Vec<char> = "50 GB".chars().collect();
        let x = (0..=cells.len() - needle.len())
            .find(|&i| cells[i..i + needle.len()] == needle[..])
            .unwrap();

        assert_eq!(
            buf[(x as u16, y as u16)].fg,
            Color::Red,
            "the size of a subfolder must be colored by its recursive size (50 GB → red), not \
             by the size of its own inode: row={row:?}"
        );
    }
}
