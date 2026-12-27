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
//!
//! External runners L1: where a longer text, an argument, names a folder or a place in it
//! ([`named_in`]), by the same letters.

use std::path::{Component, Path, Prefix};

/// External runners L1: what ends the last component of a path inside a longer text: a separator (a
/// place in the folder follows), a character no file name holds, or `;`, which parts a list of
/// paths. Any other character goes on with the name: `engine-2` is not `engine`.
const COMPONENT_ENDS: [char; 10] = ['\\', '/', '"', '<', '>', '|', '?', '*', ':', ';'];

/// A place on this machine, as two spellings of it are compared: its components, in lowercase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place(Vec<String>);

impl Place {
    /// `path` by its letters alone (module documentation).
    pub(crate) fn written(path: &Path) -> Self {
        let spelled = path.to_string_lossy().replace('/', r"\").to_lowercase();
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
        Self(parts)
    }

    /// What `path` leads to now, every link of it resolved.
    pub(crate) fn on_disk(path: &Path) -> std::io::Result<Self> {
        std::fs::canonicalize(path).map(|resolved| Self::written(&resolved))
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
        .is_none_or(|next| COMPONENT_ENDS.contains(&next))
        .then_some(after)
}

fn same_letter(left: char, right: char) -> bool {
    let separator = |letter: char| matches!(letter, '\\' | '/');
    (separator(left) && separator(right)) || left.to_lowercase().eq(right.to_lowercase())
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
