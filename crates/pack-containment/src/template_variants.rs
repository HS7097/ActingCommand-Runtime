// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-V (`contracts/package-reference.md`, "Template variants"; the coordinator's
//! rulings of 12-06): the admission of a package's template variants, the files below its
//! resource root's `template_variants/<name>/`. A package that carries any is checked whichever
//! instance it is prepared for, and refused at the first file, in path order, that breaks a rule:
//! `package_template_variant_invalid` with `name_invalid` (the directory is no variant name),
//! `shadows_nothing` (the path below it is no template of the package, or the template's own file
//! is not there) or `size_differs` (the image is not its template's width and height). Each
//! variant's images then pass the template admission that reads pixels, as the templates did: a
//! refusal there keeps that rule's own code, its developer text naming the variant. A package
//! without the directory reads nothing more.
//!
//! Workflow #392 V5b (the coordinator's rulings of 12-06, item 9): what the Lab reads of an
//! admitted package's variants, which changes no admission: how far they cover its templates
//! ([`LoadedBundle::template_variant_coverage`], which `package check` answers), and the package
//! read for an instance that names some ([`LoadedBundle::with_template_variants`], which the Lab's
//! offline readings of a saved frame take).

use super::*;
use crate::codes::TemplateVariantProblem;
use actingcommand_contract::outcome::{KeyKind, key_text_fits};
use actingcommand_contract::{
    TEMPLATE_VARIANTS_DIRECTORY, template_variant_name, template_variant_path,
};
use actingcommand_recognition_pack::{RecognitionPackError, RecognitionTarget};

/// Workflow #392 V5b: how far an admitted package's template variants cover its templates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateVariantCoverage {
    /// How many templates the package's recognition pack reads: the distinct `template_path`s of
    /// its template targets.
    pub templates: usize,
    /// Each variant the package carries, in name order.
    pub variants: Vec<TemplateVariantCover>,
}

/// Workflow #392 V5b: one variant of a package and how many of its templates it holds an image of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateVariantCover {
    pub name: String,
    pub covers: usize,
}

impl LoadedBundle {
    /// Workflow #392 V5b (`contracts/package-reference.md`, "Template variants"): each variant the
    /// package carries, a directory below its resource root's `template_variants/`, with how many
    /// of the templates its recognition pack reads it holds an image of, beside how many those
    /// are; `None` for a package with no file below `template_variants/`, so that nothing is said
    /// of a package without variants. Admission has checked every such file already; this only
    /// counts.
    pub fn template_variant_coverage(&self) -> Option<TemplateVariantCoverage> {
        let prefix = prefixed_path(
            &self.resource_root,
            &format!("{TEMPLATE_VARIANTS_DIRECTORY}/"),
        );
        let names = self
            .entries
            .keys()
            .filter_map(|path| path.strip_prefix(prefix.as_str()))
            .filter_map(|below| below.split_once('/').map(|(name, _)| name))
            .collect::<BTreeSet<_>>();
        if names.is_empty() {
            return None;
        }
        let templates = self
            .evaluator
            .as_ref()
            .map(template_paths)
            .unwrap_or_default();
        let variants = names
            .into_iter()
            .map(|name| TemplateVariantCover {
                name: name.to_owned(),
                covers: templates
                    .iter()
                    .filter(|template| {
                        self.entries.contains_key(&prefixed_path(
                            &self.resource_root,
                            &template_variant_path(name, template),
                        ))
                    })
                    .count(),
            })
            .collect();
        Some(TemplateVariantCoverage {
            templates: templates.len(),
            variants,
        })
    }

    /// Workflow #392 V5b: the same package read for an instance that names `variants`, in order:
    /// its evaluator reads each template from the first of them under which the package holds an
    /// image of it, else from its own path (`RecognitionEvaluator::with_template_variants`, the
    /// one choice a run of that instance makes). With no names it reads as admitted, byte for byte.
    pub fn with_template_variants(mut self, variants: &[String]) -> Self {
        self.evaluator = self
            .evaluator
            .map(|evaluator| evaluator.with_template_variants(variants));
        self
    }
}

/// The distinct `template_path`s of the template targets of `evaluator`'s pack.
fn template_paths(evaluator: &RecognitionEvaluator) -> BTreeSet<&str> {
    evaluator
        .pack()
        .targets
        .iter()
        .filter_map(|target| match target {
            RecognitionTarget::Template(template) => Some(template.template_path.as_str()),
            _ => None,
        })
        .collect()
}

