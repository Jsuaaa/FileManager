//! File operations: rename, move, trash and delete.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum OpError {
    #[error("\"{0}\" already exists")]
    AlreadyExists(PathBuf),
    /// The two names are hard links to the same inode. The names are stored
    /// instead of the full paths because a rename always happens inside the
    /// same folder: the directory, repeated twice, would only lengthen a
    /// message that is read on a single line of the status bar.
    #[error("\"{from}\" and \"{to}\" are the same file: both names point to the same content")]
    SameFile { from: String, to: String },
    #[error("cannot move a folder into itself")]
    IntoOwnDescendant,
    #[error("\"{0}\" is already in the destination folder")]
    AlreadyInDestination(PathBuf),
    #[error("does not exist: {0}")]
    NotFound(PathBuf),
    #[error("invalid name: \"{0}\"")]
    InvalidName(String),
    #[error(
        "could not copy to \"{destination}\": {cause}; the half-finished copy left in the destination has been removed and the original is intact"
    )]
    PartialCopyRemoved { destination: PathBuf, cause: String },
    #[error(
        "could not copy to \"{destination}\": {cause}; a half-finished copy is left in the destination and could not be removed ({cleanup}); the original is intact"
    )]
    PartialCopyLeft { destination: PathBuf, cause: String, cleanup: String },
    /// The most confusing outcome of a move across volumes: the copy finished
    /// in full and what failed was removing the original. The result is neither
    /// a move nor a failure: it is a copy, and that has to be said, because
    /// from a bare `unlink` error nobody can work out whether their file was
    /// moved, copied or lost. (The field is not named `source`: thiserror
    /// reserves that name for the error's chained cause.)
    #[error(
        "\"{origin}\" was copied to \"{destination}\" in full, but the original could not be removed ({cause}): nothing has been lost, there is a complete copy in each place"
    )]
    SourceNotRemoved { origin: PathBuf, destination: PathBuf, cause: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct OpOutcome {
    pub path: PathBuf,
    pub error: Option<String>,
}

/// Progress accumulator. It exists so that copying a tree can report bytes
/// without every level of the recursion having to capture nested closures.
pub struct Progress<'a> {
    pub done: u64,
    pub total: u64,
    pub sink: &'a mut dyn FnMut(u64, u64),
}

impl Progress<'_> {
    pub fn add(&mut self, bytes: u64) {
        self.set(self.done + bytes);
    }

    pub fn set(&mut self, done: u64) {
        self.done = done;
        let (d, t) = (self.done, self.total);
        (self.sink)(d, t);
    }
}

pub fn validate_name(name: &str) -> Result<(), OpError> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        return Err(OpError::InvalidName(name.to_string()));
    }
    Ok(())
}

/// Is there an entry with this name in the directory? `Path::exists` follows
/// symlinks, so a broken one —which takes up its name just like any other
/// entry, and which `fm` does list— would look non-existent to it.
fn entry_exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Do the two paths name the same file on disk? On a case-insensitive volume
/// "foo.txt" and "FOO.txt" are the same entry; on a case-sensitive one —APFS
/// and HFS+ can be formatted that way too— they are two different files. The
/// device and the inode answer that without having to guess how the file
/// system behaves. Symlinks are looked at without following them: a link and
/// what it points to are two different entries.
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(a)
        .ok()
        .zip(std::fs::symlink_metadata(b).ok())
        .is_some_and(|(x, y)| x.dev() == y.dev() && x.ino() == y.ino())
}

/// Are these two names the same except for capitalization? The comparison is
/// done in lowercase and not with `eq_ignore_ascii_case` because file names are
/// not ASCII: "RESUMÉ.txt" and "resumé.txt" also differ only in case.
fn differs_only_in_case(a: &str, b: &str) -> bool {
    a != b && a.to_lowercase() == b.to_lowercase()
}

/// A free name for the intermediate step of the two-step rename. It
/// deliberately does not start with a dot: if the process dies between the two
/// renames the file is left under this name, and a hidden one would give the
/// impression that it had been lost. A free one is looked for because PIDs get
/// reused and renaming over the temporary of an earlier run would destroy it.
fn free_temp_name(parent: &Path) -> Option<PathBuf> {
    let pid = std::process::id();
    (0..100).map(|n| parent.join(format!("fm-rename-{pid}-{n}"))).find(|c| !entry_exists(c))
}

