// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 (the coordinator's rulings of 12-20 on the anchors' cross-check):
//! compare the declarations, not the placements. In particular a click inheriting the target's
//! anchor and a click naming that same anchor differ. A target with no click has no such box.

use crate::codes::ResourceToolingCode;
use crate::package_directory::PACK_DEADLINE;
use crate::standard_pack_check::CHECK_LABEL;
use actingcommand_contract::outcome::{KeyKind, Outcome, key_text_fits};
use actingcommand_contract::{
    CLICK_DISPLAY_ANCHOR_MEMBER, CandidateLayoutKind, DISPLAY_ANCHOR_MEMBER, DisplayAnchor,
    LabError, LabResult, StandardPackRoot,
};
use actingcommand_execution_kernel::{NavigationPackageDescriptor, canonical_page_anchor};
use actingcommand_pack_containment::{Containment, InstanceId};
use actingcommand_recognition_pack::{PackRegion, RecognitionTarget, ValueTestRight};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::mem::{Discriminant, discriminant};
use std::path::PathBuf;
use std::time::Instant;

/// The descriptor names each page but not its anchors. Only packages sharing a page need
/// another metadata read. Keep one package at a time and only the first declarations across reads.
pub(crate) fn anchor_divergences(
    root: &StandardPackRoot,
    pack_directory: &dyn Fn(&str) -> PathBuf,
    admitted: &BTreeMap<String, NavigationPackageDescriptor>,
) -> LabResult<Vec<Outcome>> {
    let mut seen = BTreeSet::new();
    let mut shared = BTreeSet::new();
    for package in admitted.values() {
        for page in package.page_ids() {
            if !seen.insert(page.as_str()) {
                shared.insert(page.as_str());
            }
        }
    }
    if shared.is_empty() {
        return Ok(Vec::new());
    }
    let instance = InstanceId::new(CHECK_LABEL)
        .map_err(|error| LabError::package_invalid(error.to_string()))?;
    let mut check = CrossCheck::default();
    for package_id in root.registry.package_ids() {
        let package = admitted
            .get(package_id)
            .ok_or_else(|| LabError::package_invalid(format!("{package_id} was not admitted")))?;
        if !package
            .page_ids()
            .iter()
            .any(|id| shared.contains(id.as_str()))
        {
            continue;
        }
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
        let pack = evaluator.pack();
        let targets = pack
            .targets
            .iter()
            .enumerate()
            .map(|(index, t)| (target_id(t), (index, t)))
            .collect::<BTreeMap<_, _>>();
        check.reported.clear();
        for (page_index, page) in detector.page_definitions().iter().enumerate() {
            let page_id = canonical_page_anchor(package.descriptor().game(), &page.id);
            if !shared.contains(page_id.as_str()) {
                continue;
            }
            // The page's boxes as for Lab layout boxes (contracts/display-adapter.md §14).
            let layouts = pack
                .candidate_layouts
                .iter()
                .enumerate()
                .filter(|(_, l)| l.page_id == page.id);
            let mut pending = page
                .required
                .iter()
                .chain(page.any_of.iter().flatten())
                .chain(&page.optional)
                .chain(&page.forbidden)
                .chain(layouts.clone().filter_map(|(_, l)| l.anchor.as_ref()))
                .chain(
                    layouts
                        .clone()
                        .flat_map(|(_, l)| l.slots.iter().flat_map(|s| s.targets.values())),
                )
                .map(String::as_str)
                .collect::<VecDeque<_>>();
            let mut visited = BTreeSet::new();
            while let Some(id) = pending.pop_front() {
                if !visited.insert(id) {
                    continue;
                }
                let (index, target) = targets.get(id).copied().ok_or_else(|| {
                    LabError::package_invalid(format!(
                        "{}: page {page_id} names an undeclared target {id}",
                        path.display()
                    ))
                })?;
                match target {
                    RecognitionTarget::Composite(group) => {
                        pending.extend(group.members.iter().map(String::as_str));
                    }
                    RecognitionTarget::ValueTest(test) => {
                        pending.push_back(&test.left.target_id);
                        if let Some(ValueTestRight::Operand(right)) = &test.right {
                            pending.push_back(&right.target_id);
                        }
                    }
                    _ => {
                        let kind = Kind::Target(discriminant(target));
                        target_anchors(target, |member, word| {
                            check.compare(
                                package_id,
                                (page_index, &page_id),
                                kind,
                                (index, id),
                                member,
                                word,
                            );
                        });
                    }
                }
            }
            for (index, layout) in layouts {
                check.compare(
                    package_id,
                    (page_index, &page_id),
                    Kind::Layout(discriminant(&layout.kind)),
                    (index, &layout.id),
                    DISPLAY_ANCHOR_MEMBER,
                    layout.display_anchor,
                );
            }
        }
    }
    Ok(check.warnings)
}

