// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #479 APP-SYS (since 0.12.116; `contracts/resource-declarations.md`, "The applications
//! table"): a game root's applications table, `applications.json`
//! (`actingcommand.applications.v1`), declares the game's application per server. One server's
//! application may be known by another identifier on another device system (an Android package
//! name, an iOS bundle identifier), so a server's entry may write, beside its `application_id`, the
//! member `system_application_ids`: a list of rows `{system, application_id}`, `system` a word of
//! the closed pair `android`, `ios`. A system without a row takes the entry's `application_id`, so
//! a table without the member reads as before, byte for byte.
//!
//! ```json
//! "servers": {"test": {
//!   "application_id": "com.example.neutral", "label": "Test",
//!   "system_application_ids": [{"system": "ios", "application_id": "com.example.Neutral-Phone"}]
//! }}
//! ```
//!
//! [`server_application_id`] is the one rule of every reader of the application a server declares
//! for an instance (the Runtime's idle action, which checks that it is the instance's own; the
//! Lab's `instance add`), and [`check_system_application_ids`] the one check of the member every
//! resource tool runs (`resource validate`, `package bundle`, `standard-pack check`). Nothing here
//! names a game or an application.

use crate::DeviceSystem;
use serde_json::Value;
use std::fmt;

/// The table's file at a game root.
pub const STANDARD_PACK_APPLICATIONS_FILE: &str = "applications.json";
/// The member of a server's entry that writes its application per device system.
pub const SYSTEM_APPLICATION_IDS_MEMBER: &str = "system_application_ids";
/// The `package` revision a bundle zip whose `applications.json` writes
/// [`SYSTEM_APPLICATION_IDS_MEMBER`] in a server's entry needs (`contracts/component-interfaces.md`,
/// the `package` row 41).
pub const SYSTEM_APPLICATION_IDS_PACKAGE_REVISION: u64 = 41;
/// The table's member that holds the servers' entries.
const SERVERS: &str = "servers";
/// A row's member naming its device system.
const SYSTEM: &str = "system";
/// A row's (and a server entry's) member naming an application.
const APPLICATION_ID: &str = "application_id";
/// The longest application id a row writes, in bytes (the entry's own bound in `resource
/// validate`).
const MAX_APPLICATION_ID_BYTES: usize = 255;
/// The device systems a row may name, in the order their words are told.
const SYSTEMS: [DeviceSystem; 2] = [DeviceSystem::Android, DeviceSystem::Ios];

/// What is wrong with a server's `system_application_ids`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemApplicationIdsProblem {
    /// The member is no list of 1 to 2 rows.
    NotRows,
    /// A row is no object.
    RowNotObject,
    /// A row lacks this member.
    MemberMissing,
    /// A row holds a member other than `system` and `application_id`.
    MemberUnknown,
    /// `system` is no word of the closed pair `android`, `ios`; `found` is what it holds, as JSON.
    SystemUnknown { found: String },
    /// `system` names the system the row `first` named already.
    SystemTwice { first: usize },
    /// `application_id` is no identifier of the form of the row's `system`; `found` is what it
    /// holds, as JSON.
    ApplicationIdInvalid { system: DeviceSystem, found: String },
}

/// One issue of a server's `system_application_ids`, with its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemApplicationIdsIssue {
    /// The server whose entry holds the member.
    pub server: String,
    /// The row the issue is in, by its index in the list; `None` for the member as a whole.
    pub row: Option<usize>,
    /// The row's member the issue is about; `None` for the row as a whole.
    pub member: Option<String>,
    pub problem: SystemApplicationIdsProblem,
}

impl SystemApplicationIdsIssue {
    /// The place as the table's own messages name one:
    /// `servers.<server>.system_application_ids`, then `[<row>]` and `.<member>`.
    pub fn place(&self) -> String {
        let mut place = format!("{SERVERS}.{}.{SYSTEM_APPLICATION_IDS_MEMBER}", self.server);
        if let Some(row) = self.row {
            place.push_str(&format!("[{row}]"));
        }
        if let Some(member) = &self.member {
            place.push('.');
            place.push_str(member);
        }
        place
    }

