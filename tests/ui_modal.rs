use ratatui::Terminal;
use ratatui::backend::TestBackend;
use unicode_width::UnicodeWidthStr;

use fm::app::{Modal, PendingAction, Severity};
use fm::config::{HELP_KEY_WIDTH, MODAL_WIDTH_HELP};
use fm::ui::modal::{centered, help_lines, render_modal};
use fm::ui::theme::SPINNER;

fn text(t: &Terminal<TestBackend>) -> String {
    let buf = t.backend().buffer();
    let area = buf.area();
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Draws `modal` on a terminal of its own and returns what came out. A fresh
/// backend per draw and not a reused one: `render_modal` only wipes the
/// rectangle of the box, so a second draw over the same terminal leaves the
/// borders of the first one lying around and a test comparing two renders would
/// be reading both at once.
fn render(w: u16, h: u16, modal: &Modal) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| render_modal(f, f.area(), modal)).unwrap();
    text(&t)
}

/// How many rows the drawn box takes up, corner to corner. A box that is taller
/// than its twin is a box whose text needed more rows than the one it was
/// given.
fn box_height(out: &str) -> usize {
    let top = out.lines().position(|l| l.contains('╭')).expect("the box has no top border");
    let bottom = out.lines().position(|l| l.contains('╰')).expect("the box has no bottom border");
    bottom - top + 1
}

/// A key and its action as one rendered row: the key padded out to its column
/// and the action right behind it. Looking for this instead of for the two
/// pieces apart is what proves they came out on the same row, which is the
/// only thing the table has to say.
fn help_row(key: &str, action: &str) -> String {
    format!("{key}{}{action}", " ".repeat(HELP_KEY_WIDTH - key.width()))
}

/// The same idea for the choice dialog: its key column is four wide and the key
/// is always a single character, so three blanks separate the two.
fn choice_row(key: char, action: &str) -> String {
    format!("{key}   {action}")
}

