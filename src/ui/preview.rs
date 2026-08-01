//! Preview of the selected entry: the listing of a folder, the first lines of
//! a text file, or the metadata of a binary.

use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

use ratatui::Frame;
use ratatui::layout::{Rect, Size};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Padding, Paragraph};
use ratatui_image::picker::Picker;
use ratatui_image::protocol::Protocol;
use ratatui_image::{Image, Resize};

use crate::app::App;
use crate::config::{PREVIEW_IMAGE_EXTENSIONS, PREVIEW_IMAGE_MAX_BYTES, PREVIEW_SNIFF};
use crate::fs::entry::Entry;
use crate::fs::format;
use crate::fs::listing::{ListOptions, read_dir};
// Imported under another name and not as the `image` module: inside this file
// `image` is the crate that decodes them, and having the two answer to the
// same word is a trap for whoever reads a call.
use crate::ui::image::load as load_image;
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
    let extension = entry.extension();
    if !PREVIEW_IMAGE_EXTENSIONS.contains(&extension.as_str()) {
        return None;
    }
    // The cap is checked before opening the file, not after reading it: the
    // whole point is not to read those bytes. Decoding happens on the loop's
    // thread, so a 200 MB file would freeze navigation for as long as it takes
    // to fill a panel of about forty by twenty cells.
    if entry.len > PREVIEW_IMAGE_MAX_BYTES {
        return None;
    }
    // A panel with no room inside —a window squeezed until the third column is
    // nothing but borders— has nowhere to rasterize into, and asking for a
    // protocol of zero cells is not a question with an answer.
    if ctx.cells.0 == 0 || ctx.cells.1 == 0 {
        return None;
    }

    let decoded = load_image(&entry.path, &extension)?;
    let dims = (decoded.width(), decoded.height());
    // `Resize::Fit` only ever scales down: an image already smaller than the
    // panel in pixels is drawn at its own size, and a 96x96 icon comes out as
    // a stamp in the corner of an otherwise empty box. A preview is meant to
    // be looked at, so anything smaller is blown up to the panel first —by
    // whole pixels (`Nearest`), because smoothing a magnified icon turns it
    // into a smudge— and `Fit` then does the scaling down of everything else.
    let font = ctx.picker.font_size();
    let panel = (
        u32::from(ctx.cells.0) * u32::from(font.width),
        u32::from(ctx.cells.1) * u32::from(font.height),
    );
    let decoded = if decoded.width() < panel.0 && decoded.height() < panel.1 {
        decoded.resize(panel.0, panel.1, image::imageops::FilterType::Nearest)
    } else {
        decoded
    };
    // `Fit` and not `Crop`: cropping would hide exactly the part that tells
    // one screenshot from another.
    let protocol =
        ctx.picker.new_protocol(decoded, Size::from(ctx.cells), Resize::Fit(None)).ok()?;
    Some(Preview::Image(Box::new(ImagePreview { protocol, dims })))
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

    // Before the body: an image is not made of lines and does not travel in
    // the `Paragraph` with the rest.
    if let Preview::Image(image) = &app.preview {
        render_image(frame, area, block, image);
        return;
    }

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
        // Already drawn above, before this match. The arm cannot be dropped
        // —the match has to be exhaustive— and it is an empty body rather than
        // a panic because an "unreachable" panic inside a drawing routine is a
        // crash waiting for the day someone adds a second way in.
        Preview::Image(_) => Vec::new(),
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