    /// The same place as a JSON pointer into the table:
    /// `/servers/<server>/system_application_ids`, then `/<row>` and `/<member>`.
    pub fn json_pointer(&self) -> String {
        let token = |text: &str| text.replace('~', "~0").replace('/', "~1");
        let mut pointer = format!(
            "/{SERVERS}/{}/{SYSTEM_APPLICATION_IDS_MEMBER}",
            token(&self.server)
        );
        if let Some(row) = self.row {
            pointer.push_str(&format!("/{row}"));
        }
        if let Some(member) = &self.member {
            pointer.push('/');
            pointer.push_str(&token(member));
        }
        pointer
    }
}

impl fmt::Display for SystemApplicationIdsIssue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let place = self.place();
        match &self.problem {
            SystemApplicationIdsProblem::NotRows => write!(
                formatter,
                "{place} must be a list of 1 to {} rows {{system, application_id}}",
                SYSTEMS.len()
            ),
            SystemApplicationIdsProblem::RowNotObject => write!(
                formatter,
                "{place} must be an object {{system, application_id}}"
            ),
            SystemApplicationIdsProblem::MemberMissing => write!(formatter, "{place} is missing"),
            SystemApplicationIdsProblem::MemberUnknown => write!(
                formatter,
                "{place} is no member of a row (system, application_id)"
            ),
            SystemApplicationIdsProblem::SystemUnknown { found } => {
                write!(formatter, "{place} {found} is neither android nor ios")
            }
            SystemApplicationIdsProblem::SystemTwice { first } => write!(
                formatter,
                "{place} names the system of row {first} a second time"
            ),
            SystemApplicationIdsProblem::ApplicationIdInvalid {
                system: DeviceSystem::Android,
                found,
            } => write!(
                formatter,
                "{place} {found} is not a dotted Android application id of at most \
                 {MAX_APPLICATION_ID_BYTES} bytes"
            ),
            SystemApplicationIdsProblem::ApplicationIdInvalid {
                system: DeviceSystem::Ios,
                found,
            } => write!(
                formatter,
                "{place} {found} is not a dotted iOS bundle identifier of at most \
                 {MAX_APPLICATION_ID_BYTES} bytes"
            ),
        }
    }
}

/// Why a table names no application of a server for a device system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclaredApplicationIssue {
    /// The table has no entry of the server, or the entry has no row of the system and no
    /// `application_id` that is a string other than blanks.
    Undeclared,
    /// The entry's `system_application_ids` breaks its rules (whatever system was asked for).
    Rows(SystemApplicationIdsIssue),
}

