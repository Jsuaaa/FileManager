use ratatui::Terminal;
use ratatui::backend::TestBackend;
use unicode_width::UnicodeWidthStr;

use fm::app::{Modal, PendingAction, Severity};
use fm::config::MODAL_WIDTH_HELP;
use fm::ui::modal::{centered, help_lines, render_modal};

fn text(t: &Terminal<TestBackend>) -> String {
    let buf = t.backend().buffer();
    let area = buf.area();
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn centering_leaves_the_same_margin_on_both_sides() {
    let area = ratatui::layout::Rect::new(0, 0, 100, 40);
    let r = centered(area, 40, 10);
    assert_eq!(r.width, 40);
    assert_eq!(r.height, 10);
    assert_eq!(r.x, 30);
    assert_eq!(r.y, 15);
}

#[test]
fn the_confirmation_modal_draws_title_and_body() {
    let modal = Modal::Confirm {
        title: "Move to Trash".into(),
        body: vec!["target/  (1.1 GB)".into()],
        action: PendingAction::Trash(vec![]),
        severity: Severity::Warn,
    };
    let mut t = Terminal::new(TestBackend::new(70, 20)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = text(&t);
    assert!(out.contains("Move to Trash"));
    assert!(out.contains("target/  (1.1 GB)"));
    assert!(out.contains("enter"), "it reminds you how to confirm: {out}");
}

#[test]
fn the_input_modal_shows_the_cursor_inside_the_text() {
    let modal = Modal::Input {
        title: "Rename".into(),
        buffer: "Cargo.toml".into(),
        cursor: 5,
        action: PendingAction::Rename("/x/Cargo.toml".into()),
    };
    let mut t = Terminal::new(TestBackend::new(70, 20)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = text(&t);
    assert!(out.contains("Rename"));
    assert!(out.contains("Cargo"));
    assert!(out.contains('█'), "the cursor is visible: {out}");
}

#[test]
fn permanent_deletion_asks_for_the_name_to_be_typed() {
    let modal = Modal::TypeToConfirm {
        title: "PERMANENT deletion".into(),
        body: vec!["target/  (1.1 GB)".into()],
        expected: "target".into(),
        buffer: "tar".into(),
        action: PendingAction::DeletePermanent(vec![]),
    };
    let mut t = Terminal::new(TestBackend::new(70, 20)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = text(&t);
    assert!(out.contains("PERMANENT"));
    assert!(out.contains("target"), "it says what has to be typed: {out}");
}

/// The safety gap closed by task 15: with several items marked, permanent
/// deletion showed a count but never the names of what it was about to
/// destroy. Now the dialog has to show every name, just like the Trash one
/// already did.
#[test]
fn permanent_deletion_of_several_names_every_item_on_screen() {
    let modal = Modal::TypeToConfirm {
        title: "PERMANENT deletion of 3 items".into(),
        body: vec![
            "foto-vacaciones.jpg  (2.3 MB)".into(),
            "informe-final.pdf  (480 KB)".into(),
            "proyecto-viejo/  (1.1 GB)".into(),
        ],
        expected: "delete".into(),
        buffer: String::new(),
        action: PendingAction::DeletePermanent(vec![]),
    };
    let mut t = Terminal::new(TestBackend::new(70, 20)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = text(&t);
    assert!(out.contains("foto-vacaciones.jpg"), "it names the first one: {out}");
    assert!(out.contains("2.3 MB"), "and its size: {out}");
    assert!(out.contains("informe-final.pdf"), "it names the second one: {out}");
    assert!(out.contains("proyecto-viejo/"), "it names the third one: {out}");
    assert!(out.contains("1.1 GB"), "and the size of the third one: {out}");
}

/// When there are too many to fit, the list gets cut short but says so: never
/// in silence. `App::describe` already produces this final line; what is
/// checked here is that it also makes it to the screen.
#[test]
fn permanent_deletion_of_many_says_how_many_are_left_out_of_the_list() {
    let mut body: Vec<String> = (0..12).map(|i| format!("archivo-{i:02}.txt  (1 B)")).collect();
    body.push("… and 8 more".into());
    let modal = Modal::TypeToConfirm {
        title: "PERMANENT deletion of 20 items".into(),
        body,
        expected: "delete".into(),
        buffer: String::new(),
        action: PendingAction::DeletePermanent(vec![]),
    };
    let mut t = Terminal::new(TestBackend::new(70, 30)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = text(&t);
    assert!(
        out.contains("… and 8 more"),
        "it says how many are left out, it does not keep quiet about them: {out}"
    );
}

// A terminal of 90×25 is an ordinary one, and the whole help has to fit in it:
// the box is as tall as the table plus its border, so growing the table pushes
// the bottom of the box past the screen and `draw_modal` clips it —in silence,
// which is the part that hurts—. It already happened once, when the height was
// computed over logical lines instead of over the rows `Wrap` was going to
// need, and what got left out was the end of the table: the row that tells the
// Trash apart from irreversible deletion, and the one saying how to quit.
//
// Both ends are watched over here: "delete forever", in the middle of the
// table, and the last row of all, "q ^c quit". Adding a section without
// looking at this assertion is exactly how something gets pushed out of the
// box again.
#[test]
fn the_help_fits_whole_in_a_normal_terminal() {
    let mut t = Terminal::new(TestBackend::new(90, 25)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &Modal::Help)).unwrap();

    let out = text(&t);
    assert!(out.contains("delete forever"), "the help got cut short: {out}");
    assert!(out.contains("^c"), "the last line of the help fell outside the box: {out}");
    assert!(out.contains("quit"), "the last line of the help fell outside the box: {out}");
}

/// The table is read by looking for a heading, not by reading it end to end:
/// the six of them are what turns a list of twenty-four keys into something
/// you can scan. If one is missing, its keys are still there but nobody is
/// going to find them.
#[test]
fn the_help_shows_its_six_sections() {
    let mut t = Terminal::new(TestBackend::new(90, 25)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &Modal::Help)).unwrap();

    let out = text(&t);
    for section in ["MOVE", "FILES", "FIND", "SELECT", "VIEW", "APP"] {
        assert!(out.contains(section), "the \"{section}\" section is missing: {out}");
    }
}

/// The alignment of the table —which key goes with which action— is drawn by
/// the column widths, and `Wrap` splitting a row in two undoes it: that is
/// what the previous help, padded by hand with spaces, did on screen. So no
/// row may be wider than the inside of the box, which is the width of the
/// modal minus its two border columns and its two padding ones. Measured in
/// screen columns, not in bytes.
#[test]
fn no_row_of_the_help_is_wider_than_the_inside_of_the_box() {
    let inner = usize::from(MODAL_WIDTH_HELP - 4);
    for line in help_lines() {
        let row: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        let width = row.width();
        assert!(
            width <= inner,
            "the row \"{row}\" takes up {width} columns and only {inner} fit inside the box: \
             `Wrap` is going to split it and the alignment falls apart"
        );
    }
}

// A really narrow and short terminal has no room for the full text: it has to
// clip without panicking, not pretend that it fits.
#[test]
fn the_help_degrades_without_panicking_in_a_tiny_terminal() {
    let mut t = Terminal::new(TestBackend::new(20, 6)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &Modal::Help)).unwrap();

    let out = text(&t);
    assert!(
        out.contains("Shortcuts"),
        "the title has to show even if the rest does not fit: {out}"
    );
}

// `total` is measured with `tree_bytes` before the copy starts; if a file grows
// in the meantime, `done` can end up exceeding `total`. Without a cap, the
// percentage goes past 100 and "░".repeat(40 - filled) panics from `usize`
// underflow as soon as `done` exceeds `total` by more than about 3%.
#[test]
fn the_progress_does_not_panic_if_done_exceeds_total() {
    let modal = Modal::Progress { label: "Copying".into(), done: 1050, total: 1000 };
    let mut t = Terminal::new(TestBackend::new(70, 20)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &modal)).unwrap();

    let out = text(&t);
    assert!(out.contains("100%"), "the percentage caps at 100, it does not keep climbing: {out}");
}
