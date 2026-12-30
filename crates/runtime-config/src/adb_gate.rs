// SPDX-License-Identifier: AGPL-3.0-only

//! The `adb_gate` section (since 0.12.195; `contracts/runtime-config.md`, "The `adb_gate`
//! section"): which adb server the Runtime and its programs use, and by what rules the adb gate
//! before it judges who connects.
//!
//! - `server_port`: the TCP port of this machine the adb server listens on, `1..=65535`; adb's own,
//!   5037, unless the configuration names another.
//! - `mode` (since 0.12.197): how the gate handles an unlisted program on a managed device ([`Mode`]).
//! - `allow` (since 0.12.197): programs registered to speak to the adb server directly, each its
//!   full path and its file's SHA-256, with `sha256:` before it or without ([`AllowedProgram`]), at most
//!   [`MAX_ALLOWED_PROGRAMS`]. An adb is none: only the protected one passes, and it needs no entry.
//! - `check_device_registration`: whether the gate checks if a device an unlisted program wants
//!   to reach is managed by the Runtime. Turning this off changes no other check.
//!
//! The Runtime reads the port once, at its assembly, so an instruction may not change it: every adb
//! connection it holds is on the server it started with. The Lab, the deploy check and the watchdog
//! read it from the configuration document they have before them ([`server_port`], [`of_file`]). It
//! reaches an adb child in that child's environment alone (`actingcommand_contract::adb_child`). The
//! other rules an instruction changes while the Runtime runs, which tells the gate at once; where no
//! Runtime runs the watchdog tells it the file's. The defaults live in the defaults file. A value of
//! another type is `config_value_invalid` (`wrong_type`), one outside the range, 0 included,
//! `config_value_invalid` (`out_of_range`), each naming the key; an entry of `allow` is refused the
//! same way, with what is wrong with it.

use crate::codes::ConfigValueProblem;
use crate::defaults::shipped_scalar;
use crate::effective::ConfigFailure;
use crate::resolve::file_value;
use crate::table::{
    DefaultSource, FilePath, KeyName, KeyRange, KeyRow, NotSettable, Settable, ValueType,
};
use crate::value::parse_value;
use actingcommand_contract::FactScalar;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

/// The section's name: the first segment of its keys.
pub const SECTION: &str = "adb_gate";
/// The TCP port of this machine the adb server listens on.
pub const SERVER_PORT: &str = "adb_gate.server_port";
/// How the gate handles an unlisted program on a managed device.
pub const MODE: &str = "adb_gate.mode";
/// Programs registered to speak to the adb server directly.
pub const ALLOW: &str = "adb_gate.allow";
/// Whether the gate checks device registration for unlisted programs.
pub const CHECK_DEVICE_REGISTRATION: &str = "adb_gate.check_device_registration";
/// The most programs `allow` names. Schema.
pub const MAX_ALLOWED_PROGRAMS: usize = 64;

/// The words of `mode`. Schema.
const MODE_TOKENS: &[&str] = &["enforce", "observe", "off"];

/// The bounds of `server_port`: a TCP port, and never 0, which names none. Schema.
const SERVER_PORT_RANGE: KeyRange = KeyRange::Integer {
    min: 1,
    max: 65_535,
};

/// The section as the configuration file and the defaults file write it: its members may be left
/// out and none is unknown (M387 §5.3).
// Interface anchor `actingd-config` revision 72 (contracts/component-interfaces.md): a Runtime
// before it refuses a file that names the section, because the file denies unknown members; a file
// that does not name it keeps its revision.
// Interface anchor `actingd-config` revision 76 (contracts/component-interfaces.md): a Runtime
// before it refuses a section that names `mode` or `allow`, because the section denies unknown
// members; a file that names neither keeps its revision.
// Interface anchor `actingd-config` revision 79 (contracts/component-interfaces.md): the same
// applies to `check_device_registration`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AdbGateFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    server_port: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    allow: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    check_device_registration: Option<Value>,
}

const SERVER_PORT_ROW: KeyRow = KeyRow {
    name: KeyName::Exact(SERVER_PORT),
    file_path: FilePath::Key,
    value_type: ValueType::Integer,
    range: SERVER_PORT_RANGE,
    default: DefaultSource::File,
    // Read once by the assembly: what is connected to a server stays on it.
    settable: Settable::No(NotSettable::ReadAtAssembly),
    reader: "adb gate S0",
    since: "0.12.195",
};

