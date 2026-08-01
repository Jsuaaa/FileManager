//! The numbers that tune the application's behavior: timings, caps, margins
//! and interface proportions.
//!
//! They all live here instead of scattered through the code because each one
//! is a decision, not an implementation detail: whoever wants to change how
//! long a toast lasts, how many paths get scored or how the width of the three
//! columns is split has a single place to look. The why of each value travels
//! with it, in its comment.
//!
//! What does NOT live here: the palette (colors, icons and the size thresholds
//! that decide what color each size is painted in), which belongs to
//! `ui::theme`.

use std::time::Duration;

// --- Event loop -------------------------------------------------------------

/// How often the application's clock beats. It is the pace of everything that
/// is settled by time and not by a key: the spinner animation, the expiry of
/// toasts, the preview debounce and the throttle on search re-scoring.
pub const TICK: Duration = Duration::from_millis(120);

// --- Interface --------------------------------------------------------------

/// A toast lasts about four seconds, and the tick runs at 120 ms.
pub const TOAST_FRAMES: u16 = 33;

/// Horizontal split of the three columns, as a percentage of the total width.
/// The parent one is just a reminder of where you are and takes the bare
/// minimum; the middle one is the one that is used and rules; the preview
/// takes whatever is left, which is what it takes to read a text without
/// wrapping every line.
pub const PANE_PARENT_PCT: u16 = 20;
pub const PANE_CURRENT_PCT: u16 = 45;
pub const PANE_PREVIEW_PCT: u16 = 35;

/// Width of the dialogs that ask for a decision —confirmation, text input and
/// permanent deletion—. The three share a width on purpose: they chain into
/// one another and the box must not change size under the user's eyes while
/// they are deciding.
pub const MODAL_WIDTH_CONFIRM: u16 = 60;

/// The progress one is narrower: it only carries the job label and the bar,
/// and there is nothing long to wrap.
pub const MODAL_WIDTH_PROGRESS: u16 = 50;

/// The failure report is the widest of them all: every line is a path
/// followed by the system error, and wrapping them makes them unreadable.
pub const MODAL_WIDTH_REPORT: u16 = 70;

/// The shortcut table lays out its rows against the column widths below, so
/// the box has to be wide enough for the longest one: otherwise `Wrap` splits
/// it and the two-column layout stops meaning anything. It is the sum of the
/// four columns (10 + 18 + 2 + 10 + 18 = 58) plus the two of border and the
/// two of padding, and a couple to spare. Any wider and the table would float
/// in a half-empty box.
pub const MODAL_WIDTH_HELP: u16 = 64;

/// Column widths of the shortcut table: the key, the action it performs, and
/// the gap between the left and right halves. The renderer lays the rows out
/// against these numbers instead of padding a string literal by hand, which
/// is what used to let a row grow past the box unnoticed.
pub const HELP_KEY_WIDTH: usize = 10;
pub const HELP_ACTION_WIDTH: usize = 18;
pub const HELP_COLUMN_GAP: usize = 2;

/// Cells of the progress bar. The percentage is spread over them, so that
/// each cell is worth 2.5 %.
pub const PROGRESS_BAR_CELLS: usize = 40;

/// How many names are listed in the body of a confirmation dialog. Beyond
/// this the dialog would not fit on screen and the user would end up
/// confirming something whose end they cannot read; the rest is summarized in
/// a single line.
pub const DIALOG_LIST_MAX: usize = 12;

// --- Preview ----------------------------------------------------------------

/// Time without a new preview being requested before actually computing it.
/// Holding `j` down generates a key event for every row the cursor crosses;
/// without this margin, each one would read a file from disk to show a frame
/// nobody ever gets to see.
pub const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(80);

/// How many bytes are read to decide whether a file is text or binary. There
/// is no need to read more: if the beginning is not valid text, the rest is
/// not going to be shown either.
pub const PREVIEW_SNIFF: usize = 8 * 1024;

// --- Search -----------------------------------------------------------------

/// How many paths at most a recursive walk collects before stopping.
pub const SEARCH_PATH_LIMIT: usize = 200_000;

/// How many paths of a recursive search get scored and shown. Sorting two
/// hundred thousand of them on every keystroke would be wasted work: nobody
/// looks past the first few.
pub const SEARCH_RANK_LIMIT: usize = 500;

/// Minimum throttle between two re-scorings of whatever a recursive search is
/// collecting. A walk over 200,000 paths delivers about 98 batches, and
/// scoring the accumulated result again after each one —a `String` and a fuzzy
/// score per path, over a vector that keeps growing— means millions of scores
/// on the loop thread: the ranker was burning exactly the smoothness that the
/// background walk buys.
pub const RANK_THROTTLE: Duration = Duration::from_millis(120);

