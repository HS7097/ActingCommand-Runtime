// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.200 (contracts/package-reference.md, "Standard-pack root files"): the pages that are
//! recognised below a popup that darkens the screen. A template's score is a normalized correlation
//! and a text is read by its shapes, so both stay as they were when everything they look at turns
//! darker alike. A page whose required targets are all of that kind is then taken for the page
//! itself, unless one of its `forbidden` targets happens to know the popup.
//!
//! `actinglab standard-pack check`, and `package bundle` with any root file, tell of each such page
//! by one `package_bundle_page_brightness_unchecked` (info); nothing is refused for it.

use crate::codes::ResourceToolingCode;
use crate::package_directory::PACK_DEADLINE;
use crate::standard_pack_anchors::target_id;
use crate::standard_pack_check::{Admitted, CHECK_LABEL};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{LabError, LabResult, StandardPackRoot};
use actingcommand_execution_kernel::canonical_page_anchor;
use actingcommand_pack_containment::{Containment, InstanceId};
use actingcommand_recognition_pack::{CompositeMode, RecognitionTarget};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

/// One hint per package of the registry and page of its page set that has a required target and
/// none that a darker screen fails ([`checks_brightness`]), in registry order and then page order.
/// The page's own anchor is among its required targets. An `any_of` group and a `forbidden` target
/// do not count, and a page without a required target is not judged.
pub(crate) fn brightness_unchecked_pages(
    root: &StandardPackRoot,
    pack_directory: &dyn Fn(&str) -> PathBuf,
    admitted: &Admitted,
) -> LabResult<Vec<Outcome>> {
    let instance = InstanceId::new(CHECK_LABEL)
        .map_err(|error| LabError::package_invalid(error.to_string()))?;
    let mut hints = Vec::new();
    for package_id in root.registry.package_ids() {
        let package = admitted
            .get(package_id)
            .ok_or_else(|| LabError::package_invalid(format!("{package_id} was not admitted")))?;
        let entry = root.registry.get(package_id).ok_or_else(|| {
            LabError::package_invalid(format!("{package_id} is no package of the bundle"))
        })?;
        let path = pack_directory(&entry.directory);
        let mut containment = Containment::for_metadata_validation();
        let bundle = containment
            .load_path(&instance, &path, false, Instant::now() + PACK_DEADLINE)
            .map_err(|error| LabError::package_invalid(format!("{}: {error}", path.display())))?;
        let (Some(evaluator), Some(detector)) = (bundle.evaluator(), bundle.detector()) else {
            return Err(LabError::package_invalid(format!(
                "{}: the admitted package has no recognition pack or page set",
                path.display()
            )));
        };
        let targets = evaluator
            .pack()
            .targets
            .iter()
            .map(|target| (target_id(target), target))
            .collect::<BTreeMap<_, _>>();
        for page in detector.page_definitions() {
            if page.required.is_empty()
                || page
                    .required
                    .iter()
                    .any(|id| checks_brightness(&targets, id))
            {
                continue;
            }
            hints.push(
                Outcome::new(ResourceToolingCode::PackageBundlePageBrightnessUnchecked)
                    .package_id(package_id)
                    .page_id(canonical_page_anchor(package.descriptor().game(), &page.id))
                    .count(page.required.len()),
            );
        }
    }
    Ok(hints)
}

/// Whether the target `id` of `targets` can fail on a screen that shows the same picture darker: a
/// color probe, digest or share, a template with a `color_check` or with a `luma_floor` that sets
/// one of its floors, and a check: `all_of` with one such member, `any_of` with such members alone.
/// Admission holds that every target a page or a check names is there, and that checks do not nest.
fn checks_brightness(targets: &BTreeMap<&str, &RecognitionTarget>, id: &str) -> bool {
    match targets.get(id).copied() {
        Some(
            RecognitionTarget::Color(_)
            | RecognitionTarget::ColorDigest(_)
            | RecognitionTarget::ColorShare(_),
        ) => true,
        Some(RecognitionTarget::Template(template)) => {
            template.color_check.is_some()
                || template.luma_floor.is_some_and(|floor| {
                    floor.mean_ratio_milli.is_some() || floor.contrast_ratio_milli.is_some()
                })
        }
        Some(RecognitionTarget::Composite(check)) => {
            let mut members = check.members.iter();
            match check.mode {
                CompositeMode::AllOf => members.any(|member| checks_brightness(targets, member)),
                CompositeMode::AnyOf => members.all(|member| checks_brightness(targets, member)),
            }
        }
        Some(
            RecognitionTarget::Ocr(_)
            | RecognitionTarget::Nn(_)
            | RecognitionTarget::ValueTest(_)
            | RecognitionTarget::ClickOnly(_),
        )
        | None => false,
    }
}
