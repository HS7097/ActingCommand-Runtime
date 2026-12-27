// SPDX-License-Identifier: AGPL-3.0-only

//! External runners R1 (`contracts/runtime-config.md`, "External runners", *One copy, one
//! application*): whether two paths of the `external_runners` section are one place on this
//! machine. A program an application is given may not run twice, so one copy of it, which is its
//! folder (`home`), is registered once; this module says when two folders are that one copy.
//!
//! - **By the letters** ([`Place::written`]), which reads no disk and decides whether a
//!   configuration is refused: `/` is `\`, a leading `\\?\` is left out, so are empty and `.`
//!   components (a doubled or trailing separator), a `..` takes the component before it away, as
//!   Windows resolves one before it looks at the disk, and case does not count. A path is its list
//!   of components, so one lies inside another when it begins with all of the other's.
//! - **On the disk** ([`Place::on_disk`]): the same comparison of what the two paths lead to once the
//!   operating system resolved them: a symbolic link, a junction, a mounted or substituted drive, a
//!   short (8.3) name, a name with trailing dots or spaces. What the disk says may change after a
//!   configuration was written, so nothing is refused by it: `crate::external_runners` sets the
//!   runners it finds aside.
//!
//! What a `home` may be ([`folder_named`]): an absolute path on a drive of this machine without `..`.
//! A path of a network share, whose other names on this machine nothing here could tell, is none.
//! Fix round 1 of R2: nor is one that leads to a share on the disk ([`Place::on_a_drive`]): a drive
//! letter mapped to a share is written as any other, and the operating system resolves it to the
//! share, which may be a folder of this machine under another drive.
//!
//! External runners L1: where a longer text, an argument, names a folder or a place in it
//! ([`named_in`]), by the same letters, and where a path lies below a folder ([`below`]). Fix round 1
//! of L1: what a person's change of an entry is asked beside it, wider than what refuses a
//! configuration ([`paths_named`]), since a path the change misses stays in the entry unseen: whether
//! an argument names, wherever in its text, a folder that is not the `home` ([`names_another`]) or
//! still the one the program was moved from ([`names_left`]).

use std::path::{Component, Path, PathBuf, Prefix};

/// External runners L1: what parts the components of a path.
fn separator(letter: char) -> bool {
    matches!(letter, '\\' | '/')
}

/// External runners L1: what ends a path inside a longer text: a character no file name holds, or
/// `;`, which parts a list of paths.
fn ends_path(letter: char) -> bool {
    matches!(letter, '"' | '<' | '>' | '|' | '?' | '*' | ':' | ';')
}

/// External runners L1: what ends the last component of a path inside a longer text: its end, or a
/// separator (a place in the folder follows). Any other character goes on with the name: `engine-2`
/// is not `engine`.
fn ends_component(letter: char) -> bool {
    separator(letter) || ends_path(letter)
}