pub fn rename(from: &Path, new_name: &str) -> Result<PathBuf, OpError> {
    validate_name(new_name)?;
    if !entry_exists(from) {
        return Err(OpError::NotFound(from.to_path_buf()));
    }
    let parent = from.parent().ok_or_else(|| OpError::NotFound(from.to_path_buf()))?;
    let to = parent.join(new_name);

    let old_name = from.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if old_name == new_name {
        return Ok(to);
    }

    // The question is not whether the two names differ only in capitalization,
    // but whether the destination is this very file under another name. On a
    // case-insensitive volume it is, and there `entry_exists(&to)` would give a
    // false positive; on a case-sensitive one "foo.txt" and "FOO.txt" are two
    // files and the collision is real, so skipping the check would erase the
    // second one without leaving a trace, not even in the Trash.
    let same = same_file(&to, from);
    if entry_exists(&to) && !same {
        return Err(OpError::AlreadyExists(to));
    }

    // The destination being this very inode has two very different causes. If
    // the names differ only in capitalization, it is the case-insensitive
    // volume that conflates them and the two-step rename below is exactly what
    // is needed. If they differ in anything more, they are two hard links:
    // there POSIX defines `rename` as a successful no-op —the second step would
    // do nothing and the temporary would be left in the folder under a name
    // nobody asked for—, and besides there is no rename left to do, because the
    // file is already called that. `mv` answers the same.
    if same && !differs_only_in_case(&old_name, new_name) {
        return Err(OpError::SameFile { from: old_name, to: new_name.to_string() });
    }

    if same {
        // The system considers them the same file, so the direct rename would
        // be a silent no-op: it has to go through a temporary name.
        let Some(tmp) = free_temp_name(parent) else {
            return Err(OpError::Io(std::io::Error::other(
                "no free temporary name left for renaming",
            )));
        };
        std::fs::rename(from, &tmp)?;
        if let Err(e) = std::fs::rename(&tmp, &to) {
            // The first step is already done: either it gets undone, or we have
            // to say where the file ended up instead of writing it off as lost.
            if std::fs::rename(&tmp, from).is_ok() {
                return Err(e.into());
            }
            return Err(OpError::Io(std::io::Error::other(format!(
                "could not rename ({e}) and the file was left at \"{}\"",
                tmp.display()
            ))));
        }
    } else {
        std::fs::rename(from, &to)?;
    }
    Ok(to)
}

/// Creates an entry called `name` inside `dir` and gives back its path. A
/// trailing `/` is what asks for a folder instead of a file, and the
/// separators in between are folders to create on the way: "docs/notes.md"
/// makes "docs" if it is missing and then the file, in a single gesture.
///
/// It rejects the empty name, the invalid one and a destination that is
/// already taken. Nothing is ever overwritten: creating is adding something
/// that was not there, and a name that is already in use is a collision, not a
/// destination.
pub fn create(dir: &Path, name: &str) -> Result<PathBuf, OpError> {
    // The trailing slash is read before splitting, because `split('/')` gives
    // it back as an empty last component and the difference between a file and
    // a folder would be lost with it.
    let wants_dir = name.ends_with('/');
    let components: Vec<&str> = name.trim_end_matches('/').split('/').collect();

    // Every component goes through the same check as a rename, and the whole
    // name travels in the error because that is what the user typed. An empty
    // component covers three cases that must not reach the disk: the empty
    // name, "docs//notes.md", and a leading "/" —an absolute path, which this
    // dialog never offered to create— which would silently end up hanging off
    // `dir`. "." and ".." are rejected by the same rule that rejects them when
    // renaming.
    for c in &components {
        validate_name(c).map_err(|_| OpError::InvalidName(name.to_string()))?;
    }

    let path = components.iter().fold(dir.to_path_buf(), |p, c| p.join(c));
    if entry_exists(&path) {
        return Err(OpError::AlreadyExists(path));
    }

    if wants_dir {
        std::fs::create_dir_all(&path)?;
    } else {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // `create_new` and not `File::create`: the second one truncates
        // whatever it finds, so between the check above and this line —another
        // process, another window of `fm`— a file could appear and be emptied
        // out here without anyone saying so. This way the kernel is the one
        // that refuses, and it also refuses to follow a symlink that was left
        // pointing anywhere.
        std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    }
    Ok(path)
}

pub fn is_descendant(child: &Path, ancestor: &Path) -> bool {
    let c = child.canonicalize().unwrap_or_else(|_| child.to_path_buf());
    let a = ancestor.canonicalize().unwrap_or_else(|_| ancestor.to_path_buf());
    c.starts_with(&a)
}

fn tree_bytes(path: &Path) -> u64 {
    let Ok(md) = std::fs::symlink_metadata(path) else { return 0 };
    if md.file_type().is_symlink() {
        return 0;
    }
    if !md.is_dir() {
        return md.len();
    }
    let Ok(rd) = std::fs::read_dir(path) else { return 0 };
    rd.filter_map(|e| e.ok()).map(|e| tree_bytes(&e.path())).sum()
}

