use std::fs;

use crossbeam_channel::unbounded;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;

use fm::app::{App, Modal, Mode, Severity};

fn text(t: &Terminal<TestBackend>) -> String {
    let buf = t.backend().buffer();
    let area = buf.area();
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn shows_the_item_count_and_the_sort_mode() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();
    fs::write(d.path().join("b.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();

    let out = text(&t);
    assert!(out.contains("2 items"), "{out}");
    assert!(out.contains("name"), "the active sort criterion: {out}");
}

#[test]
fn the_toast_replaces_the_shortcuts_while_it_is_alive() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.toast("3 moved, 1 failed", Severity::Warn);

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    assert!(text(&t).contains("3 moved, 1 failed"));
}

/// While a file operation is in progress there is nothing to confirm or to
/// cancel (`Modal::Progress` answers neither `enter` nor `esc`: see
/// `App::on_key_modal`), so the hint in the status bar cannot go on promising
/// what the key itself does not do.
#[test]
fn during_an_operation_in_progress_it_promises_neither_confirm_nor_cancel() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.mode = Mode::Modal(Modal::Progress { label: "Moving 1 item…".to_string(), done: 0, total: 0 });

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = text(&t);
    assert!(!out.contains("confirm"), "there is nothing to confirm yet: {out}");
    assert!(!out.contains("cancel"), "nor anything to cancel: {out}");
}

/// The other half of the previous hint: what the bar cannot do is keep quiet
/// about the one thing that does answer. With the progress bar up the
/// application looks hung, and whoever does not know that `q` still answers
/// kills the process from another terminal — which is exactly what was fixed by
/// allowing quitting during an operation. Saying it only in the README is no
/// good: nobody is going to read it while staring at a copy that is not moving.
#[test]
fn during_an_operation_in_progress_it_says_that_q_quits() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.mode = Mode::Modal(Modal::Progress {
        label: "Moving 1 item…".to_string(),
        done: 0,
        total: 0,
    });

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = text(&t);
    assert!(out.contains("q quit"), "the bar has to say that `q` quits: {out}");
}

/// And the hint cannot stop halfway through. Quitting with an operation in
/// progress kills the thread on the spot: if it was copying between volumes, a
/// truncated file or a half-copied folder is left at the destination, because
/// the cleanup that normally removes them never gets to run. That is decided by
/// the user right here, looking at the bar, not reading the README, so the bar
/// has to say it before they press the key.
#[test]
fn during_an_operation_in_progress_it_warns_that_quitting_leaves_the_work_half_done() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.mode = Mode::Modal(Modal::Progress {
        label: "Moving 1 item…".to_string(),
        done: 0,
        total: 0,
    });

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = text(&t);
    assert!(
        out.contains("half-done"),
        "quitting is not a clean stop and the bar has to warn about it: {out}"
    );
}

#[test]
fn it_says_how_many_are_marked() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("a.txt"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.marks.insert(d.path().join("a.txt"));

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    assert!(text(&t).contains("1 marked"));
}