/// Which screen column `needle` starts at inside `line`, counted in characters
/// and not in bytes: the border of the box is drawn with multi-byte glyphs, and
/// a byte offset would place every column two or three positions too far right.
fn column_of(line: &str, needle: &str) -> usize {
    let byte = line.find(needle).expect("the row does not contain what was looked for");
    line[..byte].chars().count()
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

/// The dialog `T` and `C` open is settled with a single keystroke, so every
/// option has to come out with the key that picks it on the same row: a box
/// listing "split right" without saying anywhere that `l` is what asks for it
/// is a riddle and not a choice. `esc` gets its own line for the same reason —
/// backing out has to be as easy to find as going ahead.
#[test]
fn the_choice_modal_draws_every_option_with_the_key_that_picks_it() {
    let modal = Modal::Choice {
        title: "Open terminal here".into(),
        options: vec![
            ('t', "new tab".into()),
            ('l', "split right".into()),
            ('j', "split down".into()),
        ],
        picked: None,
        action: PendingAction::OpenTerminal { dir: "/x".into(), command: None },
    };
    let out = render(70, 20, &modal);

    assert!(out.contains("Open terminal here"), "the title says what is being asked: {out}");
    for (key, action) in [('t', "new tab"), ('l', "split right"), ('j', "split down")] {
        assert!(
            out.contains(&choice_row(key, action)),
            "\"{key}\" and \"{action}\" do not come out on the same row: {out}"
        );
    }
    assert!(out.contains("esc cancel"), "it says how to back out: {out}");
    // Every other dialog in the application is accepted with Enter and this one
    // is not: the key that picks is the key that confirms. Offering an Enter
    // that does nothing would be one more thing to try before finding that out.
    assert!(!out.contains("enter confirm"), "it offers an Enter that does nothing: {out}");
}

/// What is on screen while a command runs is the whole of what is known about
/// it: the shell says nothing about how far along it is, so the box has to
/// carry the command being waited on —or there is no telling which one it is—
/// and the way to stop it.
#[test]
fn the_running_modal_shows_the_command_it_is_waiting_on() {
    let out = render(70, 20, &Modal::Running { command: "cargo test --all".into(), frames: 0 });

    assert!(out.contains("Running"), "the title says what is going on: {out}");
    assert!(out.contains("cargo test --all"), "and the command is there, whole: {out}");
    assert!(out.contains(SPINNER[0]), "the spinner is drawn: {out}");
    assert!(out.contains("esc cancel"), "and it says the command can be stopped: {out}");
}

/// The spinner is the only thing on that box that moves, and a still one reads
/// exactly like a hung application — which is the misreading the box exists to
/// prevent.
#[test]
fn the_spinner_of_a_running_command_turns_with_the_frames() {
    let draw =
        |frames: usize| render(70, 20, &Modal::Running { command: "sleep 30".into(), frames });

    // `frames` is the only thing that differs between these two draws, so if
    // the screen comes out the same the tick is counting for nothing.
    assert_ne!(draw(0), draw(3), "the spinner does not move when `frames` advances");

    // And it has to keep turning after the tenth frame: `frames` only ever
    // grows, and an index walking off the end of `SPINNER` would panic on
    // whoever is waiting for their command, not on this suite.
    let several_turns = SPINNER.len() * 4 + 2;
    assert_eq!(draw(2), draw(several_turns), "the spinner does not come back round");
}

/// A command is as long as whoever typed it wanted it to be —a pipeline, a
/// `find` with a dozen flags— and left to `Wrap` it would spread over four rows
/// and make the box taller for as long as it runs, moving under the eyes of the
/// person waiting for it to end. So it is cut to the row it has, and the cut is
/// said with an ellipsis instead of stopping mid-flag as if that were all there
/// was to it.
#[test]
fn a_command_too_long_for_the_box_is_cut_instead_of_making_it_grow() {
    let short = render(70, 20, &Modal::Running { command: "ls".into(), frames: 0 });
    let long = render(
        70,
        20,
        &Modal::Running {
            command: format!("cargo build --release {}", "--a-very-long-flag ".repeat(20)),
            frames: 0,
        },
    );

    assert_eq!(
        box_height(&long),
        box_height(&short),
        "a long command grew the box from {} rows to {}: {long}",
        box_height(&short),
        box_height(&long)
    );
    assert!(
        long.contains("cargo build --release"),
        "the head of the command —the part that says which one it is— did not survive: {long}"
    );
    assert!(long.contains('…'), "the command was cut without saying so: {long}");
}

// A terminal of 90×25 is an ordinary one, and the whole help has to fit in it:
// the box is as tall as the table plus its border, so growing the table pushes
// the bottom of the box past the screen and `draw_modal` clips it —in silence,
// which is the part that hurts—. It already happened once, when the height was
// computed over logical lines instead of over the rows `Wrap` was going to
// need, and what got left out was the end of the table: the row that tells the
// Trash apart from irreversible deletion, and the one saying how to quit.
//
// Every row is checked and not just the two ends: what got clipped last time
// was the tail of the table, but the row that runs out of room next is whichever
// one a new section pushes over the edge, and only looking at all of them finds
// it. "delete forever" —the middle— and "q ^c quit" —the very last— are still
// named on their own, because those two are what got lost the first time and a
// failure that says so by name is worth more than one that says a row is
// missing.
//
// There is no room left over: the table is twenty-one rows and the box holds
// exactly twenty-one at this size, so one more row and the last one is gone
// again. `the_help_table_leaves_no_room_to_spare_in_a_normal_terminal` measures
// that margin.
#[test]
fn the_help_fits_whole_in_a_normal_terminal() {
    let out = render(90, 25, &Modal::Help);

    for line in help_lines() {
        let row: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        if row.trim().is_empty() {
            continue;
        }
        assert!(out.contains(&row), "the row \"{row}\" did not make it onto the screen: {out}");
    }
    assert!(
        out.contains(&help_row("D", "delete forever")),
        "the help got cut short in the middle: {out}"
    );
    assert!(
        out.contains(&help_row("q  ^c", "quit")),
        "the last row of the help fell outside the box: {out}"
    );
}

/// The margin, measured against the box that actually gets drawn instead of
/// against the formula in `draw_modal`, which is the part that can be wrong.
/// The table has grown until it fills the box to the last row, so the next
/// person to add a shortcut gets a number in their face —how many rows the
/// table needs and how many fit— rather than a silently clipped "q ^c quit",
/// which is how this went unnoticed the first time.
#[test]
fn the_help_table_leaves_no_room_to_spare_in_a_normal_terminal() {
    let out = render(90, 25, &Modal::Help);

    let inside = box_height(&out) - 2; // the two border rows are not the table
    let rows = help_lines().len();
    assert!(
        rows <= inside,
        "the table is {rows} rows and only {inside} fit inside the box at 90×25: \
         the last {} would be clipped without a word. Shorten a section or take a row \
         out before adding another one.\n{out}",
        rows - inside
    );
}

/// The three keys this branch adds are announced by the same table as the rest:
/// a key nobody can find is a key that does not exist. And they are looked for
/// as a whole row, key and action together, because a table that says "y" in
/// one place and "copy to clipboard" in another says nothing.
#[test]
fn the_help_announces_the_three_new_keys() {
    let mut t = Terminal::new(TestBackend::new(90, 25)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &Modal::Help)).unwrap();

    let out = text(&t);
    let new_keys = [("A", "new folder"), ("y", "copy to clipboard"), ("C", "Claude Code here")];
    for (key, action) in new_keys {
        assert!(
            out.contains(&help_row(key, action)),
            "\"{key}\" and \"{action}\" do not come out on the same row: {out}"
        );
    }
}