/// The template variants of the package whose entries are `entries`, admitted against its
/// recognition pack `pack` (its path and its admitted evaluator; `None` for a package without
/// one, which has no template a variant could stand for).
pub(crate) fn admit_template_variants(
    entries: &BTreeMap<String, Vec<u8>>,
    metadata: &PackageMetadata,
    pack: Option<(&str, &RecognitionEvaluator)>,
) -> ContainmentResult<()> {
    let prefix = prefixed_path(
        &metadata.resource_root,
        &format!("{TEMPLATE_VARIANTS_DIRECTORY}/"),
    );
    let templates = pack
        .map(|(_, evaluator)| {
            evaluator
                .pack()
                .targets
                .iter()
                .filter_map(|target| match target {
                    RecognitionTarget::Template(template) => Some(template.template_path.as_str()),
                    _ => None,
                })
                .collect::<BTreeSet<_>>()
        })
        .unwrap_or_default();
    let package_id = metadata
        .control
        .as_ref()
        .and_then(|control| control.get("package_id"))
        .and_then(Value::as_str);
    let mut names = BTreeSet::new();
    for (path, bytes) in entries.iter().filter(|(path, _)| path.starts_with(&prefix)) {
        let below = &path[prefix.len()..];
        let (name, template_path) = below.split_once('/').unwrap_or((below, ""));
        let refused = |problem| variant_refusal(problem, path, name, package_id);
        if !template_variant_name(name) {
            return Err(refused(TemplateVariantProblem::NameInvalid));
        }
        let template = prefixed_path(&metadata.resource_root, template_path);
        let shadowed = if templates.contains(template_path) {
            entries.get(&template)
        } else {
            None
        };
        let Some(template_bytes) = shadowed else {
            return Err(refused(TemplateVariantProblem::ShadowsNothing));
        };
        if image_size(path, bytes)? != image_size(&template, template_bytes)? {
            return Err(refused(TemplateVariantProblem::SizeDiffers));
        }
        names.insert(name);
    }
    if let Some((pack_path, evaluator)) = pack {
        for name in names {
            evaluator
                .clone()
                .with_template_variants(&[name.to_owned()])
                .admit_template_assets()
                .map_err(|error| variant_admission_error(pack_path, name, error))?;
        }
    }
    Ok(())
}

/// `package_template_variant_invalid` for the file at `path`, a file of the variant `name`, with
/// `problem`; the name is left out when it is no name the key table takes.
fn variant_refusal(
    problem: TemplateVariantProblem,
    path: &str,
    name: &str,
    package_id: Option<&str>,
) -> ContainmentError {
    let code = PackContainmentCode::PackageTemplateVariantInvalid;
    let mut outcome = Outcome::new(code)
        .template_variant_problem(problem)
        .path(path);
    if key_text_fits(KeyKind::Name, name) {
        outcome = outcome.template_variant(name);
    }
    if let Some(package_id) = package_id.filter(|id| key_text_fits(KeyKind::Name, id)) {
        outcome = outcome.package_id(package_id);
    }
    ContainmentError::LocatedSourceTree {
        code: code.code(),
        outcome,
    }
}

/// The width and height of the image at `path`, as a template is decoded; an image that does not
/// decode is refused as a template that cannot be read is.
fn image_size(path: &str, bytes: &[u8]) -> ContainmentResult<(u32, u32)> {
    actingcommand_recognition::Scene::from_png(bytes)
        .map(|scene| (scene.width(), scene.height()))
        .map_err(|error| ContainmentError::RecognitionPack {
            path: path.to_owned(),
            code: RecognitionPackErrorCode::InvalidPackage,
            message: format!("template image '{path}' does not decode: {error}"),
        })
}

/// A refusal of the template admission that reads pixels on the images of the variant `name`:
/// the refusal the templates would have, its developer text naming the variant.
fn variant_admission_error(
    pack_path: &str,
    name: &str,
    error: RecognitionPackError,
) -> ContainmentError {
    match template_admission_error(pack_path, error) {
        ContainmentError::ResourceDeclaration { issue, detail } => {
            ContainmentError::ResourceDeclaration {
                issue,
                detail: Some(match detail {
                    Some(detail) => format!("template variant '{name}': {detail}"),
                    None => format!("template variant '{name}'"),
                }),
            }
        }
        ContainmentError::RecognitionPack {
            path,
            code,
            message,
        } => ContainmentError::RecognitionPack {
            path,
            code,
            message: format!("template variant '{name}': {message}"),
        },
        other => other,
    }
}
