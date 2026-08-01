//! Colors, styles and icons.

use ratatui::style::{Color, Modifier, Style};

use crate::app::Severity;
use crate::fs::entry::{Entry, EntryKind};

pub const ACCENT: Color = Color::Cyan;
pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;

pub fn entry_style(e: &Entry, marked: bool) -> Style {
    let base = match e.kind {
        EntryKind::Dir => Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD),
        EntryKind::Symlink { broken: true, .. } => Style::new().fg(Color::Red).add_modifier(Modifier::ITALIC),
        EntryKind::Symlink { .. } => Style::new().fg(Color::Cyan).add_modifier(Modifier::ITALIC),
        EntryKind::File if e.executable => Style::new().fg(Color::Green),
        EntryKind::File => Style::new().fg(Color::Reset),
    };
    let base = if e.hidden { base.add_modifier(Modifier::DIM) } else { base };
    if marked { base.bg(Color::Rgb(60, 55, 20)) } else { base }
}

/// Gray below 100 MB (the usual case, not worth any attention), default color
/// from 100 MB to 1 GB (it already weighs something, but it is no cause for
/// alarm), yellow from 1 GB to 10 GB and red from there on: that way heavy
/// folders jump out without having to sort.
pub fn size_style(bytes: Option<u64>) -> Style {
    match bytes {
        Some(b) if b >= 10 * GB => Style::new().fg(Color::Red),
        Some(b) if b >= GB => Style::new().fg(Color::Yellow),
        Some(b) if b >= 100 * MB => Style::new().fg(Color::Reset),
        _ => Style::new().fg(Color::DarkGray),
    }
}

pub fn border_style(focused: bool) -> Style {
    if focused { Style::new().fg(ACCENT) } else { Style::new().fg(Color::DarkGray) }
}

pub fn title_style(focused: bool) -> Style {
    if focused {
        Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::DarkGray)
    }
}

pub fn severity_style(s: Severity) -> Style {
    match s {
        Severity::Info => Style::new().fg(ACCENT),
        Severity::Warn => Style::new().fg(Color::Yellow),
        Severity::Danger => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
    }
}

pub fn icon(e: &Entry, nerd: bool) -> &'static str {
    if !nerd {
        return if e.is_dir() { "▸" } else { " " };
    }
    if e.is_dir() {
        return "\u{f07b}";
    }
    match e.extension().as_str() {
        "rs" => "\u{e7a8}",
        "toml" | "yaml" | "yml" | "json" => "\u{e615}",
        "md" => "\u{f48a}",
        "png" | "jpg" | "jpeg" | "gif" | "webp" => "\u{f1c5}",
        "zip" | "gz" | "tar" | "7z" => "\u{f1c6}",
        _ => "\u{f15b}",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::entry::EntryKind;
    use std::path::PathBuf;

    fn entry(name: &str, kind: EntryKind, executable: bool) -> Entry {
        Entry {
            name: name.to_string(),
            path: PathBuf::from(name),
            kind,
            len: 0,
            modified: None,
            mode: 0o644,
            hidden: name.starts_with('.'),
            executable,
        }
    }

    #[test]
    fn the_size_color_scales_with_the_magnitude() {
        // What is heavy has to jump out without having to sort.
        assert_eq!(size_style(Some(1024)).fg, Some(Color::DarkGray));
        assert_eq!(size_style(Some(2 * 1024 * 1024 * 1024)).fg, Some(Color::Yellow));
        assert_eq!(size_style(Some(20 * 1024 * 1024 * 1024)).fg, Some(Color::Red));
        assert_eq!(size_style(None).fg, Some(Color::DarkGray));
    }

    // Finding 3: the spec asks for gray below 100 MB, yellow above 1 GB and
    // red above 10 GB. The code had no 100 MB band: gray reached all the way
    // to 1 GB. Every exact boundary is pinned down —just below and right on
    // the cut— so that no future change moves it again without a test finding
    // out.
    #[test]
    fn the_size_color_respects_the_exact_boundaries_of_the_spec() {
        const MB: u64 = 1024 * 1024;
        const GB: u64 = 1024 * MB;

        // Below 100 MB: gray.
        assert_eq!(size_style(Some(100 * MB - 1)).fg, Some(Color::DarkGray));
        // From 100 MB (inclusive) to 1 GB: no longer gray —that is exactly the
        // band that was missing— and not yellow yet either.
        assert_eq!(size_style(Some(100 * MB)).fg, Some(Color::Reset));
        assert_eq!(size_style(Some(GB - 1)).fg, Some(Color::Reset));
        // From 1 GB (inclusive) to 10 GB: yellow.
        assert_eq!(size_style(Some(GB)).fg, Some(Color::Yellow));
        assert_eq!(size_style(Some(10 * GB - 1)).fg, Some(Color::Yellow));
        // 10 GB (inclusive) onwards: red.
        assert_eq!(size_style(Some(10 * GB)).fg, Some(Color::Red));
    }

    #[test]
    fn each_entry_kind_has_its_own_color() {
        assert_eq!(entry_style(&entry("src", EntryKind::Dir, false), false).fg, Some(Color::Blue));
        assert_eq!(entry_style(&entry("run.sh", EntryKind::File, true), false).fg, Some(Color::Green));
        let link = entry("l", EntryKind::Symlink { to_dir: false, broken: false }, false);
        assert_eq!(entry_style(&link, false).fg, Some(Color::Cyan));
        let broken = entry("l", EntryKind::Symlink { to_dir: false, broken: true }, false);
        assert_eq!(entry_style(&broken, false).fg, Some(Color::Red));
    }

    #[test]
    fn what_is_marked_is_told_apart_from_what_is_not() {
        let e = entry("a.txt", EntryKind::File, false);
        assert_ne!(entry_style(&e, true), entry_style(&e, false));
    }

    #[test]
    fn there_are_ten_spinner_frames() {
        assert_eq!(SPINNER.len(), 10);
    }
}
