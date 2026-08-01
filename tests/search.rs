//! Task 13 — "Wiring up the search".
//!
//! A single key, `/`; what gets typed decides the scope, because the `*`
//! prefix turns it recursive. The first four tests are the brief's; the ones
//! that follow watch over the two properties that really matter: that the
//! subtree is walked **only once** per search session, and that `Esc` really
//! cancels and gives the middle column back the way it was.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, unbounded};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use fm::app::{App, Mode, SearchResults};
use fm::event::AppEvent;
use fm::fs::search::Query;
use fm::ui::preview::Preview;

fn key(c: char) -> AppEvent {
    AppEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}
fn special(k: KeyCode) -> AppEvent {
    AppEvent::Key(KeyEvent::new(k, KeyModifiers::NONE))
}

fn tree() -> TempDir {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("Cargo.toml"), b"x").unwrap();
    fs::write(d.path().join("README.md"), b"x").unwrap();
    fs::create_dir_all(d.path().join("sub")).unwrap();
    fs::write(d.path().join("sub/carga.rs"), b"x").unwrap();
    d
}

#[test]
fn the_slash_filters_the_current_folder_on_the_fly() {
    let d = tree();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let before = app.filtered.len();

    app.on_event(special(KeyCode::Char('/')));
    assert!(matches!(app.mode, Mode::Search { .. }));
    for c in "carg".chars() {
        app.on_event(key(c));
    }
    assert!(app.filtered.len() < before);
    assert_eq!(app.entries[app.filtered[0]].name, "Cargo.toml");
}

#[test]
fn escape_cancels_and_restores_the_full_listing() {
    let d = tree();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    let before = app.filtered.len();

    app.on_event(special(KeyCode::Char('/')));
    for c in "carg".chars() {
        app.on_event(key(c));
    }
    app.on_event(special(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.filtered.len(), before);
}

#[test]
fn a_leading_asterisk_turns_on_the_recursive_mode() {
    let d = tree();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(special(KeyCode::Char('/')));
    app.on_event(key('*'));
    app.on_event(key('c'));

    match &app.mode {
        Mode::Search { query, .. } => {
            assert!(query.is_recursive());
            assert_eq!(query.pattern(), "c");
        }
        _ => panic!("it should still be in search mode"),
    }
    assert!(app.search.is_some(), "there is a recursive walk under way");
}

#[test]
fn enter_accepts_the_filter_and_leaves_the_query_for_n() {
    let d = tree();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(special(KeyCode::Char('/')));
    for c in "carg".chars() {
        app.on_event(key(c));
    }
    app.on_event(special(KeyCode::Enter));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.last_query.as_deref(), Some("carg"));
    assert_eq!(app.selected().unwrap().name, "Cargo.toml");
}

// ---------------------------------------------------------------------------
// Beyond the brief: the properties that break in silence.
// ---------------------------------------------------------------------------

/// Hands the application everything that comes down the channel until the
/// recursive walk declares itself finished.
fn drain_until_done(app: &mut App, rx: &Receiver<AppEvent>) {
    loop {
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(AppEvent::SearchBatch { paths, done, truncated }) => {
                app.on_event(AppEvent::SearchBatch { paths, done, truncated });
                if done {
                    return;
                }
            }
            // The sizes of the visible folders travel down the same channel.
            Ok(other) => {
                app.on_event(other);
            }
            Err(_) => panic!("the recursive walk never finished"),
        }
    }
}

/// Waits up to `budget` for a search batch to show up on the channel,
/// discarding the folder sizes along the way. Every walk emits at least one
/// batch —the last one is sent by its collector even if it comes back empty—,
/// so a `false` here means nobody has walked the disk again.
fn any_batch_arrives(rx: &Receiver<AppEvent>, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return false;
        }
        match rx.recv_timeout(remaining) {
            Ok(AppEvent::SearchBatch { .. }) => return true,
            Ok(_) => continue,
            Err(_) => return false,
        }
    }
}

fn collected(app: &App) -> Vec<PathBuf> {
    match &app.mode {
        Mode::Search { results, .. } => results.paths.clone(),
        _ => panic!("it is not in search mode"),
    }
}