/// The components of `path` by its letters (module documentation), their case as it is written.
fn components(path: &Path) -> Vec<String> {
    let spelled = path.to_string_lossy().replace('/', r"\");
    let plain = spelled.strip_prefix(r"\\?\").unwrap_or(&spelled);
    let mut parts = Vec::new();
    for part in plain.split('\\') {
        match part {
            "" | "." => {}
            // Never the first one, the drive.
            ".." => parts.truncate(parts.len().saturating_sub(1).max(1)),
            part => parts.push(part.to_owned()),
        }
    }
    parts
}

/// A place on this machine, as two spellings of it are compared: its components, in lowercase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place(Vec<String>);

impl Place {
    /// `path` by its letters alone (module documentation).
    pub(crate) fn written(path: &Path) -> Self {
        Self(
            components(path)
                .iter()
                .map(|part| part.to_lowercase())
                .collect(),
        )
    }

    /// What `path` leads to now, every link of it resolved.
    pub(crate) fn on_disk(path: &Path) -> std::io::Result<Self> {
        std::fs::canonicalize(path).map(|resolved| Self::written(&resolved))
    }

    /// Fix round 1 of R2: what `path` leads to now or, where nothing is there, the nearest folder
    /// around it that is, which lies in a folder that is there exactly when `path` does; `None` when
    /// nothing of it resolves.
    pub(crate) fn nearest_on_disk(path: &Path) -> Option<Self> {
        path.ancestors().find_map(|at| Self::on_disk(at).ok())
    }

    /// Fix round 1 of R2: whether it is on a drive, its first component the drive's letter. A share
    /// resolves to `\\?\UNC\server\share`, whose first component is none.
    pub(crate) fn on_a_drive(&self) -> bool {
        match self.0.first().map(String::as_bytes) {
            Some([letter, b':']) => letter.is_ascii_lowercase(),
            // Outside Windows a path has no drive.
            _ => cfg!(not(windows)),
        }
    }

    /// Whether `other` is this place or lies inside it.
    pub(crate) fn holds(&self, other: &Self) -> bool {
        other.0.starts_with(&self.0)
    }
}

/// External runners L1: `text` with `mark` in place of `folder` wherever `folder` is written in it,
/// alone or as the beginning of a place in it, what follows left as it is; `None` when it is written
/// nowhere. By the letters: case, and `/` for `\`, make no difference, as in [`Place::written`].
pub(crate) fn named_in(text: &str, folder: &Path, mark: &str) -> Option<String> {
    let folder = folder.to_string_lossy();
    let folder = folder
        .strip_prefix(r"\\?\")
        .unwrap_or(&folder)
        .trim_end_matches(['\\', '/']);
    if folder.is_empty() {
        return None;
    }
    let mut marked = String::new();
    let mut named = false;
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        if let Some(after) = after_folder(rest, folder) {
            marked.push_str(mark);
            named = true;
            rest = after;
        } else {
            marked.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    named.then_some(marked)
}

/// What follows `folder` at the beginning of `text`; `None` when `text` does not begin with it, or
/// goes on with the name of another folder.
fn after_folder<'t>(text: &'t str, folder: &str) -> Option<&'t str> {
    let mut letters = text.chars();
    for expected in folder.chars() {
        if !same_letter(letters.next()?, expected) {
            return None;
        }
    }
    let after = letters.as_str();
    after
        .chars()
        .next()
        .is_none_or(ends_component)
        .then_some(after)
}

fn same_letter(left: char, right: char) -> bool {
    (separator(left) && separator(right)) || left.to_lowercase().eq(right.to_lowercase())
}

/// External runners L1: where `path` lies below `folder`, by the letters as two homes are compared,
/// its own case kept: empty for the folder itself, `None` for a path elsewhere.
pub(crate) fn below(path: &Path, folder: &Path) -> Option<PathBuf> {
    Place::written(folder)
        .holds(&Place::written(path))
        .then(|| {
            components(path)
                .into_iter()
                .skip(components(folder).len())
                .collect()
        })
}

/// Fix round 1 of L1: the paths on a drive that `text` names, wherever they stand in it (in a JSON
/// text or a web address too, their separators doubled or not), each as the two texts it may be: up
/// to what ends a path ([`ends_path`]), and up to the first character before that which a name may
/// hold but which parts texts as well. A letter or a digit before the drive's makes it none:
/// `http://`. Not known here: a path a space ends (`engine 2` is a folder's name), and one whose
/// characters are written otherwise (`%20`).
fn paths_in(text: &str) -> impl Iterator<Item = [&Path; 2]> {
    text.char_indices().filter_map(move |(at, letter)| {
        let path = &text[at..];
        let begins = text[..at]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_alphanumeric());
        let on_a_drive = letter.is_ascii_alphabetic()
            && path[1..].starts_with(':')
            && path[2..].starts_with(separator);
        if !(begins && on_a_drive) {
            return None;
        }
        let end = path[2..].find(ends_path).map_or(path.len(), |end| end + 2);
        let whole = &path[..end];
        let parted = whole.find([',', '\'', ')', ']', '}']).unwrap_or(end);
        Some([Path::new(whole), Path::new(&whole[..parted])])
    })
}

/// Fix round 1 of L1: a folder by its letters and, while it is there, as the disk resolves it now: a
/// link to it, or a short name of it, is that folder too.
struct Folder {
    written: Place,
    on_disk: Option<Place>,
}

impl Folder {
    fn of(folder: &Path) -> Self {
        Self {
            written: Place::written(folder),
            on_disk: Place::on_disk(folder).ok(),
        }
    }

    /// Whether one of the two texts `path` may be is this folder or lies in it.
    fn holds(&self, path: [&Path; 2]) -> bool {
        path.into_iter().any(|path| {
            self.written.holds(&Place::written(path))
                || self.on_disk.as_ref().is_some_and(|folder| {
                    Place::nearest_on_disk(path).is_some_and(|place| folder.holds(&place))
                })
        })
    }
}

/// Fix round 1 of L1: whether `text` names a path on a drive that is neither `folder` nor in it.
pub(crate) fn names_another(text: &str, folder: &Path) -> bool {
    let folder = Folder::of(folder);
    paths_in(text).any(|path| !folder.holds(path))
}

/// Fix round 1 of L1: whether `text` still names the folder `left`, or a place in it, that is not in
/// the folder `now`, however it is written: as [`named_in`] finds one (right after an option's letter
/// too, `-Id:/engine`) and as [`paths_in`] does.
pub(crate) fn names_left(text: &str, left: &Path, now: &Path) -> bool {
    let named = |folder: &Path| named_in(text, folder, "").is_some();
    let (from, to) = (Folder::of(left), Folder::of(now));
    (named(left) && !named(now)) || paths_in(text).any(|path| from.holds(path) && !to.holds(path))
}

/// Whether `path` names a folder as a `home` does: absolute, on a drive of this machine and written
/// out, without a `..` component.
pub(crate) fn folder_named(path: &Path) -> bool {
    let on_a_drive = match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        // Outside Windows a path has no drive.
        _ => cfg!(not(windows)),
    };
    on_a_drive
        && path.is_absolute()
        && !path
            .to_string_lossy()
            .split(['/', '\\'])
            .any(|part| part == "..")
}

/// Fix round 1 of R2: the paths the argument `argument` of a program names: of the whole of it and of
/// what follows each `=` and `;` in it (`name=path`, a list of paths), each also up to its next `;`,
/// those that are absolute and on a drive. Any other text is no path here: which folder a relative
/// one is of is the program's to say.
pub(crate) fn paths_named(argument: &str) -> impl Iterator<Item = &Path> {
    std::iter::once(argument)
        .chain(
            argument
                .match_indices(['=', ';'])
                .map(move |(at, _)| &argument[at + 1..]),
        )
        .flat_map(|text| std::iter::once(text).chain(text.split_once(';').map(|(path, _)| path)))
        .map(Path::new)
        .filter(|path| path.is_absolute() && Place::written(path).on_a_drive())
}