/// `t` stopped opening a terminal —it runs a command inside `fm` now— and the
/// tab moved to `T`. This table is the only place that says so, so the three
/// rows are looked for whole, key and action together: a table that still read
/// "t  terminal here" would go on sending everyone to the key that no longer
/// does it, and one that says "t" in one place and "run command" in another
/// says nothing at all.
#[test]
fn the_help_announces_the_command_key_and_the_two_terminal_ones() {
    let out = render(90, 25, &Modal::Help);

    for (key, action) in [("t", "run command"), ("T", "terminal here"), ("C", "Claude Code here")] {
        assert!(
            out.contains(&help_row(key, action)),
            "\"{key}\" and \"{action}\" do not come out on the same row: {out}"
        );
    }
}

/// "FILES" has eight rows against the six of "MOVE", so its last two are drawn
/// with an empty left half —a case the table had never been through before
/// this branch—. The action of those two has to land on the same column as the
/// six above them: dropped back to the start of the row they would read as
/// rows of "MOVE" with a very long key, and the two columns would stop meaning
/// anything.
#[test]
fn the_rows_with_an_empty_left_half_stay_in_their_column() {
    let mut t = Terminal::new(TestBackend::new(90, 25)).unwrap();
    t.draw(|f| render_modal(f, f.area(), &Modal::Help)).unwrap();
    let out = text(&t);

    // The whole cell is what gets looked for, key included, and not the action
    // on its own: "cut" also reads inside the "Shortcuts" of the title, and the
    // column that came back was the title's.
    let files = [
        ("a", "new file"),
        ("A", "new folder"),
        ("r", "rename"),
        ("y", "copy to clipboard"),
        ("x", "cut"),
        ("p", "paste here"),
        ("d", "move to Trash"),
        ("D", "delete forever"),
    ];
    let columns: Vec<(&str, usize)> = files
        .iter()
        .map(|(key, action)| {
            let cell = help_row(key, action);
            let row = out
                .lines()
                .find(|l| l.contains(&cell))
                .unwrap_or_else(|| panic!("the \"{action}\" row is not on screen: {out}"));
            (*action, column_of(row, &cell))
        })
        .collect();

    let (_, first) = columns[0];
    for (action, column) in &columns {
        assert_eq!(
            *column, first,
            "\"{action}\" starts at column {column} and \"new file\" at {first}: \
             the right-hand column of the table is no longer a column"
        );
    }
}

/// Trailing blanks are width that `Wrap` counts with nothing in it to read: a
/// row padded past its last word is a row that much closer to being split in
/// two, which is the one thing this table cannot afford.
#[test]
fn no_row_of_the_help_ends_in_a_blank() {
    for line in help_lines() {
        let row: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(
            !row.ends_with(' '),
            "the row \"{row}\" ends in a blank: width that `Wrap` counts and nobody reads"
        );
    }
}

/// The table is read by looking for a heading, not by reading it end to end:
/// the six of them are what turns a list of twenty-seven keys into something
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
