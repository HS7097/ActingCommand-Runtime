// SPDX-License-Identifier: AGPL-3.0-only

//! Inventory key K8, the installation inputs. Since 0.12.200 an installation is a single-location root
//! (`contracts/install-cli.md`, "A root of the A/B layout"): the selection these inputs came in is read
//! no more and its row left with it. What stays is that an A/B installation is told apart by the place
//! a program runs from, and that the configuration selection an A/B Runtime recorded still reads.

use actingcommand_contract::{
    CONFIG_SELECTION_FACT_KEY, ConfigSelection, OriginModule, RuntimeFactRecord, ab_installation_of,
};
use serde_json::json;
use std::path::Path;

// A program in the folder of a member of `A` or `B` lies in that slot, whether or not its root is there
// at all; one in any other folder, or in the member of a root of another name, does not.
#[test]
fn gate_a_program_in_a_slot_is_an_ab_installations_whatever_its_root_holds() {
    let none = Path::new("no-such-root");
    for (slot, member) in [
        ("A", "runtime"),
        ("A", "tools"),
        ("A", "ui"),
        ("B", "runtime"),
        ("B", "tools"),
        ("B", "ui"),
    ] {
        let folder = none.join(slot);
        assert_eq!(
            ab_installation_of(&folder.join(member).join("program")),
            Ok(Some(folder.clone())),
            "{slot}/{member}"
        );
    }
    for outside in [
        none.join("runtime").join("program"),
        none.join("tools").join("program"),
        none.join("C").join("runtime").join("program"),
        none.join("A").join("elsewhere").join("program"),
        none.join("A").join("program"),
        Path::new("program").to_path_buf(),
    ] {
        assert_eq!(ab_installation_of(&outside), Ok(None), "{outside:?}");
    }
}

// `config.selection` as a Runtime started from an A/B installation recorded it, its row naming the
// generation in decimal text: the record decodes, passes the check every read makes, is what the type
// writes for that generation, and encodes to the same document.
#[test]
fn gate_the_configuration_selection_an_ab_runtime_recorded_still_reads() {
    let sha256 = |digit: &str| format!("sha256:{}", digit.repeat(64));
    let recorded = json!({
        "scope": {"kind": "runtime"},
        "key": CONFIG_SELECTION_FACT_KEY,
        "value": {
            "type": "record_list",
            "value": [{
                "config_generation": {"type": "string", "value": "7"},
                "config_sha256": {"type": "string", "value": sha256("a")},
                "defaults_sha256": {"type": "string", "value": sha256("b")},
            }],
        },
        "observed_at_unix_ms": 1_800_000_000_000_u64,
        "source": "runtime",
        "ttl_ms": null,
    });
    let record = serde_json::from_value::<RuntimeFactRecord>(recorded.clone())
        .expect("the recorded fact decodes");
    record.validate().expect("the recorded fact is a valid one");
    let selection = ConfigSelection {
        config_generation: Some(7),
        config_sha256: sha256("a"),
        defaults_sha256: sha256("b"),
    };
    assert_eq!(
        record,
        selection.to_fact_record(1_800_000_000_000, OriginModule::Runtime)
    );
    assert_eq!(
        serde_json::to_value(&record).expect("the fact encodes"),
        recorded
    );
}
