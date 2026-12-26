// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #526 standby (contracts/component-interfaces.md, the `package` row 59;
// contracts/resource-verify.md, "The `package` revision"): a `bundle.json` whose `maintenance`
// registers a standby package (the use `standby`) takes the `package` revision 59, which
// `standard-pack build`'s revision table reads from its bytes: every reader before it refuses the
// whole file. A bundle that registers none, and the word anywhere else in it, keep their revision.
// This build declares [3, 59]. Every name is made up.

use super::*;
use actingcommand_contract::{STANDBY_PACKAGE_REVISION, package_edge_holds};
use std::collections::BTreeMap;

/// The revision `content_revision` gives a zip that holds `bundle.json` with `maintenance` alone.
fn revision_of(maintenance: Value) -> u64 {
    let bundle = json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": "standby",
        "packs": [{"package_id": "standby"}],
        "maintenance": maintenance
    });
    let zip = BTreeMap::from([(
        "bundle.json".to_owned(),
        serde_json::to_vec(&bundle).expect("fixture JSON"),
    )]);
    crate::resource_verify::revision::content_revision(&zip)
}

#[test]
fn sb_r1_a_registered_standby_package_needs_package_59() {
    assert_eq!(STANDBY_PACKAGE_REVISION, 59);
    let entry = |uses: Value| json!([{"package_id": "neutral.a", "server": "test", "uses": uses}]);
    assert_eq!(revision_of(entry(json!(["standby"]))), 59);
    assert_eq!(revision_of(entry(json!(["return_home", "standby"]))), 59);
    assert_eq!(revision_of(entry(json!(["return_home"]))), 3);
    assert_eq!(
        revision_of(json!([{"package_id": "standby", "server": "standby", "uses": ["startup"]}])),
        3,
        "the word elsewhere"
    );
    assert_eq!(revision_of(Value::Null), 3);

    let declared: Value = serde_json::from_str(include_str!(
        "../../../../distribution/windows/component-interfaces.json"
    ))
    .expect("the build's declaration is JSON");
    assert_eq!(declared["speaks"]["package"], json!([3, 59]));
    assert!(package_edge_holds([3, 59], [59, 59]));
    assert!(!package_edge_holds([3, 58], [59, 59]));
}