const MODE_ROW: KeyRow = KeyRow {
    name: KeyName::Exact(MODE),
    file_path: FilePath::Key,
    value_type: ValueType::String,
    range: KeyRange::Tokens(MODE_TOKENS),
    default: DefaultSource::File,
    // The Runtime tells the gate at once, which judges the next request by it.
    settable: Settable::Yes,
    reader: "adb gate S3",
    since: "0.12.197",
};

const ALLOW_ROW: KeyRow = KeyRow {
    name: KeyName::Exact(ALLOW),
    file_path: FilePath::Key,
    value_type: ValueType::List,
    range: KeyRange::Any,
    default: DefaultSource::File,
    // As the mode; the gate judges the next connection by it.
    settable: Settable::Yes,
    reader: "adb gate S3",
    since: "0.12.197",
};

const CHECK_DEVICE_REGISTRATION_ROW: KeyRow = KeyRow {
    name: KeyName::Exact(CHECK_DEVICE_REGISTRATION),
    file_path: FilePath::Key,
    value_type: ValueType::Boolean,
    range: KeyRange::Any,
    default: DefaultSource::File,
    settable: Settable::Yes,
    reader: "adb gate device registration",
    since: "0.12.203",
};

/// One row per key of the section.
pub(crate) static ROWS: &[KeyRow] = &[
    SERVER_PORT_ROW,
    MODE_ROW,
    ALLOW_ROW,
    CHECK_DEVICE_REGISTRATION_ROW,
];

/// Device registration policy. The protected adb, caller identity, server and external step
/// restrictions apply in every mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Refuses unlisted programs on managed devices when the check is on.
    #[default]
    Enforce,
    /// Counts such requests instead of refusing them.
    Observe,
    /// Skips the registration check and leaves other adb servers running.
    Off,
}

impl Mode {
    const ALL: [Self; 3] = [Self::Enforce, Self::Observe, Self::Off];

    pub const fn word(self) -> &'static str {
        match self {
            Self::Enforce => "enforce",
            Self::Observe => "observe",
            Self::Off => "off",
        }
    }

    pub fn named(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.word() == word)
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.word())
    }
}

/// A program registered to speak to the adb server directly: an entry of `allow`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedProgram {
    /// Its file's full path.
    pub program: PathBuf,
    /// The SHA-256 of that file, in 64 lowercase hexadecimal digits.
    pub sha256: String,
}

/// What the gate judges by, as the Runtime and the watchdog tell it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub mode: Mode,
    pub allow: Vec<AllowedProgram>,
    #[serde(default = "check_by_default")]
    pub check_device_registration: bool,
}

// Rules sent by an earlier keeper omit the switch. Only an explicit false disables it.
const fn check_by_default() -> bool {
    true
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            allow: Vec::new(),
            check_device_registration: check_by_default(),
        }
    }
}

/// The `adb_gate` section in effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbGateConfig {
    pub server_port: u16,
    pub rules: Rules,
}

/// Whether the file at `path` goes by adb's own name.
pub fn is_adb(path: &Path) -> bool {
    path.file_stem()
        .is_some_and(|stem| stem.eq_ignore_ascii_case("adb"))
}

/// The port `value`, the key's scalar, names; `config_value_invalid` for one that is no TCP port.
fn port(value: Option<FactScalar>) -> Result<u16, ConfigFailure> {
    let invalid =
        |problem| ConfigFailure::invalid_value(SERVER_PORT, problem).with_range(SERVER_PORT_RANGE);
    match value {
        Some(FactScalar::Integer(number)) => u16::try_from(number)
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| invalid(ConfigValueProblem::OutOfRange)),
        _ => Err(invalid(ConfigValueProblem::WrongType)),
    }
}

fn mode(value: Option<FactScalar>) -> Result<Mode, ConfigFailure> {
    let invalid = |problem| ConfigFailure::invalid_value(MODE, problem);
    match value {
        Some(FactScalar::String(word)) => {
            Mode::named(&word).ok_or_else(|| invalid(ConfigValueProblem::OutOfRange))
        }
        _ => Err(invalid(ConfigValueProblem::WrongType)),
    }
}

fn check_device_registration(value: Option<FactScalar>) -> Result<bool, ConfigFailure> {
    match value {
        Some(FactScalar::Boolean(enabled)) => Ok(enabled),
        _ => Err(ConfigFailure::invalid_value(
            CHECK_DEVICE_REGISTRATION,
            ConfigValueProblem::WrongType,
        )),
    }
}

