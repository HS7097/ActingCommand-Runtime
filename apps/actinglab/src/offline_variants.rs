// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 V5b (`contracts/package-reference.md`, "Template variants";
//! `contracts/runtime-config.md`, "Template variants", "Offline"; the coordinator's rulings of
//! 12-06, item 9): the template variants an offline reading of a saved frame reads its package's
//! templates for, `--template-variants <name>[,<name>...]` (MCP `template_variants`), those of the
//! instance whose frame it is, as its key `instance.<instance id>.execution.template_variants`
//! names them. The package is read as it is prepared for such an instance: each template from the
//! first variant, in the order given, under which the package holds an image of it, else from its
//! own path ([`package_for_variants`]). The readings that take it are the six readers
//! (`recognize`, `detect-page`, `current-page`, `is-visible`, `tap-target`, `navigate`), `layout
//! probe` and the `--scene` paths of `observe`, `do`, `ensure` and `wait`; their `--capture` paths
//! refuse it (`conflicting`). Without the option every reading and every answer is as before.

use super::{CliError, CliOutcome, FlagArgs};
use crate::flag_args::reads::ReadPart;
use actingcommand_contract::{
    MAX_INSTANCE_TEMPLATE_VARIANTS, MAX_TEMPLATE_VARIANT_NAME_BYTES, template_variant_name,
};
use actingcommand_lab::ExternallyVerifiedBundle;
use serde_json::{Value, json};
use std::sync::Arc;

/// The option that names the template variants of the instance whose saved frame is read.
pub(super) const TEMPLATE_VARIANTS_FLAG: &str = "--template-variants";

/// The member of an answer given [`TEMPLATE_VARIANTS_FLAG`]: the names, in the order given. No
/// answer without the option has it.
pub(super) const TEMPLATE_VARIANTS_MEMBER: &str = "template_variants";

/// The part of the read lists of the six readers and `layout probe` that reads
/// [`TEMPLATE_VARIANTS_FLAG`].
pub(super) const TEMPLATE_VARIANTS_READS: ReadPart = ReadPart {
    options: &[TEMPLATE_VARIANTS_FLAG],
    switches: &[],
    refused: &[],
};

/// The names `--template-variants` gives, in order; none without it. They are held to the rule of
/// the instance key they stand for, before anything is loaded or read: 1 to
/// [`MAX_INSTANCE_TEMPLATE_VARIANTS`] names, comma-separated, each a variant name
/// (`template_variant_name`), none twice. Each refusal is `validation_failed` naming the option:
/// written without its value `value_missing`; more names than that `out_of_range`, with
/// `range_min` and `range_max`; a name off the rule (an empty one included) `not_recognised`; a
/// name written twice `repeated`.
pub(super) fn template_variants_option(flags: &FlagArgs) -> CliOutcome<Option<Vec<String>>> {
    let Some(text) = flags.optional(TEMPLATE_VARIANTS_FLAG) else {
        return Ok(None);
    };
    let refused = |problem: &str| {
        let mut details = json!({
            "argument": TEMPLATE_VARIANTS_FLAG,
            "argument_problem": problem,
        });
        if problem == "out_of_range" {
            details["range_min"] = json!(1);
            details["range_max"] = json!(MAX_INSTANCE_TEMPLATE_VARIANTS);
        }
        CliError::usage(format!(
            "{TEMPLATE_VARIANTS_FLAG} takes the template variants of an instance: 1 to {MAX_INSTANCE_TEMPLATE_VARIANTS} names, comma-separated, in order, each 1 to {MAX_TEMPLATE_VARIANT_NAME_BYTES} bytes of [a-z0-9_-] not starting with -, none twice; got {text}"
        ))
        .with_details(details)
    };
    // An option written without its value reads `true` (`FlagArgs`).
    if text == "true" {
        return Err(refused("value_missing"));
    }
    let names = text.split(',').map(str::to_owned).collect::<Vec<_>>();
    if names.len() > MAX_INSTANCE_TEMPLATE_VARIANTS {
        return Err(refused("out_of_range"));
    }
    for (index, name) in names.iter().enumerate() {
        if !template_variant_name(name) {
            return Err(refused("not_recognised"));
        }
        if names[..index].contains(name) {
            return Err(refused("repeated"));
        }
    }
    Ok(Some(names))
}

/// The package `resources` read as it is prepared for an instance that names `given`, in order
/// (`ExternallyVerifiedBundle::with_template_variants`, the choice a run of that instance makes);
/// the package as it was admitted without the option. `resources` is the reading's own, as it is
/// right after it was loaded: one held elsewhere too is refused, never read without its variants.
pub(super) fn package_for_variants(
    resources: Arc<ExternallyVerifiedBundle>,
    given: Option<&[String]>,
) -> CliOutcome<Arc<ExternallyVerifiedBundle>> {
    let Some(variants) = given else {
        return Ok(resources);
    };
    let bundle = Arc::try_unwrap(resources).map_err(|_| {
        CliError::package_invalid(format!(
            "the package to read for {TEMPLATE_VARIANTS_FLAG} is held elsewhere too"
        ))
    })?;
    Ok(Arc::new(bundle.with_template_variants(variants)))
}

/// `answer` with [`TEMPLATE_VARIANTS_MEMBER`], the names `--template-variants` gave, when it gave
/// them; unchanged otherwise. An answer the member cannot go into, one that is no JSON object, is
/// refused, never answered without it.
pub(super) fn answer_with_variants(answer: Value, given: Option<&[String]>) -> CliOutcome<Value> {
    let Some(names) = given else {
        return Ok(answer);
    };
    let Value::Object(mut members) = answer else {
        return Err(CliError::device(format!(
            "an answer that is no JSON object cannot carry {TEMPLATE_VARIANTS_MEMBER}"
        )));
    };
    members.insert(TEMPLATE_VARIANTS_MEMBER.to_owned(), json!(names));
    Ok(Value::Object(members))
}
