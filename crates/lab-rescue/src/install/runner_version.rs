// SPDX-License-Identifier: AGPL-3.0-only

//! External runners L2 (`contracts/external-runner-declaration.md`, "The second version",
//! *Versions*): which versions of a program its host serves, and which one is in a folder.
//!
//! - **Where the version is read**: `file`, a file of the program's own folder; with `pointer` the text
//!   or number that JSON pointer leads to in it, without one the file version of its version resource
//!   ([`file_version`]), which a program or a library of this system may carry. Nothing is run. A
//!   declaration that names no `file`, and a file that says no version, is a version that was not read
//!   (`read` `false`), never a guess. Fix round 1: so is one in a file of more than [`MAX_FILE_BYTES`],
//!   which is not read whole, that failure its `cause`; and an answer reads the file once.
//! - **The range**: `min` and `max`, one of them at least, each numbers parted by `.`, both included.
//!   A bound is compared on the numbers it writes: `max` `2.4` takes every 2.4. Of a version the
//!   numbers it begins with count, after a `v`: `v2.4.1-beta.2` is 2, 4, 1. One that begins with none is
//!   shown and neither in the range nor outside it (`in_range` `null`).
//! - A version outside the range refuses nothing: the program is updated freely, and a person sees it.

use super::external_runner::text_at;
use super::files;
use crate::cli_line;
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_lab_ops::overview::read_bounded;
use serde_json::{Value, json};
use std::cmp::Ordering;
use std::path::Path;

/// Fix round 1: the largest file a version is read from: a library's resources lie behind its code, so
/// most of it is read for them.
pub(crate) const MAX_FILE_BYTES: u64 = 64 * 1_024 * 1_024;

/// The members of `versions`.
const FILE: &str = "file";
const POINTER: &str = "pointer";
const MIN: &str = "min";
const MAX: &str = "max";
const MEMBERS: [&str; 4] = [FILE, POINTER, MIN, MAX];

/// The versions of a program its host serves, and where the version of one is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Versions {
    /// The relative path in the program's own folder.
    file: Option<String>,
    pointer: Option<String>,
    min: Option<Bound>,
    max: Option<Bound>,
}

/// One end of the range: the text, and its numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Bound {
    text: String,
    numbers: Vec<u64>,
}

impl Bound {
    /// The bound `text` writes: numbers parted by `.` and nothing else.
    fn of(text: String) -> Option<Self> {
        let plain = text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.');
        let numbers = numbers(&text).filter(|_| plain && !text.ends_with('.'))?;
        Some(Self { text, numbers })
    }

    /// How the version `version` is to this bound, on the numbers the bound writes; one the version
    /// does not write is 0.
    fn compared(&self, version: &[u64]) -> Ordering {
        let written = (0..self.numbers.len()).map(|at| version.get(at).copied().unwrap_or(0));
        written.cmp(self.numbers.iter().copied())
    }
}

/// The numbers the version `text` begins with, after a `v`; `None` for one that begins with none.
fn numbers(text: &str) -> Option<Vec<u64>> {
    let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let end = text
        .find(|letter: char| !letter.is_ascii_digit() && letter != '.')
        .unwrap_or(text.len());
    text[..end]
        .trim_end_matches('.')
        .split('.')
        .map(|part| part.parse().ok())
        .collect()
}

impl Versions {
    /// The member `versions` of a declaration, `value`; `invalid` is the declaration's refusal at a
    /// JSON pointer.
    pub(crate) fn of(value: &Value, invalid: &dyn Fn(&str) -> Outcome) -> Result<Self, Outcome> {
        let at = |name: &str| invalid(&format!("/versions/{name}"));
        let members = value
            .as_object()
            .filter(|members| members.keys().all(|name| MEMBERS.contains(&name.as_str())))
            .ok_or_else(|| invalid("/versions"))?;
        let text = |name: &str| -> Result<Option<String>, Outcome> {
            match members.get(name) {
                None => Ok(None),
                Some(Value::String(text)) => Ok(Some(text.clone())),
                Some(_) => Err(at(name)),
            }
        };
        let bound = |name: &str| -> Result<Option<Bound>, Outcome> {
            match text(name)? {
                None => Ok(None),
                Some(text) => Bound::of(text).map(Some).ok_or_else(|| at(name)),
            }
        };
        let versions = Self {
            file: text(FILE)?,
            pointer: text(POINTER)?,
            min: bound(MIN)?,
            max: bound(MAX)?,
        };
        if versions
            .file
            .as_deref()
            .is_some_and(|file| !super::runner_declaration::names_a_file(file))
        {
            return Err(at(FILE));
        }
        if versions
            .pointer
            .as_deref()
            .is_some_and(|pointer| versions.file.is_none() || !pointer.starts_with('/'))
        {
            return Err(at(POINTER));
        }
        match (&versions.min, &versions.max) {
            (None, None) => Err(invalid("/versions")),
            (Some(min), Some(max)) if max.compared(&min.numbers) == Ordering::Greater => {
                Err(at(MAX))
            }
            _ => Ok(versions),
        }
    }