pub fn copy_tree(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), OpError> {
    let md = std::fs::symlink_metadata(src)?;

    if md.file_type().is_symlink() {
        let target = std::fs::read_link(src)?;
        std::os::unix::fs::symlink(target, dst)?;
        return Ok(());
    }

    if md.is_dir() {
        std::fs::create_dir_all(dst)?;
        for e in std::fs::read_dir(src)? {
            let e = e?;
            copy_tree(&e.path(), &dst.join(e.file_name()), p)?;
        }
        // On exFAT this may apply nothing at all; that is not an error.
        let _ = std::fs::set_permissions(dst, md.permissions());
        return Ok(());
    }

    let n = std::fs::copy(src, dst)?;
    p.add(n);
    Ok(())
}

/// Removes from the destination whatever the copy left half-finished and tells
/// in the error what became of it. An incomplete tree that nobody mentions is
/// worse than the failure: it has the name and the look of the good one, it
/// even weighs something that seems reasonable, and the user may delete the
/// original believing the move went well. It is only called on a destination
/// that did not exist before copying, so everything sitting there was written
/// by this operation.
fn discard_partial_copy(dst: &Path, cause: OpError) -> OpError {
    let Ok(md) = std::fs::symlink_metadata(dst) else {
        // Nothing ever got written: there is nothing to report.
        return cause;
    };
    let removed = if md.is_dir() {
        std::fs::remove_dir_all(dst)
    } else {
        std::fs::remove_file(dst)
    };
    match removed {
        Ok(()) => OpError::PartialCopyRemoved {
            destination: dst.to_path_buf(),
            cause: cause.to_string(),
        },
        Err(e) => OpError::PartialCopyLeft {
            destination: dst.to_path_buf(),
            cause: cause.to_string(),
            cleanup: e.to_string(),
        },
    }
}

