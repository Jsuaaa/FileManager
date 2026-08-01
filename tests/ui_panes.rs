//! Task 9 — "The three columns": parent, current and preview together.
//!
//! While wave D was developed in parallel, this file lived in an isolated
//! worktree where `preview::render_preview` (task 10) was still a stub with no
//! frame of its own, so the first test could only check two columns — the
//! assertion for the full three was noted down as "an integration matter".
//! With wave D already merged into the main tree (columns, preview, status bar
//! and modals living together), that test was completed: it now checks that
//! the three Miller columns are drawn together, each one with its own rounded
//! frame.
use std::fs;
use std::ops::Range;

use crossbeam_channel::unbounded;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::{Constraint, Layout, Rect};
use tempfile::TempDir;

use fm::app::App;

fn lines(t: &Terminal<TestBackend>) -> Vec<String> {
    let buf = t.backend().buffer();
    let area = buf.area();
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect())
        .collect()
}

/// Spec §11: an unreadable folder shows a panel with the reason. A middle
/// column that is empty and mute is indistinguishable from a folder that
/// really is empty.
#[test]
fn an_unreadable_folder_draws_the_reason_in_the_middle_column() {
    use std::os::unix::fs::PermissionsExt;

    let d = TempDir::new().unwrap();
    let secret = d.path().join("secreta");
    fs::create_dir(&secret).unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&secret).is_ok() {
        // As root there is no permission to deny. It is said out loud: a test
        // that skips itself in silence reads like coverage without being it.
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!(
            "skipping an_unreadable_folder_draws_the_reason_in_the_middle_column: \
             {:?} can still be read with permissions 000, so this is running as \
             root and there is no read to deny",
            secret
        );
        return;
    }

    let (tx, _rx) = unbounded();
    let mut app = App::new(secret.clone(), false, tx).unwrap();
    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = lines(&t).join("\n");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o755)).unwrap();

    assert!(out.contains("Cannot read"), "the panel says it could not be read:\n{out}");
    assert!(out.contains("permission denied"), "and why:\n{out}");
}

/// And the panel cannot overflow the column at any width, just like the normal
/// listing.
#[test]
fn the_unreadable_folder_panel_does_not_overflow_at_any_width() {
    use std::os::unix::fs::PermissionsExt;

    let d = TempDir::new().unwrap();
    let secret = d.path().join("a-folder-with-a-really-long-name-that-does-not-fit");
    fs::create_dir(&secret).unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&secret).is_ok() {
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!(
            "skipping the_unreadable_folder_panel_does_not_overflow_at_any_width: \
             {:?} can still be read with permissions 000, so this is running as \
             root and there is no read to deny",
            secret
        );
        return;
    }

    let (tx, _rx) = unbounded();
    let mut app = App::new(secret.clone(), false, tx).unwrap();
    for width in [1u16, 3, 8, 15, 22, 33, 60, 100] {
        let mut t = Terminal::new(TestBackend::new(width, 8)).unwrap();
        t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
        for l in lines(&t) {
            assert_eq!(l.chars().count(), width as usize, "width={width}: a row overflowed");
        }
    }
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn the_three_miller_columns_are_drawn_together_with_rounded_borders_and_the_names_inside() {
    let d = TempDir::new().unwrap();
    fs::create_dir(d.path().join("carpeta")).unwrap();
    fs::write(d.path().join("archivo.txt"), vec![b'x'; 82]).unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();

    let out = lines(&t);
    let whole = out.join("\n");
    assert!(whole.contains('╭') && whole.contains('╯'), "rounded borders");
    // The three Miller columns —parent, current and preview— share the same
    // top row, each one with its own rounded corner: this is no longer just
    // "my columns", it is the complete layout already integrated.
    assert_eq!(
        out[0].matches('╭').count(),
        3,
        "the three Miller columns (parent, current and preview) are drawn together, \
         each one with its rounded border"
    );
    // And it is not only that they start together: all three finish being
    // drawn. The body takes up every row except the last 2 —the status bar,
    // `Layout::vertical([Min(3), Length(2)])` in `ui::render`—, so the bottom
    // row of the frame of the three columns is the last one of the body.
    let bottom_row_of_the_body = out.len() - 1 - 2;
    assert_eq!(
        out[bottom_row_of_the_body].matches('╰').count(),
        3,
        "the three columns end their rounded border on the same bottom row"
    );
    assert!(whole.contains("carpeta"));
    assert!(whole.contains("archivo.txt"));
    assert!(whole.contains("82 B"), "the size of the files is always shown");

    let cwd_name = d.path().file_name().unwrap().to_string_lossy().to_string();
    assert!(
        whole.contains(&cwd_name),
        "the title of the middle column shows the current path (shortened with ~ if it applies)"
    );
}