pub(crate) fn target_id(target: &RecognitionTarget) -> &str {
    match target {
        RecognitionTarget::Template(t) => &t.id,
        RecognitionTarget::Color(t) => &t.id,
        RecognitionTarget::ColorDigest(t) => &t.id,
        RecognitionTarget::ColorShare(t) => &t.id,
        RecognitionTarget::Ocr(t) => &t.id,
        RecognitionTarget::Nn(t) => &t.id,
        RecognitionTarget::Composite(t) => &t.id,
        RecognitionTarget::ValueTest(t) => &t.id,
        RecognitionTarget::ClickOnly(t) => &t.id,
    }
}

/// Visit a member only where it could be written. None then means the word is missing.
fn target_anchors(
    target: &RecognitionTarget,
    mut visit: impl FnMut(&'static str, Option<DisplayAnchor>),
) {
    match target {
        RecognitionTarget::Template(t) => {
            if matches!(t.region, PackRegion::Rect(_)) {
                visit(DISPLAY_ANCHOR_MEMBER, t.display_anchor);
            }
            if let Some(check) = &t.color_check
                && matches!(check.region, PackRegion::Rect(_))
            {
                visit("color_check/display_anchor", check.display_anchor);
            }
        }
        RecognitionTarget::Color(t) => {
            visit(DISPLAY_ANCHOR_MEMBER, t.display_anchor);
            if t.click.is_some() {
                visit(CLICK_DISPLAY_ANCHOR_MEMBER, t.click_display_anchor);
            }
        }
        RecognitionTarget::ColorDigest(t) => visit(DISPLAY_ANCHOR_MEMBER, t.display_anchor),
        RecognitionTarget::ColorShare(t) => visit(DISPLAY_ANCHOR_MEMBER, t.display_anchor),
        RecognitionTarget::Ocr(t) => {
            if matches!(t.region, PackRegion::Rect(_)) {
                visit(DISPLAY_ANCHOR_MEMBER, t.display_anchor);
            }
            if t.click.is_some() {
                visit(CLICK_DISPLAY_ANCHOR_MEMBER, t.click_display_anchor);
            }
        }
        RecognitionTarget::Nn(t) => {
            if matches!(t.region, PackRegion::Rect(_)) {
                visit(DISPLAY_ANCHOR_MEMBER, t.display_anchor);
            }
            if t.click.is_some() {
                visit(CLICK_DISPLAY_ANCHOR_MEMBER, t.click_display_anchor);
            }
        }
        RecognitionTarget::ClickOnly(_)
        | RecognitionTarget::Composite(_)
        | RecognitionTarget::ValueTest(_) => {}
    }
}

// The keys distinguish both kinds of layout from each other and from every kind of target.
// Neither lookup table is iterated: warnings follow registry, page and member order.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Target(Discriminant<RecognitionTarget>),
    Layout(Discriminant<CandidateLayoutKind>),
}

#[derive(PartialEq, Eq, Hash)]
struct Key {
    page: String,
    kind: Kind,
    id: String,
    member: &'static str,
}

#[derive(Default)]
struct CrossCheck<'a> {
    first: HashMap<Key, (&'a str, Option<DisplayAnchor>)>,
    reported: HashSet<(Kind, String, &'static str)>,
    warnings: Vec<Outcome>,
}

impl<'a> CrossCheck<'a> {
    fn compare(
        &mut self,
        package_id: &'a str,
        (page_index, page): (usize, &str),
        kind: Kind,
        (index, id): (usize, &str),
        member: &'static str,
        word: Option<DisplayAnchor>,
    ) {
        let key = Key {
            page: page.to_owned(),
            kind,
            id: id.to_owned(),
            member,
        };
        let (baseline, expected) = *self.first.entry(key).or_insert((package_id, word));
        if expected == word || !self.reported.insert((kind, id.to_owned(), member)) {
            return;
        }
        // Bundle ids are bounded by bundle_text. Page and target ids need not fit the key
        // table; keep their full identities above and name their exact positions instead.
        let warning = Outcome::new(ResourceToolingCode::PackageBundleAnchorDivergent)
            .package_id(package_id)
            .member(member)
            .baseline_package_id(baseline);
        let warning = if key_text_fits(KeyKind::Id, page) {
            warning.page_id(page)
        } else {
            warning.index(page_index)
        };
        let mut warning = match kind {
            Kind::Target(_) if key_text_fits(KeyKind::Id, id) => warning.target_id(id),
            Kind::Target(_) => warning.json_pointer(format!("/targets/{index}")),
            // validate_candidate_layout_id bounds layout ids to 64 ASCII bytes.
            Kind::Layout(_) => warning.layout_id(id),
        };
        if let Some(anchor) = word {
            warning = warning.display_anchor(anchor.word());
        }
        if let Some(anchor) = expected {
            warning = warning.baseline_display_anchor(anchor.word());
        }
        self.warnings.push(warning);
    }
}
