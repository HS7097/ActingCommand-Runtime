// SPDX-License-Identifier: AGPL-3.0-only

//! The `adb_gate` section (since 0.12.195; `contracts/runtime-config.md`, "The `adb_gate`
//! section"): which adb server the Runtime and its programs use.
//!
//! - `server_port`: the TCP port of this machine the adb server listens on, `1..=65535`; adb's own,
//!   5037, unless the configuration names another.
//!
//! The Runtime reads it once, at its assembly, so an instruction may not change it: every adb
//! connection it holds is on the server it started with. The Lab, the deploy check and nothing else
//! read it from the configuration document they have before them ([`server_port`]). It reaches an adb
//! child in that child's environment alone (`actingcommand_contract::adb_child`). The default lives
//! in the defaults file. A value of another type is `config_value_invalid` (`wrong_type`), one
//! outside the range, 0 included, `config_value_invalid` (`out_of_range`), each naming the key.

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
use serde_json::Value;

/// The section's name: the first segment of its keys.
pub const SECTION: &str = "adb_gate";
/// The TCP port of this machine the adb server listens on.
pub const SERVER_PORT: &str = "adb_gate.server_port";

/// The bounds of `server_port`: a TCP port, and never 0, which names none. Schema.
const SERVER_PORT_RANGE: KeyRange = KeyRange::Integer {
    min: 1,
    max: 65_535,
};

/// The section as the configuration file and the defaults file write it: its member may be left
/// out and none is unknown (M387 §5.3).
// Interface anchor `actingd-config` revision 72 (contracts/component-interfaces.md): a Runtime
// before it refuses a file that names the section, because the file denies unknown members; a file
// that does not name it keeps its revision.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AdbGateFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    server_port: Option<Value>,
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

/// One row per key of the section.
pub(crate) static ROWS: &[KeyRow] = &[SERVER_PORT_ROW];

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

/// `adb_gate.server_port` of the configuration in effect, whose values `value` gives.
pub(crate) fn in_effect(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<u16, ConfigFailure> {
    port(value(SERVER_PORT))
}

/// `adb_gate.server_port` of the configuration document `file`, the defaults file's when it names
/// none: what the Lab and the deploy check read. The rest of the document is not judged here.
pub fn server_port(file: &Value) -> Result<u16, ConfigFailure> {
    match file_value(&SERVER_PORT_ROW, SERVER_PORT, None, file) {
        Some(value) => port(Some(parse_value(&SERVER_PORT_ROW, SERVER_PORT, value)?)),
        None => port(shipped_scalar(SERVER_PORT)),
    }
}

#[cfg(test)]
mod tests {
    use super::{ROWS, SERVER_PORT, server_port};
    use crate::codes::{ConfigCode, ConfigValueProblem};
    use crate::defaults::DefaultsFile;
    use crate::effective::EffectiveConfig;
    use crate::resolve::render_parameters;
    use actingcommand_contract::RuntimeConfigManifest;
    use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
    use serde_json::{Value, json};

    /// The port in effect of a start from `file`, over the shipped defaults.
    fn started(file: &Value) -> Result<u16, crate::ConfigFailure> {
        let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
        let parameters = render_parameters(ROWS, &[], &defaults, file, &|_| None)?;
        EffectiveConfig::from_manifest(&RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        })?
        .adb_server_port()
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
            (json!({"adb_gate": {"server_port": 65_535}}), 65_535),
        ] {
            assert_eq!(started(&file), Ok(port), "{file}");
            assert_eq!(server_port(&file), Ok(port), "{file}");
        }
        assert_eq!(DEFAULT_ADB_SERVER_PORT, 5037);
        assert_eq!(EffectiveConfig::default().adb_server_port(), Ok(5037));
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