fn move_one(src: &Path, dest_dir: &Path, p: &mut Progress) -> Result<(), OpError> {
    let name = src.file_name().ok_or_else(|| OpError::NotFound(src.to_path_buf()))?;
    if !entry_exists(src) {
        return Err(OpError::NotFound(src.to_path_buf()));
    }
    if src.parent() == Some(dest_dir) {
        // The interface cuts this case off before it gets here, but this layer
        // cannot pass off as good a move that has moved nothing: the summary
        // would say "3 moved" without a single one having been touched.
        return Err(OpError::AlreadyInDestination(src.to_path_buf()));
    }
    if src.is_dir() && is_descendant(dest_dir, src) {
        return Err(OpError::IntoOwnDescendant);
    }
    let dst = dest_dir.join(name);
    if entry_exists(&dst) {
        return Err(OpError::AlreadyExists(dst));
    }

    match std::fs::rename(src, &dst) {
        Ok(()) => Ok(()),
        // T9 → internal disk lands here: rename does not cross file systems.
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            if let Err(cause) = copy_tree(src, &dst, p) {
                return Err(discard_partial_copy(&dst, cause));
            }
            // The source is only removed if the copy finished in full.
            let removed = if src.is_dir() {
                std::fs::remove_dir_all(src)
            } else {
                std::fs::remove_file(src)
            };
            if let Err(e) = removed {
                // Nothing can be undone here: deleting the good copy at the
                // destination to "leave things as they were" would throw away
                // the only work that did go right. What there is gets reported.
                return Err(OpError::SourceNotRemoved {
                    origin: src.to_path_buf(),
                    destination: dst,
                    cause: e.to_string(),
                });
            }
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

pub fn move_items(items: &[PathBuf], dest_dir: &Path, sink: &mut dyn FnMut(u64, u64)) -> Vec<OpOutcome> {
    let sizes: Vec<u64> = items.iter().map(|p| tree_bytes(p)).collect();
    let total: u64 = sizes.iter().sum();
    let mut p = Progress { done: 0, total, sink };
    let mut out = Vec::with_capacity(items.len());

    for (item, size) in items.iter().zip(&sizes) {
        let base = p.done;
        let res = move_one(item, dest_dir, &mut p);
        // An instant rename reports no bytes: we normalize the running total.
        p.set(base + size);
        out.push(OpOutcome {
            path: item.clone(),
            error: res.err().map(|e| e.to_string()),
        });
    }
    out
}

pub fn trash(items: &[PathBuf]) -> Vec<OpOutcome> {
    items
        .iter()
        .map(|p| OpOutcome {
            path: p.clone(),
            error: trash::delete(p).err().map(|e| e.to_string()),
        })
        .collect()
}

pub fn delete_permanent(items: &[PathBuf]) -> Vec<OpOutcome> {
    items
        .iter()
        .map(|p| {
            let res = if p.is_dir() && !p.is_symlink() {
                std::fs::remove_dir_all(p)
            } else {
                std::fs::remove_file(p)
            };
            OpOutcome {
                path: p.clone(),
                error: res.err().map(|e| e.to_string()),
            }
        })
        .collect()
}

#[cfg(test)]
// clippy::cloned_ref_to_slice_refs would prefer `std::slice::from_ref(&x)`
// instead of `&[x.clone()]`; the tests are left just as the brief gives them.
#[allow(clippy::cloned_ref_to_slice_refs)]
mod tests {
    use std::fs;
    use tempfile::TempDir;
    use super::*;

    #[test]
    fn rejects_invalid_names() {
        assert!(validate_name("").is_err());
        assert!(validate_name(".").is_err());
        assert!(validate_name("..").is_err());
        assert!(validate_name("a/b").is_err());
        assert!(validate_name("normal.txt").is_ok());
    }

    // --- Creating -----------------------------------------------------------

    #[test]
    fn creating_makes_an_empty_file_and_gives_back_its_path() {
        let d = TempDir::new().unwrap();
        let path = create(d.path(), "notes.md").unwrap();
        assert_eq!(path, d.path().join("notes.md"));
        assert!(path.is_file());
        assert_eq!(fs::read(&path).unwrap(), b"");
    }

    #[test]
    fn a_trailing_slash_makes_a_folder() {
        let d = TempDir::new().unwrap();
        let path = create(d.path(), "docs/").unwrap();
        assert_eq!(path, d.path().join("docs"));
        assert!(path.is_dir(), "the trailing slash is what asks for a folder");
    }

    #[test]
    fn creating_makes_the_intermediate_folders_that_are_missing() {
        let d = TempDir::new().unwrap();
        let path = create(d.path(), "docs/guides/notes.md").unwrap();
        assert_eq!(path, d.path().join("docs/guides/notes.md"));
        assert!(path.is_file());
        assert!(d.path().join("docs/guides").is_dir(), "both folders were created");
    }

    #[test]
    fn creating_rejects_the_empty_name_and_the_invalid_ones() {
        let d = TempDir::new().unwrap();
        for name in ["", "/", ".", "..", "docs//notes.md", "/etc/passwd", "../escape.txt"] {
            let err = create(d.path(), name).unwrap_err();
            assert!(
                matches!(err, OpError::InvalidName(_)),
                "\"{name}\" should be rejected as an invalid name, not with {err:?}"
            );
        }
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0, "and nothing was created");
    }

    #[test]
    fn creating_over_an_existing_name_is_rejected_without_emptying_it() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("notes.md"), b"content worth keeping").unwrap();
        fs::create_dir(d.path().join("docs")).unwrap();

        let err = create(d.path(), "notes.md").unwrap_err();
        assert!(matches!(err, OpError::AlreadyExists(_)), "{err:?}");
        assert_eq!(
            fs::read(d.path().join("notes.md")).unwrap(),
            b"content worth keeping",
            "the file that was already there has not been truncated"
        );

        let err = create(d.path(), "docs/").unwrap_err();
        assert!(
            matches!(err, OpError::AlreadyExists(_)),
            "an existing folder is a collision too, not a silent no-op: {err:?}"
        );
    }

    #[test]
    fn creating_over_a_broken_symlink_is_rejected() {
        // A broken link takes up its name just like any other entry, and `fm`
        // lists it. `Path::exists` would say it is not there —it follows the
        // link— and creating would have written through it, to a file outside
        // the folder that is being looked at.
        let d = TempDir::new().unwrap();
        let target = d.path().join("elsewhere.md");
        std::os::unix::fs::symlink(&target, d.path().join("notes.md")).unwrap();

        let err = create(d.path(), "notes.md").unwrap_err();

        assert!(matches!(err, OpError::AlreadyExists(_)), "{err:?}");
        assert!(fs::symlink_metadata(&target).is_err(), "and nothing was written at the other end");
    }

    #[test]
    fn renaming_is_rejected_if_the_destination_already_exists() {
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("a.txt"), b"a").unwrap();
        fs::write(d.path().join("b.txt"), b"b").unwrap();
        let err = rename(&d.path().join("a.txt"), "b.txt").unwrap_err();
        assert!(matches!(err, OpError::AlreadyExists(_)));
    }

    #[test]
    fn renaming_only_the_capitalization_works_on_case_insensitive_systems() {
        // APFS and exFAT are case-insensitive: without the step through a
        // temporary, this rename would be a silent no-op.
        let d = TempDir::new().unwrap();
        fs::write(d.path().join("foo.txt"), b"x").unwrap();
        let new_path = rename(&d.path().join("foo.txt"), "FOO.txt").unwrap();
        let names: Vec<String> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["FOO.txt"]);
        assert!(new_path.ends_with("FOO.txt"));
    }

    /// Does this volume tell "foo" from "FOO"? APFS and HFS+ can be formatted
    /// in either variant, and the dangerous rename collision can only be built
    /// on the case-sensitive one, where the two files coexist. It is probed
    /// with two throwaway names inside the test's own directory; if it turns
    /// out to be case-insensitive, the caller must skip the test instead of
    /// failing it, so that it stays portable.
    fn volume_is_case_sensitive(dir: &Path) -> bool {
        let lower = dir.join(".fm-case-probe");
        let upper = dir.join(".FM-CASE-PROBE");
        fs::write(&lower, b"probe").unwrap();
        let sensitive = fs::symlink_metadata(&upper).is_err();
        let _ = fs::remove_file(&lower);
        let _ = fs::remove_file(&upper);
        sensitive
    }

    /// The data-destroying case: on a case-sensitive volume "foo.txt" and
    /// "FOO.txt" are two files, and renaming the first over the second has to
    /// be a collision, not a step through a temporary that erases the second
    /// one without leaving a trace, not even in the Trash.
    ///
    /// It is marked `#[ignore]` because it can only be set up on a
    /// case-sensitive volume, and the default macOS install —which is where
    /// `TMPDIR` comes from— is not one. It used to skip itself, silently:
    /// `cargo test` said `ok` and the reason only showed up with
    /// `--nocapture`, so the test for the worst regression in the project was
    /// not being run and nothing warned about it. Ignored does show up in the
    /// summary, and whoever asks for it explicitly on a machine that cannot
    /// run it gets a loud failure instead of an empty `ok`. The "same file"
    /// branch is covered on any machine with hard links: see
    /// `renaming_a_file_over_its_hard_link_is_rejected_without_leaving_temporaries`.
    #[test]
    #[ignore = "needs a case-sensitive volume: format one (APFS Case-sensitive), \
                point TMPDIR at it and run `cargo test -- --ignored`"]
    fn renaming_does_not_clobber_another_file_that_differs_only_in_case() {
        let d = TempDir::new().unwrap();
        assert!(
            volume_is_case_sensitive(d.path()),
            "this test was asked for on purpose, but {:?} is on a \
             case-insensitive volume, where \"foo.txt\" and \"FOO.txt\" cannot \
             coexist and there is no collision to provoke: point TMPDIR at a \
             case-sensitive volume and run it again",
            d.path()
        );

        let lower = d.path().join("foo.txt");
        let upper = d.path().join("FOO.txt");
        fs::write(&lower, b"lowercase content").unwrap();
        fs::write(&upper, b"UPPERCASE CONTENT - MUST NOT BE LOST").unwrap();

        let err = rename(&lower, "FOO.txt").unwrap_err();

        assert!(matches!(err, OpError::AlreadyExists(_)), "expected a collision, not {err:?}");
        assert_eq!(
            fs::read(&upper).unwrap(),
            b"UPPERCASE CONTENT - MUST NOT BE LOST",
            "the destination file has been lost"
        );
        assert_eq!(fs::read(&lower).unwrap(), b"lowercase content");
    }

    #[test]
    fn renaming_a_file_over_its_hard_link_is_rejected_without_leaving_temporaries() {
        // Two hard links are one inode with two names, and that is the only
        // portable way to exercise the "same file" branch. The two-step rename
        // is no good here: POSIX defines `rename` as a successful no-op
        // between two names of the same inode, so the second step said yes
        // without moving anything and the temporary was left behind in the
        // folder. Since on top of that there is nothing to rename —the file is
        // already called "b.txt"—, the right answer is to reject it, which is
        // what `mv` answers.
        let d = TempDir::new().unwrap();
        let first = d.path().join("a.txt");
        let second = d.path().join("b.txt");
        fs::write(&first, b"a single inode").unwrap();
        if fs::hard_link(&first, &second).is_err() {
            eprintln!(
                "skipping renaming_a_file_over_its_hard_link_is_rejected_without_leaving_temporaries: \
                 the volume of {:?} does not support hard links",
                d.path()
            );
            return;
        }

        let err = rename(&first, "b.txt").unwrap_err();

        assert!(matches!(err, OpError::SameFile { .. }), "expected \"the same file\", not {err:?}");
        let mut names: Vec<String> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(names, vec!["a.txt", "b.txt"], "nothing was touched and no temporary was left");
        assert_eq!(fs::read(&second).unwrap(), b"a single inode");
    }

    #[test]
    fn renaming_a_broken_symlink_works() {
        // A broken link takes up a name in the directory and `fm` lists it, so
        // it has to be renameable even though its target does not exist.
        let d = TempDir::new().unwrap();
        let link = d.path().join("broken");
        std::os::unix::fs::symlink(d.path().join("does-not-exist"), &link).unwrap();

        let new_path = rename(&link, "renamed").unwrap();

        assert_eq!(new_path, d.path().join("renamed"));
        assert!(fs::symlink_metadata(&new_path).unwrap().file_type().is_symlink());
        assert!(fs::symlink_metadata(&link).is_err());
    }

    #[test]
    fn moving_a_broken_symlink_works() {
        let d = TempDir::new().unwrap();
        let dest = d.path().join("dest");
        fs::create_dir(&dest).unwrap();
        let link = d.path().join("broken");
        std::os::unix::fs::symlink(d.path().join("does-not-exist"), &link).unwrap();

        let out = move_items(std::slice::from_ref(&link), &dest, &mut |_, _| {});

        assert!(out[0].error.is_none(), "{:?}", out[0].error);
        assert!(
            fs::symlink_metadata(dest.join("broken")).unwrap().file_type().is_symlink(),
            "the link should already be at the destination"
        );
        assert!(fs::symlink_metadata(&link).is_err());
    }

    #[test]
    fn moving_does_not_clobber_a_broken_symlink_at_the_destination() {
        // A broken link at the destination takes up the name just like any
        // other entry: it is a collision, not a free slot.
        let d = TempDir::new().unwrap();
        let dest = d.path().join("dest");
        fs::create_dir(&dest).unwrap();
        let src = d.path().join("a.txt");
        fs::write(&src, b"content").unwrap();
        std::os::unix::fs::symlink(dest.join("does-not-exist"), dest.join("a.txt")).unwrap();

        let out = move_items(std::slice::from_ref(&src), &dest, &mut |_, _| {});

        assert!(out[0].error.is_some(), "the broken link at the destination is a collision");
        assert!(src.exists(), "the source has not been touched");
        assert!(
            fs::symlink_metadata(dest.join("a.txt")).unwrap().file_type().is_symlink(),
            "the destination link is still in place"
        );
    }

    #[test]
    fn moving_into_the_directory_it_is_already_in_is_an_error() {
        let d = TempDir::new().unwrap();
        let a = d.path().join("a.txt");
        fs::write(&a, b"hello").unwrap();

        let out = move_items(std::slice::from_ref(&a), d.path(), &mut |_, _| {});

        assert!(out[0].error.is_some(), "a move that moves nothing is not a success");
        assert!(a.exists());
    }

    #[test]
    fn does_not_allow_moving_a_folder_into_itself() {
        let d = TempDir::new().unwrap();
        let parent = d.path().join("parent");
        let child = parent.join("child");
        fs::create_dir_all(&child).unwrap();
        let out = move_items(&[parent.clone()], &child, &mut |_, _| {});
        assert!(out[0].error.is_some());
        assert!(parent.exists(), "the source has not been touched");
    }

    #[test]
    fn copy_tree_replicates_the_whole_tree_and_reports_bytes() {
        let d = TempDir::new().unwrap();
        let src = d.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), vec![b'x'; 100]).unwrap();
        fs::write(src.join("sub/b.txt"), vec![b'y'; 200]).unwrap();

        let mut seen = 0u64;
        let mut sink = |done: u64, _total: u64| seen = done;
        let mut p = Progress { done: 0, total: 300, sink: &mut sink };
        copy_tree(&src, &d.path().join("dst"), &mut p).unwrap();

        assert_eq!(fs::read(d.path().join("dst/a.txt")).unwrap().len(), 100);
        assert_eq!(fs::read(d.path().join("dst/sub/b.txt")).unwrap().len(), 200);
        assert_eq!(seen, 300);
    }

    #[test]
    fn moving_within_the_same_volume_preserves_the_content() {
        let d = TempDir::new().unwrap();
        let dest = d.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(d.path().join("a.txt"), b"hello").unwrap();

        let out = move_items(&[d.path().join("a.txt")], &dest, &mut |_, _| {});
        assert!(out[0].error.is_none(), "{:?}", out[0].error);
        assert!(!d.path().join("a.txt").exists());
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"hello");
    }

    #[test]
    fn detects_descendants() {
        let d = TempDir::new().unwrap();
        let child = d.path().join("a/b");
        fs::create_dir_all(&child).unwrap();
        assert!(is_descendant(&child, d.path()));
        assert!(is_descendant(d.path(), d.path()));
        assert!(!is_descendant(d.path(), &child));
    }

    #[test]
    fn permanent_deletion_really_removes() {
        let d = TempDir::new().unwrap();
        let f = d.path().join("a.txt");
        fs::write(&f, b"x").unwrap();
        let out = delete_permanent(&[f.clone()]);
        assert!(out[0].error.is_none());
        assert!(!f.exists());
    }

    /// Probes whether `a` and `b` live on different volumes, with a throwaway
    /// file —never the tree the test is about to move— and by watching whether
    /// trying to move it from one to the other returns
    /// `ErrorKind::CrossesDevices`. If on this machine they turn out to be the
    /// same volume, the caller must skip the test instead of failing it, so
    /// that it stays portable.
    fn on_different_volumes(a: &Path, b: &Path) -> bool {
        let src = a.join(".fm-probe");
        let dst = b.join(".fm-probe");
        fs::write(&src, b"probe").unwrap();
        match std::fs::rename(&src, &dst) {
            Ok(()) => {
                let _ = fs::remove_file(&dst);
                false
            }
            Err(e) if e.kind() == ErrorKind::CrossesDevices => {
                let _ = fs::remove_file(&src);
                true
            }
            Err(e) => panic!("unexpected failure while probing volumes: {e}"),
        }
    }

    #[test]
    fn moving_across_volumes_copies_the_tree_and_removes_the_source() {
        // Source on the repository's volume (T9, exFAT); destination in TMPDIR
        // (internal disk, APFS). If on this machine they do not turn out to be
        // different volumes, the test skips instead of failing.
        let d1 = tempfile::Builder::new()
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();
        let d2 = TempDir::new().unwrap();

        if !on_different_volumes(d1.path(), d2.path()) {
            eprintln!(
                "skipping moving_across_volumes_copies_the_tree_and_removes_the_source: \
                 {:?} and {:?} are on the same volume on this machine",
                d1.path(),
                d2.path()
            );
            return;
        }

        let src = d1.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), vec![b'x'; 100]).unwrap();
        fs::write(src.join("sub/b.txt"), vec![b'y'; 200]).unwrap();

        let dest_dir = d2.path().join("dest");
        fs::create_dir(&dest_dir).unwrap();

        let out = move_items(std::slice::from_ref(&src), &dest_dir, &mut |_, _| {});

        assert!(out[0].error.is_none(), "{:?}", out[0].error);
        assert!(!src.exists(), "the source should have been removed after the copy");
        assert_eq!(fs::read(dest_dir.join("src/a.txt")).unwrap().len(), 100);
        assert_eq!(fs::read(dest_dir.join("src/sub/b.txt")).unwrap().len(), 200);
    }

    #[test]
    fn if_the_cross_volume_copy_fails_the_source_survives() {
        use std::os::unix::fs::PermissionsExt;

        // The direction is deliberate, do not flip it: exFAT (T9) silently
        // ignores chmod, so the volume that has to be lockable with
        // permissions —the destination— has to be the internal disk (APFS).
        let d1 = tempfile::Builder::new()
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();
        let d2 = TempDir::new().unwrap();

        if !on_different_volumes(d1.path(), d2.path()) {
            eprintln!(
                "skipping if_the_cross_volume_copy_fails_the_source_survives: \
                 {:?} and {:?} are on the same volume on this machine",
                d1.path(),
                d2.path()
            );
            return;
        }

        let src = d1.path().join("source.txt");
        fs::write(&src, b"untouched content").unwrap();

        let dest_dir = d2.path().join("dest");
        fs::create_dir(&dest_dir).unwrap();
        let original_permissions = fs::metadata(&dest_dir).unwrap().permissions();
        let mut read_only = original_permissions.clone();
        read_only.set_mode(0o555);
        fs::set_permissions(&dest_dir, read_only).unwrap();

        let out = move_items(std::slice::from_ref(&src), &dest_dir, &mut |_, _| {});

        // Restore before the assertions: if anything below makes the test fail,
        // the TempDir still has to be able to clean itself up.
        fs::set_permissions(&dest_dir, original_permissions).unwrap();

        assert!(out[0].error.is_some(), "the copy was expected to fail");
        assert!(src.exists(), "the source should not be removed if the copy failed");
        assert_eq!(fs::read(&src).unwrap(), b"untouched content");
    }

    #[test]
    fn if_the_original_cannot_be_removed_after_copying_the_error_says_there_are_two_copies() {
        use std::os::unix::fs::PermissionsExt;

        // The most confusing outcome of a move across volumes: the copy
        // finishes in full and it is removing the original that fails. What is
        // left is neither a move nor a failure, it is a copy, and from an
        // `unlink` error the user cannot guess whether their file was moved,
        // copied or lost.
        //
        // The direction is deliberate: what has to be lockable with
        // permissions is the SOURCE folder —without write permission what is
        // inside it cannot be unlinked, but it can be read, so the copy
        // finishes and the removal does not—, and exFAT (T9) silently ignores
        // chmod; the source therefore goes on the internal disk (APFS) and the
        // destination on T9.
        let d1 = TempDir::new().unwrap();
        let d2 = tempfile::Builder::new()
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();

        if !on_different_volumes(d1.path(), d2.path()) {
            eprintln!(
                "skipping if_the_original_cannot_be_removed_after_copying_the_error_says_there_are_two_copies: \
                 {:?} and {:?} are on the same volume on this machine",
                d1.path(),
                d2.path()
            );
            return;
        }

        let locked = d1.path().join("locked");
        fs::create_dir(&locked).unwrap();
        let src = locked.join("source.txt");
        fs::write(&src, b"complete content").unwrap();

        let dest_dir = d2.path().join("dest");
        fs::create_dir(&dest_dir).unwrap();

        let original_permissions = fs::metadata(&locked).unwrap().permissions();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();

        let out = move_items(std::slice::from_ref(&src), &dest_dir, &mut |_, _| {});

        // Restore before the assertions: if anything below makes the test fail,
        // the TempDir still has to be able to clean itself up.
        fs::set_permissions(&locked, original_permissions).unwrap();

        let err = out[0].error.clone().expect("removing the original was expected to fail");
        assert_eq!(
            fs::read(dest_dir.join("source.txt")).unwrap(),
            b"complete content",
            "the copy at the destination did finish in full"
        );
        assert_eq!(fs::read(&src).unwrap(), b"complete content", "and the original is still where it was");
        assert!(
            err.contains("was copied") && err.contains("in full"),
            "the error has to say that the copy completed in full: {err}"
        );
        assert!(
            err.contains("the original could not be removed"),
            "and that what failed was removing the original: {err}"
        );
        assert!(
            err.contains("in each place"),
            "and that there is now a complete copy in each place: {err}"
        );
    }

    #[test]
    fn if_the_cross_volume_copy_fails_halfway_nothing_is_left_at_the_destination() {
        use std::os::unix::fs::PermissionsExt;

        // The direction is deliberate, the reverse of the test above: here what
        // has to be lockable with permissions is a file in the SOURCE, so that
        // the copy blows up with part of the tree already written, and exFAT
        // (T9) silently ignores chmod; so the source goes on the internal disk
        // (APFS) and the destination on T9.
        let d1 = TempDir::new().unwrap();
        let d2 = tempfile::Builder::new()
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();

        if !on_different_volumes(d1.path(), d2.path()) {
            eprintln!(
                "skipping if_the_cross_volume_copy_fails_halfway_nothing_is_left_at_the_destination: \
                 {:?} and {:?} are on the same volume on this machine",
                d1.path(),
                d2.path()
            );
            return;
        }

        let tree = d1.path().join("tree");
        fs::create_dir_all(tree.join("sub")).unwrap();
        fs::write(tree.join("a.txt"), vec![b'x'; 50]).unwrap();
        fs::write(tree.join("sub/b.txt"), vec![b'y'; 50]).unwrap();
        let unreadable = tree.join("sub/unreadable.txt");
        fs::write(&unreadable, vec![b'z'; 50]).unwrap();
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();

        let dest_dir = d2.path().join("dest");
        fs::create_dir(&dest_dir).unwrap();

        let out = move_items(std::slice::from_ref(&tree), &dest_dir, &mut |_, _| {});

        // Restore before the assertions: if anything below makes the test fail,
        // the TempDir still has to be able to clean itself up.
        let _ = fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o644));

        let err = out[0].error.clone().expect("the copy was expected to fail");
        assert!(tree.exists(), "the source should not be removed if the copy failed");
        assert!(
            fs::symlink_metadata(dest_dir.join("tree")).is_err(),
            "the destination has been left with a half-finished copy that looks good: {:?}",
            fs::read_dir(dest_dir.join("tree"))
                .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name()).collect::<Vec<_>>())
        );
        assert!(
            err.contains("destination"),
            "the error has to say what happened to the destination: {err}"
        );
    }
}