/// The rows of `rows`, the member `system_application_ids` of the entry of the server `server`:
/// each its system and its application id, in the list's order. The first issue otherwise, in the
/// list's order: the member is a list of 1 to 2 rows; each row an object of exactly `system` and
/// `application_id`; `system` a word of the closed pair `android`, `ios`, and no system twice;
/// `application_id` a dotted identifier of at most 255 bytes of its system's form (Android's: each
/// segment a letter followed by letters, digits or `_`, as the entry's own `application_id`; iOS's:
/// each segment one or more letters, digits or `-`).
pub fn check_system_application_ids<'a>(
    server: &str,
    rows: &'a Value,
) -> Result<Vec<(DeviceSystem, &'a str)>, SystemApplicationIdsIssue> {
    let issue = |row: Option<usize>, member: Option<&str>, problem| SystemApplicationIdsIssue {
        server: server.to_owned(),
        row,
        member: member.map(str::to_owned),
        problem,
    };
    let list = rows
        .as_array()
        .filter(|list| !list.is_empty() && list.len() <= SYSTEMS.len())
        .ok_or_else(|| issue(None, None, SystemApplicationIdsProblem::NotRows))?;
    let mut checked: Vec<(DeviceSystem, &'a str)> = Vec::with_capacity(list.len());
    for (index, row) in list.iter().enumerate() {
        let at = Some(index);
        let members = row
            .as_object()
            .ok_or_else(|| issue(at, None, SystemApplicationIdsProblem::RowNotObject))?;
        if let Some(unknown) = members
            .keys()
            .find(|name| name.as_str() != SYSTEM && name.as_str() != APPLICATION_ID)
        {
            return Err(issue(
                at,
                Some(unknown.as_str()),
                SystemApplicationIdsProblem::MemberUnknown,
            ));
        }
        let word = members
            .get(SYSTEM)
            .ok_or_else(|| issue(at, Some(SYSTEM), SystemApplicationIdsProblem::MemberMissing))?;
        let system = word
            .as_str()
            .and_then(|word| SYSTEMS.into_iter().find(|system| system.as_str() == word))
            .ok_or_else(|| {
                issue(
                    at,
                    Some(SYSTEM),
                    SystemApplicationIdsProblem::SystemUnknown {
                        found: word.to_string(),
                    },
                )
            })?;
        if let Some(first) = checked.iter().position(|(named, _)| *named == system) {
            return Err(issue(
                at,
                Some(SYSTEM),
                SystemApplicationIdsProblem::SystemTwice { first },
            ));
        }
        let id = members.get(APPLICATION_ID).ok_or_else(|| {
            issue(
                at,
                Some(APPLICATION_ID),
                SystemApplicationIdsProblem::MemberMissing,
            )
        })?;
        let application_id = id
            .as_str()
            .filter(|id| application_id_form(system, id))
            .ok_or_else(|| {
                issue(
                    at,
                    Some(APPLICATION_ID),
                    SystemApplicationIdsProblem::ApplicationIdInvalid {
                        system,
                        found: id.to_string(),
                    },
                )
            })?;
        checked.push((system, application_id));
    }
    Ok(checked)
}

/// The application the table `table` declares for the server `server` on the device system
/// `system`: the `application_id` of the row of `system` in the entry's `system_application_ids`
/// when it writes one (the member checked whole first, by [`check_system_application_ids`]), else
/// the entry's `application_id`, a string other than blanks. A table without the member answers
/// what it answered before, for either system.
pub fn server_application_id<'a>(
    table: &'a Value,
    server: &str,
    system: DeviceSystem,
) -> Result<&'a str, DeclaredApplicationIssue> {
    let entry = table
        .get(SERVERS)
        .and_then(|servers| servers.get(server))
        .ok_or(DeclaredApplicationIssue::Undeclared)?;
    if let Some(rows) = entry.get(SYSTEM_APPLICATION_IDS_MEMBER) {
        let rows =
            check_system_application_ids(server, rows).map_err(DeclaredApplicationIssue::Rows)?;
        if let Some((_, application_id)) = rows.into_iter().find(|(named, _)| *named == system) {
            return Ok(application_id);
        }
    }
    entry
        .get(APPLICATION_ID)
        .and_then(Value::as_str)
        .filter(|application_id| !application_id.trim().is_empty())
        .ok_or(DeclaredApplicationIssue::Undeclared)
}

/// Whether the table `bytes` (a leading byte order mark skipped) writes
/// `system_application_ids` in a server's entry, whatever it holds: a bundle zip that carries such
/// a table needs [`SYSTEM_APPLICATION_IDS_PACKAGE_REVISION`]. A file that does not read as JSON
/// writes none (the bundle's own check refuses it, so it is never built into a zip).
pub fn applications_write_system_ids(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .as_ref()
        .and_then(|table| table.get(SERVERS))
        .and_then(Value::as_object)
        .is_some_and(|servers| {
            servers
                .values()
                .any(|entry| entry.get(SYSTEM_APPLICATION_IDS_MEMBER).is_some())
        })
}

/// Whether `id` is of the form of `system`: at most 255 bytes, two or more segments split by `.`;
/// Android's each a letter followed by letters, digits or `_`, iOS's each one or more letters,
/// digits or `-`.
fn application_id_form(system: DeviceSystem, id: &str) -> bool {
    id.len() <= MAX_APPLICATION_ID_BYTES
        && id.contains('.')
        && id.split('.').all(|segment| match system {
            DeviceSystem::Android => {
                let mut characters = segment.chars();
                characters
                    .next()
                    .is_some_and(|first| first.is_ascii_alphabetic())
                    && characters
                        .all(|character| character.is_ascii_alphanumeric() || character == '_')
            }
            DeviceSystem::Ios => {
                !segment.is_empty()
                    && segment
                        .chars()
                        .all(|character| character.is_ascii_alphanumeric() || character == '-')
            }
        })
}

#[cfg(test)]
#[path = "gate_479_app_sys.rs"]
mod gate_479_app_sys;