fn results(app: &App) -> Vec<PathBuf> {
    match &app.mode {
        Mode::Search { results, .. } => results.ranked.clone(),
        _ => panic!("it is not in search mode"),
    }
}

fn text(t: &Terminal<TestBackend>) -> String {
    let buf = t.backend().buffer();
    let area = buf.area();
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The property that holds up the whole recursive search: the disk is walked
/// **once** per session. Typing on rescores in memory what has already been
/// collected; were it not so, every key would relaunch a walk over a folder
/// that may hold a hundred thousand files.
#[test]
fn the_subtree_is_walked_only_once_per_search_session() {
    let d = tree();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(special(KeyCode::Char('/')));
    app.on_event(key('*'));
    drain_until_done(&mut app, &rx);

    let before = collected(&app);
    assert!(
        before.iter().any(|p| p.ends_with("sub/carga.rs")),
        "the walk goes down into the subfolders: {before:?}"
    );

    // From here on, every key should only rescore in memory.
    for c in "carg".chars() {
        app.on_event(key(c));
    }
    // Half a second is more slack than enough for a walk relaunched over these
    // four paths to have left its batch on the channel.
    assert!(
        !any_batch_arrives(&rx, Duration::from_millis(500)),
        "typing cannot relaunch the walk over the disk"
    );
    let after = collected(&app);
    assert_eq!(after, before, "what was collected does not change: nothing has been walked again");
    let unique: HashSet<&PathBuf> = after.iter().collect();
    assert_eq!(unique.len(), after.len(), "no duplicated paths: there was a single walk");

    // And the refiltering in memory really does narrow things down.
    let ranked = results(&app);
    assert!(ranked.iter().any(|p| p.ends_with("Cargo.toml")), "{ranked:?}");
    assert!(ranked.iter().any(|p| p.ends_with("sub/carga.rs")), "{ranked:?}");
    assert!(!ranked.iter().any(|p| p.ends_with("README.md")), "{ranked:?}");
}

/// The other half: an abandoned walk cannot be left spinning the disk
/// —dropping the `RecursiveSearch` raises its cancellation flag—, and the
/// middle column has to go back to exactly the way it was.
#[test]
fn escape_cancels_the_walk_and_gives_the_column_back_the_way_it_was() {
    let d = tree();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(key('j')); // the cursor is not on the first row
    let filtered_before = app.filtered.clone();
    let cursor_before = app.cursor;
    let selected_name = app.selected().unwrap().name.clone();

    app.on_event(special(KeyCode::Char('/')));
    for c in "*carg".chars() {
        app.on_event(key(c));
    }
    assert!(app.search.is_some(), "the walk is under way");

    app.on_event(special(KeyCode::Esc));

    assert!(matches!(app.mode, Mode::Normal));
    assert!(app.search.is_none(), "no walk is left alive after cancelling");
    assert_eq!(app.filtered, filtered_before, "the listing comes back exactly as it was");
    assert_eq!(app.cursor, cursor_before, "and the cursor with it");
    assert_eq!(app.selected().unwrap().name, selected_name);

    // A straggling batch from the walk that was already cancelled touches nothing.
    app.on_event(AppEvent::SearchBatch {
        paths: vec![d.path().join("sub")],
        done: true,
        truncated: false,
    });
    assert_eq!(app.filtered, filtered_before);
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn enter_on_a_recursive_result_navigates_to_its_folder() {
    let d = tree();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.open_files = false;

    app.on_event(special(KeyCode::Char('/')));
    for c in "*carga".chars() {
        app.on_event(key(c));
    }
    drain_until_done(&mut app, &rx);
    assert_eq!(results(&app).len(), 1, "only sub/carga.rs matches \"carga\"");

    app.on_event(special(KeyCode::Enter));

    assert!(matches!(app.mode, Mode::Normal));
    assert_eq!(app.cwd, d.path().join("sub"), "navigates to the folder holding the result");
    assert_eq!(app.selected().unwrap().name, "carga.rs", "with the cursor placed on it");
    assert!(app.search.is_none(), "accepting also shuts the walk down");
}

/// Typing narrows things down and the arrows choose: without them, `Enter`
/// could only open the first result in the list.
#[test]
fn the_arrows_choose_among_the_recursive_results() {
    let d = tree();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.open_files = false;

    app.on_event(special(KeyCode::Char('/')));
    for c in "*carg".chars() {
        app.on_event(key(c));
    }
    drain_until_done(&mut app, &rx);
    let ranked = results(&app);
    assert_eq!(ranked.len(), 2, "Cargo.toml and sub/carga.rs");
    let second = ranked[1].clone();

    app.on_event(special(KeyCode::Down));

    // What is chosen is also what is seen highlighted in the column.
    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    assert_eq!(app.list_state.selected(), Some(1), "the highlight follows the results cursor");

    app.on_event(special(KeyCode::Enter));
    assert_eq!(app.cwd, second.parent().unwrap(), "enter opens the chosen result, not the first");
    assert_eq!(
        app.selected().unwrap().path,
        second,
        "and the cursor ends up on it"
    );
}

/// A known limitation closed in task 15: the preview lived off
/// `App::selected()`, which reads `filtered`/`cursor` —the normal listing—,
/// and a recursive search keeps its own separate cursor over `results.ranked`.
/// The result was a preview frozen on whatever was there before opening the
/// search box, which neither appeared when the first result arrived nor moved
/// with the arrows.
#[test]
fn the_preview_follows_the_selection_in_recursive_results() {
    let d = TempDir::new().unwrap();
    fs::write(d.path().join("target-a.txt"), b"contenido-A-unico").unwrap();
    fs::create_dir_all(d.path().join("sub")).unwrap();
    fs::write(d.path().join("sub/target-b.txt"), b"contenido-B-unico").unwrap();

    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.open_files = false;

    app.on_event(special(KeyCode::Char('/')));
    for c in "*target".chars() {
        app.on_event(key(c));
    }
    drain_until_done(&mut app, &rx);
    let ranked = results(&app);
    assert_eq!(ranked.len(), 2, "both target-*.txt should match: {ranked:?}");
    let content = |p: &PathBuf| fs::read_to_string(p).unwrap();

    // Without touching another key: as soon as the debounce settles, the
    // preview already has to show the first result, not stay frozen on
    // whatever was there before opening the search box.
    thread::sleep(Duration::from_millis(200));
    app.on_event(AppEvent::Tick);
    match &app.preview {
        Preview::Text(v) => assert!(
            v.iter().any(|l| l.contains(&content(&ranked[0]))),
            "the preview should already be showing the first result ({:?}): {v:?}",
            ranked[0]
        ),
        other => panic!("the text of the first result was expected: {other:?}"),
    }

    // Going down to the second result has to change the preview with it.
    app.on_event(special(KeyCode::Down));
    thread::sleep(Duration::from_millis(200));
    app.on_event(AppEvent::Tick);
    match &app.preview {
        Preview::Text(v) => assert!(
            v.iter().any(|l| l.contains(&content(&ranked[1]))),
            "the preview should have followed the cursor to the second result ({:?}): {v:?}",
            ranked[1]
        ),
        other => panic!("the text of the second result was expected: {other:?}"),
    }
}

#[test]
fn n_and_capital_n_walk_the_matches_without_reopening_the_search_box() {
    let d = TempDir::new().unwrap();
    for n in ["nota-1.txt", "nota-2.txt", "nota-3.txt", "otro.md"] {
        fs::write(d.path().join(n), b"x").unwrap();
    }
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(special(KeyCode::Char('/')));
    for c in "nota".chars() {
        app.on_event(key(c));
    }
    app.on_event(special(KeyCode::Enter));
    assert_eq!(app.filtered.len(), 3, "the filter is kept after accepting");

    let first = app.selected().unwrap().name.clone();
    let mut seen = vec![first.clone()];
    for _ in 0..2 {
        app.on_event(key('n'));
        assert!(matches!(app.mode, Mode::Normal), "`n` does not reopen the search box");
        seen.push(app.selected().unwrap().name.clone());
    }
    let distinct: HashSet<&String> = seen.iter().collect();
    assert_eq!(distinct.len(), 3, "`n` visits the three matches: {seen:?}");

    app.on_event(key('n'));
    assert_eq!(app.selected().unwrap().name, first, "`n` wraps around at the end");
    app.on_event(key('N'));
    assert_eq!(app.selected().unwrap().name, seen[2], "`N` goes backwards");
}

/// The accepted filter lasts until the folder changes, and that includes
/// surviving a resort: `s` resorts, but so does any size that arrives late, on
/// its own, while the sort by size is on, and losing the filter without having
/// touched a key would be inexplicable.
#[test]
fn resorting_does_not_wipe_out_the_accepted_filter() {
    let d = TempDir::new().unwrap();
    for (n, bytes) in [("nota-1.txt", 1usize), ("nota-2.txt", 100), ("nota-3.txt", 10)] {
        fs::write(d.path().join(n), vec![b'x'; bytes]).unwrap();
    }
    fs::write(d.path().join("otro.md"), b"x").unwrap();

    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.on_event(special(KeyCode::Char('/')));
    for c in "nota".chars() {
        app.on_event(key(c));
    }
    app.on_event(special(KeyCode::Enter));
    let under_the_cursor = app.selected().unwrap().name.clone();

    app.on_event(key('s')); // name → size

    let visible: Vec<&str> =
        app.filtered.iter().map(|i| app.entries[*i].name.as_str()).collect();
    assert_eq!(
        visible,
        vec!["nota-2.txt", "nota-3.txt", "nota-1.txt"],
        "the filter is still on and gets resorted with the new criterion"
    );
    assert_eq!(app.selected().unwrap().name, under_the_cursor, "and the cursor follows its item");
}

#[test]
fn changing_folder_forgets_the_query() {
    let d = tree();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.open_files = false;

    app.on_event(special(KeyCode::Char('/')));
    for c in "carg".chars() {
        app.on_event(key(c));
    }
    app.on_event(special(KeyCode::Enter));
    assert!(app.last_query.is_some());

    app.on_event(key('h')); // up to the parent folder
    assert!(app.last_query.is_none(), "the query is forgotten when the folder changes");
    assert_eq!(app.filtered.len(), app.entries.len(), "and the filter with it");
}

// ---------------------------------------------------------------------------
// What is seen while searching.
// ---------------------------------------------------------------------------

#[test]
fn the_search_box_shows_what_is_being_typed() {
    let d = tree();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(special(KeyCode::Char('/')));
    for c in "carg".chars() {
        app.on_event(key(c));
    }

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = text(&t);
    assert!(out.contains("/carg"), "the input line shows the query:\n{out}");
    // The whole hint and not just "esc cancel": the loose fragment also fitted
    // inside the old "esc cancelar", and a test that passes just the same with
    // the old text checks nothing.
    assert!(out.contains("enter accept · esc cancel"), "and the search mode shortcuts:\n{out}");
}

#[test]
fn in_recursive_mode_the_middle_column_lists_the_results_with_their_count() {
    let d = tree();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(special(KeyCode::Char('/')));
    for c in "*carg".chars() {
        app.on_event(key(c));
    }
    drain_until_done(&mut app, &rx);

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = text(&t);
    assert!(
        out.contains("sub/carga.rs"),
        "the middle column lists the results from the subtree:\n{out}"
    );
    assert!(out.contains("2 results"), "the header says how many there are:\n{out}");
    assert!(!out.contains("README.md"), "what does not match is not listed:\n{out}");
}

/// The results column is a new piece of drawing, with its own width
/// arithmetic: it is held to the same bar as the three normal columns.
#[test]
fn no_terminal_width_overflows_a_row_while_searching() {
    let d = tree();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(special(KeyCode::Char('/')));
    for c in "*carg".chars() {
        app.on_event(key(c));
    }
    drain_until_done(&mut app, &rx);

    for width in [1u16, 3, 8, 15, 22, 33, 60, 100] {
        let mut t = Terminal::new(TestBackend::new(width, 8)).unwrap();
        t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
        for l in text(&t).lines() {
            assert_eq!(l.chars().count(), width as usize, "width={width}: a row overflowed");
        }
    }
}

/// Every batch that arrived rescored the **whole** accumulated vector on the
/// event loop thread: some 98 batches in a walk over 200,000 paths, and each
/// pass allocates a `String` and computes a fuzzy score per path. That is ~10
/// million scores blocking the interface, and it spent on the ranker exactly
/// the smoothness that the walk in the background buys. Now a batch only marks
/// the rescoring as pending and the `Tick` resolves it, just like the preview;
/// the last batch does do it on the spot, because it is the one the user is
/// waiting for.
#[test]
fn the_intermediate_batches_do_not_rescore_on_the_spot() {
    let d = tree();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    // Recursive mode without launching any walk: the batches are put in by the test.
    app.mode = Mode::Search {
        query: Query::new("*carg"),
        results: SearchResults::default(),
        cursor: 0,
    };

    app.on_event(AppEvent::SearchBatch {
        paths: vec![d.path().join("Cargo.toml")],
        done: false,
        truncated: false,
    });
    assert!(
        results(&app).is_empty(),
        "an intermediate batch cannot rescore the accumulated paths on the spot"
    );
    assert_eq!(collected(&app).len(), 1, "but it does keep what it brings");

    app.on_event(AppEvent::Tick);
    assert_eq!(results(&app).len(), 1, "the tick resolves the pending rescoring");

    // And the last batch does not wait for any tick: it is the final result.
    app.on_event(AppEvent::SearchBatch {
        paths: vec![d.path().join("sub/carga.rs")],
        done: true,
        truncated: false,
    });
    assert_eq!(results(&app).len(), 2, "the final batch is scored on the spot");
}

/// Typing is another matter: it is a new query the user is looking at, so that
/// one does get scored on the spot. What gets held back is the drip of batches
/// from the walk, which nobody is asking for.
#[test]
fn typing_rescores_on_the_spot() {
    let d = tree();
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.on_event(special(KeyCode::Char('/')));
    app.on_event(key('*'));
    drain_until_done(&mut app, &rx);
    assert!(results(&app).len() >= 3, "with no pattern every path is listed");

    app.on_event(key('c'));
    app.on_event(key('a'));
    app.on_event(key('r'));
    app.on_event(key('g'));
    let ranked = results(&app);
    assert!(
        !ranked.iter().any(|p| p.ends_with("README.md")),
        "the new query is seen without waiting for any tick: {ranked:?}"
    );
}

/// The warning about the path cap, drawn from a state set up by hand. It
/// checks the drawing; that the flag ever gets turned on by itself is the test
/// below, and for a long time it never did.
#[test]
fn on_reaching_the_path_limit_the_header_says_so() {
    let d = tree();
    let (tx, _rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();

    app.mode = Mode::Search {
        query: Query::new("*carg"),
        results: SearchResults {
            paths: vec![d.path().join("Cargo.toml")],
            ranked: vec![d.path().join("Cargo.toml")],
            done: true,
            truncated: true,
        },
        cursor: 0,
    };

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = text(&t);
    assert!(out.contains("limit reached"), "the warning about the path cap:\n{out}");
}

/// And the half that was missing: that the flag really does get turned on
/// while walking the disk. Deriving it from `results.paths.len() >=
/// SEARCH_PATH_LIMIT` did not work —the walk stops *on* reaching the cap, so
/// the count never went past it— and the warning was literally unreachable.
/// The cap is lowered with `search_limit` so it can be exercised without
/// 200,000 files.
#[test]
fn a_walk_that_hits_the_limit_really_does_turn_the_warning_on() {
    let d = TempDir::new().unwrap();
    for i in 0..12 {
        fs::write(d.path().join(format!("carga-{i}.txt")), b"x").unwrap();
    }
    let (tx, rx) = unbounded();
    let mut app = App::new(d.path().to_path_buf(), false, tx).unwrap();
    app.search_limit = 4;

    app.on_event(special(KeyCode::Char('/')));
    for c in "*carga".chars() {
        app.on_event(key(c));
    }
    drain_until_done(&mut app, &rx);

    match &app.mode {
        Mode::Search { results, .. } => {
            assert!(results.truncated, "the walk hit the cap and has to say so");
            assert_eq!(results.paths.len(), 4, "and it hands over exactly the paths of the cap");
        }
        _ => panic!("it is not in search mode"),
    }

    let mut t = Terminal::new(TestBackend::new(100, 14)).unwrap();
    t.draw(|f| fm::ui::render(f, &mut app)).unwrap();
    let out = text(&t);
    assert!(out.contains("limit reached"), "and the header warns about it:\n{out}");
}