    /// What an answer says of the version of the program in the folder `home`: `min` and `max` as the
    /// declaration writes them, `file` where it is read, `version` (`null` when it was not read), `read`,
    /// `in_range` (`null` when that cannot be told) and, for a file that could not be read, its failure
    /// as `cause`.
    pub(crate) fn of_program(&self, home: &Path) -> Value {
        let file = self
            .file
            .as_deref()
            .map(|file| files::join_relative(home, file));
        let (version, unread) = match file.as_deref().map(|file| self.read(file)) {
            None => (None, None),
            Some(Ok(version)) => (version, None),
            Some(Err(unread)) => (None, Some(unread)),
        };
        let in_range = version
            .as_deref()
            .and_then(numbers)
            .map(|numbers| self.takes(&numbers));
        let written = |bound: &Option<Bound>| bound.as_ref().map(|bound| bound.text.clone());
        let mut row = json!({
            "min": written(&self.min),
            "max": written(&self.max),
            "file": file.as_deref().map(files::plain),
            "version": version,
            "read": version.is_some(),
            "in_range": in_range,
        });
        if let Some(unread) = unread {
            let detail = cli_line::detail().unwrap_or(Detail::Full);
            row["cause"] = cli_line::outcome_value(&unread, detail);
        }
        row
    }

    /// The version the file at `path` says; `None` when it reads and says none. One of more than
    /// [`MAX_FILE_BYTES`] is `mcp_file_too_large` (`path`, `limit_bytes`).
    fn read(&self, path: &Path) -> Result<Option<String>, Outcome> {
        #[cfg(test)]
        reads::note();
        let bytes = read_bounded(path, MAX_FILE_BYTES)?;
        let Some(pointer) = &self.pointer else {
            return Ok(file_version(&bytes));
        };
        let document = serde_json::from_slice::<Value>(files::without_bom(&bytes))
            .map_err(|error| files::json_failure(&error).path(path))?;
        Ok(text_at(&document, pointer))
    }

    /// Whether the version whose numbers are `version` is in the range.
    fn takes(&self, version: &[u64]) -> bool {
        self.min
            .as_ref()
            .is_none_or(|min| min.compared(version) != Ordering::Less)
            && self
                .max
                .as_ref()
                .is_none_or(|max| max.compared(version) != Ordering::Greater)
    }
}

