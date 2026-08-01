//! Reading and sorting the contents of a directory.

use std::cmp::Ordering;
use std::path::Path;

use crate::fs::entry::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
    Kind,
}

impl SortKey {
    /// Name → Size → Modified → Kind → Name.
    pub fn next(self) -> SortKey {
        match self {
            SortKey::Name => SortKey::Size,
            SortKey::Size => SortKey::Modified,
            SortKey::Modified => SortKey::Kind,
            SortKey::Kind => SortKey::Name,
        }
    }

    /// "name" | "size" | "date" | "kind".
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "name",
            SortKey::Size => "size",
            SortKey::Modified => "date",
            SortKey::Kind => "kind",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ListOptions {
    pub show_hidden: bool,
    pub sort: SortKey,
    pub reverse: bool,
}

pub fn read_dir(path: &Path, opts: &ListOptions) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for dirent in std::fs::read_dir(path)? {
        // An unreadable entry is skipped: that is a normal case, not a failure.
        let Ok(dirent) = dirent else { continue };
        let Ok(entry) = Entry::from_dir_entry(&dirent) else { continue };
        if entry.hidden && !opts.show_hidden {
            continue;
        }
        out.push(entry);
    }
    sort_entries(&mut out, opts, |_| None);
    Ok(out)
}

fn name_cmp(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b))
}

pub fn sort_entries(
    entries: &mut [Entry],
    opts: &ListOptions,
    size_of: impl Fn(&Path) -> Option<u64>,
) {
    entries.sort_by(|a, b| {
        // Directories always come first, and this is NOT flipped by `reverse`.
        let by_kind = b.is_dir().cmp(&a.is_dir());
        if by_kind != Ordering::Equal {
            return by_kind;
        }

        // The known/unknown split is exempt from `reverse` as well: whatever is
        // still being computed stays at the end no matter what, so that it does
        // not jump under the user's cursor as the sizes come in. `reverse` only
        // flips the order within what is already known; the tail of unknowns is
        // sorted by name and is not flipped either.
        if opts.sort == SortKey::Size {
            let sa = if a.is_dir() { size_of(&a.path) } else { Some(a.len) };
            let sb = if b.is_dir() { size_of(&b.path) } else { Some(b.len) };
            return match (sa, sb) {
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => name_cmp(&a.name, &b.name),
                (Some(x), Some(y)) => {
                    let ord = y.cmp(&x);
                    if opts.reverse { ord.reverse() } else { ord }
                }
            };
        }

        let ord = match opts.sort {
            SortKey::Name => name_cmp(&a.name, &b.name),
            SortKey::Modified => b.modified.cmp(&a.modified),
            SortKey::Kind => a.extension().cmp(&b.extension()).then_with(|| name_cmp(&a.name, &b.name)),
            SortKey::Size => unreachable!("handled above, exempt from reverse"),
        };

        if opts.reverse { ord.reverse() } else { ord }
    });
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::TempDir;
    use super::*;
    use crate::fs::entry::EntryKind;

    fn tree() -> TempDir {
        let d = TempDir::new().unwrap();
        fs::create_dir(d.path().join("zeta")).unwrap();
        fs::create_dir(d.path().join("alpha")).unwrap();
        fs::write(d.path().join("medium.txt"), vec![b'x'; 500]).unwrap();
        fs::write(d.path().join("big.bin"), vec![b'x'; 5000]).unwrap();
        fs::write(d.path().join(".hidden"), b"x").unwrap();
        fs::write(d.path().join("._sidecar"), b"x").unwrap();
        fs::write(d.path().join(".DS_Store"), b"x").unwrap();
        d
    }

    fn names(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn hides_dotfiles_and_macos_noise_by_default() {
        let d = tree();
        let opts = ListOptions::default();
        let v = read_dir(d.path(), &opts).unwrap();
        assert_eq!(names(&v), vec!["alpha", "zeta", "big.bin", "medium.txt"]);
    }

    #[test]
    fn shows_the_hidden_ones_when_asked() {
        let d = tree();
        let opts = ListOptions { show_hidden: true, ..Default::default() };
        let v = read_dir(d.path(), &opts).unwrap();
        assert!(v.iter().any(|e| e.name == ".DS_Store"));
        assert!(v.iter().any(|e| e.name == "._sidecar"));
        assert_eq!(v.len(), 7);
    }

    #[test]
    fn directories_come_first_even_when_reversed() {
        let d = tree();
        let opts = ListOptions { reverse: true, ..Default::default() };
        let v = read_dir(d.path(), &opts).unwrap();
        assert!(v[0].is_dir() && v[1].is_dir());
        assert_eq!(names(&v), vec!["zeta", "alpha", "medium.txt", "big.bin"]);
    }

    #[test]
    fn sorts_by_size_leaving_at_the_end_what_is_not_computed_yet() {
        let d = tree();
        let opts = ListOptions { sort: SortKey::Size, ..Default::default() };
        let mut v = read_dir(d.path(), &opts).unwrap();
        // "alpha" has a known size, "zeta" does not yet: alpha must come first.
        let alpha = d.path().join("alpha");
        sort_entries(&mut v, &opts, |p| if p == alpha { Some(9_000) } else { None });
        assert_eq!(names(&v), vec!["alpha", "zeta", "big.bin", "medium.txt"]);
    }

    #[test]
    fn the_unknown_stays_at_the_end_even_when_the_size_order_is_reversed() {
        let d = tree();
        let opts = ListOptions { sort: SortKey::Size, reverse: true, ..Default::default() };
        let mut v = read_dir(d.path(), &opts).unwrap();
        let alpha = d.path().join("alpha");
        sort_entries(&mut v, &opts, |p| if p == alpha { Some(9_000) } else { None });
        // alpha has a known size and zeta does not: alpha comes first even though
        // the order is reversed. Among the files it does apply: medium.txt (500)
        // before big.bin (5000).
        assert_eq!(names(&v), vec!["alpha", "zeta", "medium.txt", "big.bin"]);
    }

    #[test]
    fn does_not_follow_symlinks_when_classifying() {
        let d = TempDir::new().unwrap();
        fs::create_dir(d.path().join("target")).unwrap();
        std::os::unix::fs::symlink(d.path().join("target"), d.path().join("link")).unwrap();
        let v = read_dir(d.path(), &ListOptions::default()).unwrap();
        let link = v.iter().find(|e| e.name == "link").unwrap();
        assert!(matches!(link.kind, EntryKind::Symlink { to_dir: true, broken: false }));
    }
}
