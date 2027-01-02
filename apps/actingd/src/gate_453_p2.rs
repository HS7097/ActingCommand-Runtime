// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #453, since 0.12.205 (contracts/vision-model-folders.md, "The manifest"): `actingd vision
// manifest --provider directml --adapters`, whose report also lists the adapters a `directml`
// section can name, for the Lab's `vision place --provider directml`, which writes that section:
// - `p2_manifest_lists_each_adapter_with_whether_a_section_can_name_it`: a card, its indirect-display
//   copy of the same identity, another card and a software adapter: only the two cards are `usable`;
//   two cards of one identity: neither is; each listed as check-config lists it, in DXGI order;
// - `p2_manifest_says_why_the_adapters_could_not_be_listed`: an empty list and the failure;
// - `p2_manifest_takes_adapters_for_directml_only`: beside `cpu`, and in place of the provider, the
//   command line is refused.
// The adapters come from a fake source, every identity made up; nothing of this machine is read.

use super::vision_report::PinTable;
use super::*;
use actingcommand_vision_ffi::{
    AdapterSource, D3dkmtAdapterType, DIRECTML_RUNTIME_PIN, DXGI_ADAPTER_FLAG_SOFTWARE,
    DxgiAdapter, DxgiLuid, KernelAdapterReading, PciAddress, VisionFfiError, VisionFfiErrorCode,
    VisionFfiResult,
};
use serde_json::{Value, json};

const CARD: [u32; 4] = [0x1234, 0x5678, 0x9abc_def0, 0x01];
const CARD_IDENTITY: &str = "dxgi-pci:1234:5678:9abcdef0:01";
const OTHER_CARD: [u32; 4] = [0x4321, 0x8765, 0x0fed_cba9, 0x02];
const OTHER_IDENTITY: &str = "dxgi-pci:4321:8765:0fedcba9:02";
const SOFTWARE: [u32; 4] = [0x0fed, 0x0001, 0, 0];
const SOFTWARE_IDENTITY: &str = "dxgi-pci:0fed:0001:00000000:00";

/// A source that lists these adapters, or cannot list any.
struct Fake(Option<Vec<DxgiAdapter>>);

impl AdapterSource for Fake {
    fn adapters(&self) -> VisionFfiResult<Vec<DxgiAdapter>> {
        self.0.clone().ok_or_else(|| {
            VisionFfiError::fatal_with_code(
                VisionFfiErrorCode::ProviderUnavailable,
                "neutral_adapters",
                "no adapter could be listed",
            )
        })
    }
}

/// An adapter of the kernel type `adapter_type` at `bus`, when the kernel gave its place.
fn adapter(
    dxgi_index: u32,
    [vendor_id, device_id, subsys_id, revision]: [u32; 4],
    adapter_type: u32,
    bus: Option<u32>,
) -> DxgiAdapter {
    DxgiAdapter {
        dxgi_index,
        vendor_id,
        device_id,
        subsys_id,
        revision,
        luid: DxgiLuid {
            high_part: 0,
            low_part: 0x100 + dxgi_index,
        },
        dxgi_flags: if adapter_type & D3dkmtAdapterType::SOFTWARE_DEVICE == 0 {
            0
        } else {
            DXGI_ADAPTER_FLAG_SOFTWARE
        },
        kernel: KernelAdapterReading::Read {
            adapter_type: D3dkmtAdapterType(adapter_type),
            pci_address: bus.map(|bus| PciAddress {
                bus,
                device: 0,
                function: 0,
            }),
        },
    }
}

/// The report `list_adapters` makes of `source`.
fn listed(source: &Fake) -> Value {
    let mut report = json!({"provider": "directml"});
    vision_report::list_adapters(&mut report, source)
        .unwrap_or_else(|error| panic!("the adapters are listed: {}", error.outcome()));
    report
}

/// Each listed adapter's identity and whether a section can name it, in order.
fn usable(report: &Value) -> Vec<(&str, bool)> {
    report["adapters"]
        .as_array()
        .expect("the adapters")
        .iter()
        .map(|adapter| {
            (
                adapter["identity"].as_str().expect("an identity"),
                adapter["usable"].as_bool().expect("whether it is usable"),
            )
        })
        .collect()
}

#[test]
fn p2_manifest_lists_each_adapter_with_whether_a_section_can_name_it() {
    const RENDER: u32 = D3dkmtAdapterType::RENDER_SUPPORTED;
    let report = listed(&Fake(Some(vec![
        adapter(0, CARD, RENDER, Some(1)),
        adapter(
            1,
            CARD,
            RENDER | D3dkmtAdapterType::INDIRECT_DISPLAY_DEVICE,
            None,
        ),
        adapter(2, OTHER_CARD, RENDER, Some(2)),
        adapter(
            3,
            SOFTWARE,
            RENDER | D3dkmtAdapterType::SOFTWARE_DEVICE,
            None,
        ),
    ])));
    assert_eq!(
        usable(&report),
        [
            (CARD_IDENTITY, true),
            (CARD_IDENTITY, false),
            (OTHER_IDENTITY, true),
            (SOFTWARE_IDENTITY, false),
        ],
        "{report}"
    );
    assert_eq!(
        report["adapters"][0],
        json!({
            "dxgi_index": 0,
            "identity": CARD_IDENTITY,
            "luid": "0x0000000000000100",
            "physical": true,
            "software": false,
            "indirect_display": false,
            "paravirtualized": false,
            "pci_address": "01:00.0",
            "usable": true,
        }),
        "{report}"
    );
    assert_eq!(report.get("adapters_failure"), None, "{report}");

    // Two cards of one identity: a section that named it would run on neither.
    let twins = listed(&Fake(Some(vec![
        adapter(0, CARD, RENDER, Some(1)),
        adapter(1, CARD, RENDER, Some(2)),
    ])));
    assert_eq!(
        usable(&twins),
        [(CARD_IDENTITY, false), (CARD_IDENTITY, false)],
        "{twins}"
    );
}

#[test]
fn p2_manifest_says_why_the_adapters_could_not_be_listed() {
    let report = listed(&Fake(None));
    assert_eq!(report["adapters"], json!([]), "{report}");
    assert_eq!(
        report["adapters_failure"]["code"], "foreign_data_error",
        "{report}"
    );
    assert_eq!(
        report["adapters_failure"]["values"]["raw_text"], "no adapter could be listed",
        "{report}"
    );
}

#[test]
fn p2_manifest_takes_adapters_for_directml_only() {
    let table = PinTable {
        registry: config::ac_adb::TOOL_SOURCES_PIN,
        pin: &DIRECTML_RUNTIME_PIN,
    };
    for words in [
        ["vision", "manifest", "--provider", "cpu", "--adapters"].as_slice(),
        ["vision", "manifest", "--adapters", "directml"].as_slice(),
        ["vision", "manifest", "--provider", "directml", "--adapter"].as_slice(),
    ] {
        let arguments = words
            .iter()
            .map(std::ffi::OsString::from)
            .collect::<Vec<_>>();
        let refused = vision_report::run_with(&arguments, table, vision_report::BOUNDS)
            .expect_err("the command line is refused")
            .outcome();
        assert_eq!(
            refused.code().as_str(),
            "invalid_arguments",
            "{words:?}: {refused}"
        );
    }
}