/// The programs `value`, the key's scalar, lists; `config_value_invalid` for a list that is none, one
/// that is too long and an entry that names no program the gate could tell.
fn allow(value: Option<FactScalar>) -> Result<Vec<AllowedProgram>, ConfigFailure> {
    let invalid = |problem| ConfigFailure::invalid_value(ALLOW, problem);
    let Some(FactScalar::String(text)) = value else {
        return Err(invalid(ConfigValueProblem::WrongType));
    };
    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(&text) else {
        return Err(invalid(ConfigValueProblem::WrongType));
    };
    if entries.len() > MAX_ALLOWED_PROGRAMS {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    let programs = entries
        .iter()
        .map(|entry| {
            entry
                .as_object()
                .ok_or(ConfigValueProblem::WrongType)
                .and_then(allowed_program)
                .map_err(invalid)
        })
        .collect::<Result<Vec<_>, _>>()?;
    // Two spellings of one path would say two things of one program.
    let named = programs
        .iter()
        .map(|allowed| allowed.program.as_os_str().to_ascii_lowercase())
        .collect::<BTreeSet<_>>();
    if named.len() != programs.len() {
        return Err(invalid(ConfigValueProblem::SectionCheck));
    }
    Ok(programs)
}

fn allowed_program(entry: &Map<String, Value>) -> Result<AllowedProgram, ConfigValueProblem> {
    const PROGRAM: &str = "program";
    const SHA256: &str = "sha256";
    if entry.keys().any(|name| name != PROGRAM && name != SHA256) {
        return Err(ConfigValueProblem::MemberUnknown);
    }
    let text = |name: &str| {
        entry
            .get(name)
            .ok_or(ConfigValueProblem::RequiredMissing)?
            .as_str()
            .ok_or(ConfigValueProblem::WrongType)
    };
    let program = PathBuf::from(text(PROGRAM)?);
    let sha256 = text(SHA256)?;
    // The record of a refused program writes the digest with this before it; from here on it is without.
    let sha256 = sha256.strip_prefix("sha256:").unwrap_or(sha256);
    if !program.is_absolute() {
        return Err(ConfigValueProblem::PathNotAbsolute);
    }
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(ConfigValueProblem::Sha256Invalid);
    }
    if is_adb(&program) {
        return Err(ConfigValueProblem::SectionCheck);
    }
    Ok(AllowedProgram {
        program,
        sha256: sha256.to_owned(),
    })
}

