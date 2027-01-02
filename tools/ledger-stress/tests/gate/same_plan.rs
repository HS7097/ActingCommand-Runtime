// SPDX-License-Identifier: AGPL-3.0-only

//! The tool opens its writer with a copy of what the Runtime hands its own: `failure_plan` of
//! `src/writer.rs` beside `ledger_failure_plan` of the host. This gate is what keeps the two alike.
//! A value one of them begins to hand over, or no longer does, fails it until the other follows.

use crate::not_shipped::{read, repository};
use actingcommand_ledger_stress::writer;
use actingcommand_runtime_config::EffectiveConfig;
use std::collections::{BTreeMap, BTreeSet};

const OF_THE_HOST: (&str, &str) = ("crates/runtime-host/src/host.rs", "ledger_failure_plan");
const OF_THE_TOOL: (&str, &str) = ("tools/ledger-stress/src/writer.rs", "failure_plan");
/// What the host alone sets: the commit it was built from, for a dump's header.
const OF_THE_HOST_ALONE: &str = "with_runtime_commit";

/// The text of a function at the top level of a file, from its name to its end.
fn function((file, name): (&str, &str)) -> String {
    let text = read(&repository().join(file)).replace("\r\n", "\n");
    let (_, after) = text
        .split_once(&format!("\nfn {name}("))
        .unwrap_or_else(|| panic!("{file} has no fn {name}"));
    let (function, _) = after
        .split_once("\n}\n")
        .unwrap_or_else(|| panic!("fn {name} of {file} has no end"));
    function.to_owned()
}

/// Every name in `text` that begins with `start`, dots inside it included.
fn names(text: &str, start: &str) -> BTreeSet<String> {
    let of_a_name = |character: char| character.is_ascii_alphanumeric() || character == '_';
    text.match_indices(start)
        .filter(|(at, _)| !text[..*at].ends_with(of_a_name))
        .map(|(at, _)| {
            text[at..]
                .chars()
                .take_while(|character| of_a_name(*character) || *character == '.')
                .collect::<String>()
        })
        .collect()
}

#[test]
fn the_tool_hands_its_writer_the_values_the_runtime_hands_its_own() {
    let (host, tool) = (function(OF_THE_HOST), function(OF_THE_TOOL));

    // The configured values each reads, and the parts of the plan each sets.
    let values = names(&host, "section.");
    assert!(
        values.contains("section.scrub_rows_per_second"),
        "{values:?}"
    );
    assert_eq!(values, names(&tool, "section."));
    let mut parts = names(&host, "with_");
    assert!(parts.contains("with_scrub"), "{parts:?}");
    assert!(parts.remove(OF_THE_HOST_ALONE), "{parts:?}");
    assert_eq!(parts, names(&tool, "with_"));

    // And without a setting those values are the ones of a Runtime without a configuration file.
    let shipped = EffectiveConfig::default()
        .ledger_observer()
        .expect("the section of a Runtime");
    assert_eq!(
        writer::section(&BTreeMap::new()).expect("the section of the tool"),
        shipped
    );
}
