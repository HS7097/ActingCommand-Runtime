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

use std::path::{Component, Path, Prefix};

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