#[test]
fn long_names_are_truncated_without_overflowing_the_column() {
    let d = TempDir::new().unwrap();
    let long = "an-absurdly-long-name-that-does-not-fit-by-any-means.txt";
    fs::write(d.path().join(long), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let mut t = Terminal::new(TestBackend::new(60, 10)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();

    for l in lines(&t) {
        assert_eq!(l.chars().count(), 60, "no row overflows the width");
    }
    let whole = lines(&t).join("\n");
    assert!(whole.contains('…'), "the ellipsis of the truncation is visible");
    // The point that matters most: a mile-long name cannot push the size out
    // of sight. If the arithmetic of the available room were wrong, this is
    // the first thing that would break in silence.
    assert!(whole.contains("1 B"), "the size stays visible even with a huge name");
}

#[test]
fn names_with_wide_cjk_glyphs_are_truncated_by_visual_width_without_overflowing() {
    let d = TempDir::new().unwrap();
    // Every CJK character takes up two terminal cells. If the truncation (or
    // the computation of the available room) counted characters instead of
    // cells, this row would overflow the column or cover up the size.
    let name = format!("{}.txt", "日".repeat(30));
    fs::write(d.path().join(&name), vec![b'x'; 5]).unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let mut t = Terminal::new(TestBackend::new(60, 10)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();

    for l in lines(&t) {
        assert_eq!(l.chars().count(), 60, "no row overflows the width with wide glyphs");
    }
    let whole = lines(&t).join("\n");
    assert!(whole.contains('…'), "the CJK name is also truncated with an ellipsis");
    assert!(whole.contains("5 B"), "the size stays glued to the right; the CJK does not cover it");
}

/// Cell index (not byte index) where the first occurrence of `pattern` inside
/// `row` ends. Every cell of the buffer is a single `char` (even the borders
/// and the icons, which take several bytes in UTF-8), so indexing by `char` is
/// the only thing that corresponds to real terminal columns.
fn column_end(row: &str, pattern: &str) -> Option<usize> {
    let cells: Vec<char> = row.chars().collect();
    let sought: Vec<char> = pattern.chars().collect();
    if sought.len() > cells.len() {
        return None;
    }
    (0..=cells.len() - sought.len())
        .find(|&i| cells[i..i + sought.len()] == sought[..])
        .map(|i| i + sought.len())
}

/// The same horizontal split that `render_panes` uses in `src/ui/panes.rs`
/// (20% / 45% / 35% between parent, current and preview), replicated here so a
/// search can be confined to the band of cells that belongs to the middle
/// column. It is needed: the preview column titles its frame with the name of
/// the selected entry under the cursor (by default, the first one in the
/// list), so a file name can legitimately appear outside the middle column, on
/// a row —the top border of the preview— that has no size anywhere near it.
fn middle_column_band(total_width: u16) -> Range<usize> {
    let area = Rect::new(0, 0, total_width, 1);
    let [_left, middle, _right] = Layout::horizontal([
        Constraint::Percentage(20),
        Constraint::Percentage(45),
        Constraint::Percentage(35),
    ])
    .areas(area);
    middle.x as usize..(middle.x + middle.width) as usize
}

/// Only the cells of `row` that fall inside `band`. By cells, not by bytes:
/// just like in `column_end`, the borders and the icons are multibyte in
/// UTF-8.
fn crop(row: &str, band: &Range<usize>) -> String {
    row.chars().skip(band.start).take(band.end - band.start).collect()
}

#[test]
fn the_size_always_ends_in_the_same_column_no_matter_how_long_the_name_is() {
    let d = TempDir::new().unwrap();
    // Three names of very different length and three sizes of different length
    // too (3, 5 and 6 characters): if the room for the name were not computed
    // BEFORE truncating, the right edge of the size would wobble.
    fs::write(d.path().join("a.txt"), vec![b'x'; 1]).unwrap(); // "1 B"
    fs::write(d.path().join("nombre-medio-largo.txt"), vec![b'x'; 100]).unwrap(); // "100 B"
    fs::write(d.path().join("nombre-bastante-mas-largo-aun.txt"), vec![b'x'; 2048]).unwrap(); // "2.0 KB"

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    // A generous width so that none of the three names gets truncated: what is
    // examined here is the alignment, not the truncation.
    let total_width: u16 = 120;
    let mut t = Terminal::new(TestBackend::new(total_width, 10)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();

    // Confined to the middle column: by default the cursor selects the first
    // entry ("a.txt", the first one in alphabetical order), and the preview
    // column titles its frame with that very name — without confining it, the
    // search could mistake that title row for the row of the list that really
    // matters.
    let band = middle_column_band(total_width);
    let bands: Vec<String> = lines(&t).iter().map(|l| crop(l, &band)).collect();

    let cases = [
        ("a.txt", "1 B"),
        ("nombre-medio-largo.txt", "100 B"),
        ("nombre-bastante-mas-largo-aun.txt", "2.0 KB"),
    ];
    let positions: Vec<usize> = cases
        .iter()
        .map(|(name, size)| {
            let row = bands.iter().find(|b| b.contains(name)).unwrap_or_else(|| {
                panic!("the row of \"{name}\" was not found in the middle column")
            });
            column_end(row, size).unwrap_or_else(|| {
                panic!("\"{size}\" was not found in the row of \"{name}\" inside the middle column")
            })
        })
        .collect();

    assert!(
        positions.iter().all(|&p| p == positions[0]),
        "the size must end in the same column on every row, no matter how long \
         the name or the size itself is: {positions:?}"
    );
}

#[test]
fn no_terminal_width_overflows_a_row_or_causes_a_panic() {
    let d = TempDir::new().unwrap();
    let name = format!("{}.txt", "日".repeat(30));
    fs::write(d.path().join(&name), vec![b'x'; 5]).unwrap();
    fs::write(d.path().join("archivo.txt"), vec![b'x'; 82]).unwrap();
    fs::create_dir(d.path().join("carpeta")).unwrap();

    // From extremely narrow widths to generous ones: at none of them must a
    // row overflow nor the arithmetic in `panes.rs` panic.
    for width in [1u16, 3, 8, 15, 22, 33, 60, 100, 157] {
        let (tx, _rx) = unbounded();
        let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
        let mut t = Terminal::new(TestBackend::new(width, 8)).unwrap();
        t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
        for l in lines(&t) {
            assert_eq!(l.chars().count(), width as usize, "width={width}: a row overflowed");
        }
    }
}