/// Draws an already rasterized image inside the preview panel.
///
/// It is apart from the rest because an image is not a `Line`: it is a widget
/// that paints an area of its own and cannot go into the `Paragraph` that
/// carries every other preview. The block is drawn here so that the frame and
/// the title come out exactly like the rest's.
fn render_image(frame: &mut Frame, area: Rect, block: Block<'_>, image: &ImagePreview) {
    // The size in pixels goes in the frame and not in a line of the body: the
    // image was rasterized to the whole inside of the panel, and stealing a
    // row from it would leave it taller than the area it is drawn into, which
    // is precisely the case where `ratatui_image` draws nothing at all.
    let (width, height) = image.dims;
    let block = block.title_bottom(
        Line::styled(format!(" {width}×{height} "), theme::border_style(false)).right_aligned(),
    );
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Centered: `Resize::Fit` keeps the proportions, so what comes back is
    // almost never exactly the panel, and piling the leftover space on one
    // side reads as a drawing bug rather than as a preview.
    let size = image.protocol.size();
    let target = Rect {
        x: inner.x + inner.width.saturating_sub(size.width) / 2,
        y: inner.y + inner.height.saturating_sub(size.height) / 2,
        width: size.width.min(inner.width),
        height: size.height.min(inner.height),
    };

    // The panel may have shrunk since the image was rasterized —the terminal
    // is resizable and the preview is only recomputed when the cursor moves—
    // and in that case the widget refuses to draw rather than spill outside
    // its area. `needs_placeholder` is the crate's own way of asking whether
    // that is the case; when it is, the frame and the caption are all there is
    // until the next computation.
    if image.protocol.needs_placeholder(target).is_none() {
        frame.render_widget(Image::new(&image.protocol).allow_clipping(true), target);
    }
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

    // --- Images ------------------------------------------------------------

    /// A square SVG without a single `<text>` in it: `resvg` is built with no
    /// font support on purpose (see `Cargo.toml`), so a text would rasterize
    /// to nothing and the test would be measuring something else.
    // `r##"…"##` and not `r#"…"#`: a `fill="#204080"` closes the shorter one
    // right in the middle of the attribute.
    const SQUARE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">
        <rect width="64" height="64" fill="#204080"/>
        <circle cx="32" cy="32" r="24" fill="#e04020"/>
    </svg>"##;

    /// A real PNG on disk, `width` by `height`, with a gradient inside. The
    /// gradient is not decoration: a flat color comes out as flat cells, and a
    /// test that only asks "was anything drawn" could not tell that from an
    /// empty panel.
    fn write_png(path: &Path, width: u32, height: u32) {
        let mut img = image::RgbaImage::new(width, height);
        for (x, y, pixel) in img.enumerate_pixels_mut() {
            *pixel = image::Rgba([(x * 255 / width) as u8, (y * 255 / height) as u8, 180, 255]);
        }
        img.save(path).unwrap();
    }

    #[test]
    fn a_png_is_previewed_as_an_image() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("a.png");
        write_png(&path, 120, 80);
        let e = Entry::from_path(&path).unwrap();
        match compute(&e, &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())) {
            // The size in pixels is the one of the file, not the one of the
            // panel: it is what the caption of the frame shows.
            Preview::Image(image) => assert_eq!(image.dims, (120, 80)),
            other => panic!("expected Image, got {other:?}"),
        }
    }

    #[test]
    fn an_svg_is_previewed_as_an_image() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("logo.svg");
        fs::write(&path, SQUARE_SVG).unwrap();
        let e = Entry::from_path(&path).unwrap();
        match compute(&e, &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())) {
            Preview::Image(image) => {
                assert_eq!(image.dims.0, image.dims.1, "a square SVG must not come out stretched")
            }
            other => panic!("expected Image, got {other:?}"),
        }
    }

    // The cap is the whole mitigation for decoding on the loop's thread: past
    // it, the file is not even opened and it gets the same panel as any other
    // binary.
    #[test]
    fn an_image_over_the_size_cap_falls_back_to_the_metadata_panel() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("huge.png");
        // A sparse file: what is under test is a comparison against
        // `entry.len`, and writing thirty-two real megabytes to check it would
        // be a test nobody wants to run.
        let f = fs::File::create(&path).unwrap();
        f.set_len(PREVIEW_IMAGE_MAX_BYTES + 1).unwrap();
        drop(f);

        let e = Entry::from_path(&path).unwrap();
        assert!(e.len > PREVIEW_IMAGE_MAX_BYTES, "precondition: it is over the cap");
        match compute(&e, &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())) {
            Preview::Binary { kind, .. } => assert_eq!(kind, "PNG file"),
            other => panic!("an image over the cap has to fall back to metadata, got {other:?}"),
        }
    }

    // A file named `.png` holding something else is a normal case, not a
    // failure: it falls back to the panel that any other binary gets, and it
    // does not take the application down on the way.
    #[test]
    fn a_broken_image_falls_back_instead_of_panicking() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("truncated.png");
        // The PNG signature and then nothing that makes sense: enough for the
        // decoder to recognize the format and fail on it, which is where a
        // panic would be easiest to write by accident.
        fs::write(&path, [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0]).unwrap();

        let e = Entry::from_path(&path).unwrap();
        match compute(&e, &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())) {
            Preview::Binary { kind, .. } => assert_eq!(kind, "PNG file"),
            other => panic!("a .png that is not one has to fall back to metadata, got {other:?}"),
        }
    }

    #[test]
    fn a_file_that_is_not_an_image_is_not_even_offered_to_the_decoder() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("notes.txt"), b"plain text").unwrap();
        let e = Entry::from_path(&d.path().join("notes.txt")).unwrap();
        assert!(matches!(
            compute(&e, &test_ctx(&ListOptions::default(), 10, &Picker::halfblocks())),
            Preview::Text(_)
        ));
    }

    // The panel has to come out with pixels in it and not just a frame. With
    // the halfblocks protocol —the only one a `TestBackend` can show— every
    // cell of the image is a half block carrying one row of pixels in the
    // foreground and the other in the background, so "it was drawn" means half
    // blocks in colors that are not the palette's. Which of the two halves
    // `ratatui_image` writes is its own business (11.0.6 uses the lower one),
    // so both count.
    #[test]
    fn the_image_panel_is_drawn_with_pixels_and_not_left_empty() {
        use ratatui::backend::TestBackend;
        use ratatui::style::Color;

        let d = TempDir::new().unwrap();
        let path = d.path().join("a.png");
        write_png(&path, 120, 80);
        let e = Entry::from_path(&path).unwrap();

        let picker = Picker::halfblocks();
        let preview = compute(&e, &test_ctx(&ListOptions::default(), 20, &picker));
        assert!(matches!(preview, Preview::Image(_)), "precondition: it was previewed as an image");

        let (tx, _rx) = crossbeam_channel::unbounded();
        let mut app = crate::app::App::new(d.path().to_path_buf(), false, tx).unwrap();
        app.preview = preview;

        // 44x22 is exactly the panel whose inside is the 40x20 that `test_ctx`
        // rasterized for: the border takes one column and one row on each side
        // and the padding another column. Drawn into any other size, the image
        // would be one built for a panel that is not the one on screen.
        let mut t = ratatui::Terminal::new(TestBackend::new(44, 22)).unwrap();
        t.draw(|f| render_preview(f, f.area(), &app)).unwrap();

        let buf = t.backend().buffer();
        let painted = buf
            .content()
            .iter()
            .filter(|c| matches!(c.symbol(), "▀" | "▄") && matches!(c.fg, Color::Rgb(..)))
            .count();
        assert!(
            painted >= 16,
            "the panel came out with {painted} pixel cells: that is an empty frame, not a preview"
        );
        // The gradient of the source has to survive as different colors: a
        // single flat color would also pass the count above, and it is what a
        // preview that lost the image and kept the box would look like.
        let mut colors: Vec<Color> = buf.content().iter().map(|c| c.fg).collect();
        colors.sort_by_key(|c| format!("{c:?}"));
        colors.dedup();
        assert!(colors.len() > 4, "the drawn cells are all the same color: {colors:?}");

        let rows: Vec<String> = (0..buf.area().height)
            .map(|y| (0..buf.area().width).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect();
        assert!(
            rows.iter().any(|r| r.contains("120×80")),
            "the frame has to caption the size in pixels of the original: {rows:?}"
        );
    }

    // The panel can shrink between the moment an image is rasterized and the
    // moment it is drawn —the terminal is resizable and the preview is only
    // recomputed when the cursor moves—. `ratatui_image` draws nothing at all
    // when the image does not fit, and drawing nothing must not mean losing
    // the frame and the name of the file too.
    #[test]
    fn an_image_drawn_into_a_panel_that_shrank_keeps_its_frame() {
        use ratatui::backend::TestBackend;

        let d = TempDir::new().unwrap();
        let path = d.path().join("wide.png");
        write_png(&path, 400, 100);
        let e = Entry::from_path(&path).unwrap();

        let picker = Picker::halfblocks();
        let preview = compute(&e, &test_ctx(&ListOptions::default(), 20, &picker));
        assert!(matches!(preview, Preview::Image(_)), "precondition: it was previewed as an image");

        let (tx, _rx) = crossbeam_channel::unbounded();
        let mut app = crate::app::App::new(d.path().to_path_buf(), false, tx).unwrap();
        app.preview = preview;

        // Half the width it was rasterized for.
        let mut t = ratatui::Terminal::new(TestBackend::new(22, 22)).unwrap();
        t.draw(|f| render_preview(f, f.area(), &app)).unwrap();

        let buf = t.backend().buffer();
        let rows: Vec<String> = (0..buf.area().height)
            .map(|y| (0..buf.area().width).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect();
        assert!(
            rows[0].contains("wide.png"),
            "the frame and the title have to survive a panel too small for the image: {rows:?}"
        );
    }
}