/// …and since one pass over 200,000 paths can cost a good deal more than the
/// minimum throttle, the real throttle is proportional to what the last pass
/// cost: that way the ranker never keeps more than a fraction of the loop's
/// time, however big the tree is. On a small tree the pass goes unnoticed and
/// `RANK_THROTTLE` rules.
pub const RANK_DUTY: u32 = 4;

// --- File operations --------------------------------------------------------

/// How often the thread of an operation may send a progress notice. Copying a
/// tree of thousands of files would report one per file and would flood the
/// channel with notices nobody ever gets to draw.
pub const PROGRESS_THROTTLE: Duration = Duration::from_millis(100);

// --- Folder sizes -----------------------------------------------------------

/// How many threads compute folder sizes at once. The parallelism is between
/// jobs, not inside one: each thread walks its folder sequentially, and
/// keeping the pool small is what avoids swamping an external disk with
/// random I/O.
pub const SIZE_WORKERS: usize = 4;

/// Rows beyond the viewport whose size is requested ahead of time, so that
/// scrolling by one row does not leave an uncomputed gap.
pub const SIZE_MARGIN: usize = 10;

// --- New files --------------------------------------------------------------

/// The extensions `Tab` cycles through in the "New file" dialog. It is the
/// whole point of that key: picking an extension without leaving the dialog,
/// without having to remember how it is spelled and without a second menu.
/// Ordered by how often a new file wants each one.
pub const NEW_FILE_EXTENSIONS: [&str; 12] =
    ["md", "txt", "rs", "toml", "json", "yaml", "sh", "py", "js", "ts", "html", "css"];

// --- Inline commands --------------------------------------------------------

/// How many lines of a command's output are kept. Everything a `find /` writes
/// neither fits in a modal nor is anybody going to read it there; what is left
/// out gets counted and said, never dropped in silence.
pub const COMMAND_OUTPUT_MAX_LINES: usize = 500;

/// How many characters of a single line are kept. A minified bundle is one
/// line a megabyte long: without this the report would wrap it over hundreds of
/// rows and the box would eat the screen to show one line nobody can read.
pub const COMMAND_LINE_MAX_CHARS: usize = 500;

/// How often the thread running a command asks whether it has finished. It is
/// a poll and not a `wait` on purpose: `wait` owns the child until it exits,
/// and `Esc` has to be able to kill it while it is still running. Fifty
/// milliseconds is below what anyone notices and costs one syscall each.
pub const COMMAND_POLL: Duration = Duration::from_millis(50);

// --- Claude Code ------------------------------------------------------------

/// What the terminal tab opened by `C` runs. It is a constant and not a hard
/// coded string in the key map for the same reason as everything else here: it
/// is a decision. `FM_CLAUDE` overrides it, which is what lets anyone who wants
/// `claude --continue`, a wrapper or a different tool entirely have it without
/// touching the code.
pub const CLAUDE_COMMAND: &str = "claude";

// --- Image preview ----------------------------------------------------------

/// Which extensions are previewed as an image instead of as metadata.
pub const PREVIEW_IMAGE_EXTENSIONS: [&str; 7] =
    ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"];

/// Ceiling on the size of an image that gets decoded. Decoding happens on the
/// loop thread, so a 200 MB file would freeze navigation for as long as it
/// takes to read it — to fill a panel of about 40x20 cells, which is not a
/// trade anyone would make. Past this, the metadata panel is shown instead.
pub const PREVIEW_IMAGE_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Ceiling on the memory a single decode may ask for. It is the sibling of
/// `PREVIEW_IMAGE_MAX_BYTES` and neither replaces the other: that one bounds
/// the file, and a compressed file says nothing about how big the bitmap it
/// unpacks into is. This is the guard that keeps a crafted 1 KB PNG
/// announcing a 40000x40000 canvas from asking for gigabytes on the loop's
/// thread, where the whole budget is one redraw. The image crate's own
/// default is 512 MiB, sized for batch tools; a 24-megapixel photograph
/// —96 MB once it is RGBA— still fits well inside this one.
pub const PREVIEW_DECODE_ALLOC_LIMIT: u64 = 256 * 1024 * 1024;

/// Side in pixels of the square an SVG is rasterized into before it is scaled
/// down to the panel. An SVG has no natural resolution: this is the one it is
/// given, big enough that the halfblocks do not look soft and small enough
/// that rasterizing stays cheap.
pub const PREVIEW_SVG_RASTER_SIDE: u32 = 512;