/// The section of the configuration in effect, whose values `value` gives.
pub(crate) fn in_effect(
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<AdbGateConfig, ConfigFailure> {
    Ok(AdbGateConfig {
        server_port: port(value(SERVER_PORT))?,
        rules: Rules {
            mode: mode(value(MODE))?,
            allow: allow(value(ALLOW))?,
            check_device_registration: check_device_registration(value(CHECK_DEVICE_REGISTRATION))?,
        },
    })
}

/// The scalar of `row`, whose key is `key`, in the configuration document `file`, the defaults file's
/// when it names none.
fn scalar_of(row: &KeyRow, key: &str, file: &Value) -> Result<Option<FactScalar>, ConfigFailure> {
    match file_value(row, key, None, file) {
        Some(value) => parse_value(row, key, value).map(Some),
        None => Ok(shipped_scalar(key)),
    }
}

/// `adb_gate.server_port` of the configuration document `file`, the defaults file's when it names
/// none: what the Lab and the deploy check read. The rest of the document is not judged here.
pub fn server_port(file: &Value) -> Result<u16, ConfigFailure> {
    port(scalar_of(&SERVER_PORT_ROW, SERVER_PORT, file)?)
}

/// The section of the configuration document `file`, each value it does not name the defaults file's:
/// what the watchdog keeps the gate by while no Runtime runs. The rest of the document is not judged
/// here.
pub fn of_file(file: &Value) -> Result<AdbGateConfig, ConfigFailure> {
    Ok(AdbGateConfig {
        server_port: server_port(file)?,
        rules: Rules {
            mode: mode(scalar_of(&MODE_ROW, MODE, file)?)?,
            allow: allow(scalar_of(&ALLOW_ROW, ALLOW, file)?)?,
            check_device_registration: check_device_registration(scalar_of(
                &CHECK_DEVICE_REGISTRATION_ROW,
                CHECK_DEVICE_REGISTRATION,
                file,
            )?)?,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{
        ALLOW, AdbGateConfig, AllowedProgram, CHECK_DEVICE_REGISTRATION, MODE, Mode, ROWS, Rules,
        SERVER_PORT, of_file, server_port,
    };
    use crate::codes::{ConfigCode, ConfigValueProblem};
    use crate::defaults::DefaultsFile;
    use crate::effective::EffectiveConfig;
    use crate::resolve::render_parameters;
    use actingcommand_contract::RuntimeConfigManifest;
    use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
    use serde_json::{Value, json};

    /// The section in effect of a start from `file`, over the shipped defaults.
    fn section(file: &Value) -> Result<AdbGateConfig, crate::ConfigFailure> {
        let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
        let parameters = render_parameters(ROWS, &[], &defaults, file, &|_| None)?;
        EffectiveConfig::from_manifest(&RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        })?
        .adb_gate()
    }

    /// The port in effect of a start from `file`.
    fn started(file: &Value) -> Result<u16, crate::ConfigFailure> {
        section(file).map(|section| section.server_port)
    }

    // A file without the section, as every file of before, has adb's own port; one that names a
    // port has it. The Runtime's read and the Lab's answer the same.
    #[test]
    fn the_port_is_adbs_own_unless_the_file_names_another() {
        for (file, port) in [
            (json!({}), DEFAULT_ADB_SERVER_PORT),
            (json!({"adb_gate": {}}), DEFAULT_ADB_SERVER_PORT),
            (json!({"adb_gate": null}), DEFAULT_ADB_SERVER_PORT),
            (json!({"adb_gate": {"server_port": 1}}), 1),
            (json!({"adb_gate": {"server_port": 25_037}}), 25_037),
            (
                json!({"adb_gate": {"server_port": 25_037, "check_device_registration": false}}),
                25_037,
            ),
            (json!({"adb_gate": {"server_port": 65_535}}), 65_535),
        ] {
            assert_eq!(started(&file), Ok(port), "{file}");
            assert_eq!(server_port(&file), Ok(port), "{file}");
        }
        assert_eq!(DEFAULT_ADB_SERVER_PORT, 5037);
        assert_eq!(
            EffectiveConfig::default().adb_gate(),
            Ok(AdbGateConfig {
                server_port: 5037,
                rules: Rules::default(),
            })
        );
    }

    // The start and the watchdog read the same rules. Without a word in the file the gate checks
    // managed devices, enforces the check and has an empty list. A digest with `sha256:` before it,
    // as the record of a refused program writes it, is the same digest.
    #[test]
    fn the_gate_refuses_strangers_unless_the_file_says_otherwise() {
        let listed = AllowedProgram {
            program: r"C:\apps\speaker.exe".into(),
            sha256: "ab".repeat(32),
        };
        let entry = json!({"program": r"C:\apps\speaker.exe", "sha256": "ab".repeat(32)});
        let recorded = format!("sha256:{}", "ab".repeat(32));
        let as_recorded = json!({"program": r"C:\apps\speaker.exe", "sha256": recorded});
        for (written, rules) in [
            (json!({}), Rules::default()),
            (json!({"mode": "enforce", "allow": []}), Rules::default()),
            (json!({"check_device_registration": true}), Rules::default()),
            (json!({"check_device_registration": null}), Rules::default()),
            (
                json!({"check_device_registration": false}),
                Rules {
                    check_device_registration: false,
                    ..Rules::default()
                },
            ),
            (
                json!({"mode": "off"}),
                Rules {
                    mode: Mode::Off,
                    ..Rules::default()
                },
            ),
            (
                json!({"mode": "observe", "allow": [entry]}),
                Rules {
                    mode: Mode::Observe,
                    allow: vec![listed.clone()],
                    check_device_registration: true,
                },
            ),
            (
                json!({"allow": [as_recorded]}),
                Rules {
                    allow: vec![listed],
                    ..Rules::default()
                },
            ),
        ] {
            let file = json!({"adb_gate": written});
            for read in [section(&file), of_file(&file)] {
                assert_eq!(
                    read.map(|section| section.rules),
                    Ok(rules.clone()),
                    "{file}"
                );
            }
        }
        assert_eq!(Rules::default().mode, Mode::Enforce);
        assert!(Rules::default().check_device_registration);
        let earlier: Rules = serde_json::from_value(json!({"mode": "enforce", "allow": []}))
            .expect("rules from an earlier keeper");
        assert!(earlier.check_device_registration);
    }

    // A word that is no mode, and an entry the gate could not tell a program by, are refused with what is
    // wrong with them, by the start and by the watchdog alike: no object, an unknown or a missing member,
    // a path that is not whole, a digest that is none, an adb, which never passes by the list, and a
    // program listed twice.
    #[test]
    fn rules_the_gate_could_not_judge_by_are_refused_naming_their_key() {
        let entry = |program: &str, sha256: &str| json!({"program": program, "sha256": sha256});
        let digest = "ab".repeat(32);
        let listed = entry(r"C:\apps\speaker.exe", &digest);
        let too_many = (0..=super::MAX_ALLOWED_PROGRAMS)
            .map(|number| entry(&format!(r"C:\apps\{number}.exe"), &digest))
            .collect::<Vec<_>>();
        for (key, value, problem) in [
            (MODE, json!("refuse"), ConfigValueProblem::OutOfRange),
            (MODE, json!(true), ConfigValueProblem::WrongType),
            (
                CHECK_DEVICE_REGISTRATION,
                json!("false"),
                ConfigValueProblem::WrongType,
            ),
            (ALLOW, json!("all"), ConfigValueProblem::WrongType),
            (
                ALLOW,
                json!([r"C:\apps\speaker.exe"]),
                ConfigValueProblem::WrongType,
            ),
            (
                ALLOW,
                json!([{"program": 7, "sha256": digest}]),
                ConfigValueProblem::WrongType,
            ),
            (
                ALLOW,
                json!([{"program": r"C:\apps\speaker.exe"}]),
                ConfigValueProblem::RequiredMissing,
            ),
            (
                ALLOW,
                json!([{"program": r"C:\apps\speaker.exe", "sha256": digest, "name": "it"}]),
                ConfigValueProblem::MemberUnknown,
            ),
            (
                ALLOW,
                json!([entry("speaker.exe", &digest)]),
                ConfigValueProblem::PathNotAbsolute,
            ),
            (
                ALLOW,
                json!([entry(r"C:\apps\speaker.exe", "AB")]),
                ConfigValueProblem::Sha256Invalid,
            ),
            (
                ALLOW,
                json!([entry(
                    r"C:\apps\speaker.exe",
                    &format!("sha256:sha256:{digest}")
                )]),
                ConfigValueProblem::Sha256Invalid,
            ),
            (
                ALLOW,
                json!([entry(r"C:\other\ADB.exe", &digest)]),
                ConfigValueProblem::SectionCheck,
            ),
            (
                ALLOW,
                json!([listed, entry(r"c:\APPS\speaker.exe", &digest)]),
                ConfigValueProblem::SectionCheck,
            ),
            (ALLOW, json!(too_many), ConfigValueProblem::OutOfRange),
        ] {
            let member = key.trim_start_matches("adb_gate.");
            let file = json!({"adb_gate": {member: value}});
            for refused in [section(&file), of_file(&file)] {
                let refused = refused.expect_err("no rules");
                assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
                assert_eq!(refused.config_key(), key, "{file}");
                assert_eq!(refused.problem(), Some(problem), "{file}");
            }
        }
    }

    // 0, a number no port has and a value that is no integer are refused, each naming the key.
    #[test]
    fn a_value_that_is_no_port_is_refused_naming_its_key() {
        for (value, problem) in [
            (json!(0), ConfigValueProblem::OutOfRange),
            (json!(-1), ConfigValueProblem::OutOfRange),
            (json!(65_536), ConfigValueProblem::OutOfRange),
            (json!(u64::MAX), ConfigValueProblem::OutOfRange),
            (json!("5037"), ConfigValueProblem::WrongType),
            (json!(5037.5), ConfigValueProblem::WrongType),
            (json!(true), ConfigValueProblem::WrongType),
        ] {
            let file = json!({"adb_gate": {"server_port": value}});
            for refused in [started(&file), server_port(&file)] {
                let refused = refused.expect_err("no port");
                assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
                assert_eq!(refused.config_key(), SERVER_PORT, "{file}");
                assert_eq!(refused.problem(), Some(problem), "{file}");
            }
        }
    }
}