/// The file version (`a.b.c.d`) of the program or library whose bytes are `image`: that of its version
/// resource, the first one, found by the PE format's own tables. `None` for a file of another kind, one
/// without that resource and one whose version is all zeros, which says none.
pub(crate) fn file_version(image: &[u8]) -> Option<String> {
    /// The place of the resources in the optional header's list of directories.
    const RESOURCES: usize = 2;
    /// The type of a version resource (`RT_VERSION`).
    const VERSION: usize = 16;
    /// What an entry of a resource folder that leads to a folder below it has added to its offset.
    const FOLDER: usize = 0x8000_0000;
    /// The signature of the resource's fixed part (`VS_FIXEDFILEINFO`), and where that part begins:
    /// after three lengths and `VS_VERSION_INFO` in UTF-16 with its end, on a multiple of four.
    const SIGNATURE: usize = 0xFEEF_04BD;
    const FIXED: usize = 40;

    let two = |at: usize| -> Option<usize> {
        let bytes = image.get(at..at.checked_add(2)?)?;
        Some(usize::from(u16::from_le_bytes(bytes.try_into().ok()?)))
    };
    let four = |at: usize| -> Option<usize> {
        let bytes = image.get(at..at.checked_add(4)?)?;
        usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
    };
    if !image.starts_with(b"MZ") {
        return None;
    }
    let header = four(0x3C)?;
    if image.get(header..header.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let sections = two(header + 6)?;
    let optional = header + 24;
    let directories = optional
        + match two(optional)? {
            0x10B => 96,
            0x20B => 112,
            _ => return None,
        };
    if four(directories - 4)? <= RESOURCES {
        return None;
    }
    let table = optional + two(header + 20)?;
    // Where in the file the address `address` of the loaded image is.
    let place = |address: usize| -> Option<usize> {
        (0..sections).find_map(|section| {
            let section = table + section * 40;
            let below = address.checked_sub(four(section + 12)?)?;
            if below < four(section + 16)? {
                four(section + 20)?.checked_add(below)
            } else {
                None
            }
        })
    };
    let root = place(four(directories + RESOURCES * 8)?)?;
    // The offset, from the root, that the resource folder at `folder` gives for `wanted`, or for its
    // first entry.
    let entry = |folder: usize, wanted: Option<usize>| -> Option<usize> {
        let count = two(folder + 12)? + two(folder + 14)?;
        (0..count).find_map(|at| {
            let at = folder + 16 + at * 8;
            let named = four(at)?;
            if wanted.is_none_or(|wanted| wanted == named) {
                four(at + 4)
            } else {
                None
            }
        })
    };
    // By type, then the first by name, then the first by language.
    let mut found = entry(root, Some(VERSION))?;
    for _ in 0..2 {
        found = entry(root + found.checked_sub(FOLDER)?, None)?;
    }
    let version = place(four(root + found)?)?;
    if four(version + FIXED)? != SIGNATURE {
        return None;
    }
    let (high, low) = (four(version + FIXED + 8)?, four(version + FIXED + 12)?);
    let parts = [high >> 16, high & 0xFFFF, low >> 16, low & 0xFFFF];
    parts
        .iter()
        .any(|part| *part != 0)
        .then(|| parts.map(|part| part.to_string()).join("."))
}

/// Test builds only: how many files this thread read for a version, which the gate that pins one read of
/// an answer reads.
#[cfg(test)]
pub(crate) mod reads {
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<usize> = const { Cell::new(0) };
    }

    /// One more file read.
    pub(crate) fn note() {
        COUNT.set(COUNT.get() + 1);
    }

    /// How many were read since the last call.
    pub(crate) fn take() -> usize {
        COUNT.take()
    }
}

#[cfg(test)]
pub(crate) mod image {
    /// The bytes of a library with nothing in it but a version resource of the file version `version`:
    /// the headers of a 64-bit image and one section, laid out as a linker does.
    pub(crate) fn of_version(version: [u16; 4]) -> Vec<u8> {
        const HEADER: usize = 0x80;
        const OPTIONAL: usize = HEADER + 24;
        const OPTIONAL_BYTES: u16 = 240;
        const TABLE: usize = OPTIONAL + OPTIONAL_BYTES as usize;
        /// The section: its place in the file and its address in the loaded image.
        const SECTION: usize = 0x400;
        const ADDRESS: u32 = 0x1000;
        let mut image = vec![0_u8; SECTION + 0x200];
        let mut put = |at: usize, bytes: &[u8]| image[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"MZ");
        put(0x3C, &(HEADER as u32).to_le_bytes());
        put(HEADER, b"PE\0\0");
        put(HEADER + 6, &1_u16.to_le_bytes());
        put(HEADER + 20, &OPTIONAL_BYTES.to_le_bytes());
        put(OPTIONAL, &0x20B_u16.to_le_bytes());
        put(OPTIONAL + 108, &16_u32.to_le_bytes());
        put(OPTIONAL + 112 + 2 * 8, &ADDRESS.to_le_bytes());
        put(TABLE + 12, &ADDRESS.to_le_bytes());
        put(TABLE + 16, &0x200_u32.to_le_bytes());
        put(TABLE + 20, &(SECTION as u32).to_le_bytes());
        // Three folders of one entry each, the type, the name and the language, then the data's place.
        for (folder, id, leads_to) in [
            (0_usize, 16_u32, 0x8000_0018_u32),
            (0x18, 1, 0x8000_0030),
            (0x30, 1033, 0x48),
        ] {
            put(SECTION + folder + 14, &1_u16.to_le_bytes());
            put(SECTION + folder + 16, &id.to_le_bytes());
            put(SECTION + folder + 20, &leads_to.to_le_bytes());
        }
        put(SECTION + 0x48, &(ADDRESS + 0x60).to_le_bytes());
        put(SECTION + 0x4C, &92_u32.to_le_bytes());
        let key = "VS_VERSION_INFO"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        put(SECTION + 0x60, &92_u16.to_le_bytes());
        put(SECTION + 0x62, &52_u16.to_le_bytes());
        put(SECTION + 0x66, &key);
        put(SECTION + 0x60 + 40, &0xFEEF_04BD_u32.to_le_bytes());
        for (at, part) in [(8, 1), (10, 0), (12, 3), (14, 2)] {
            put(SECTION + 0x60 + 40 + at, &version[part].to_le_bytes());
        }
        image
    }
}
