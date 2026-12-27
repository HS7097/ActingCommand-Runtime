// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 (the coordinator's rulings of 12-05, items 5 and 6, and of 12-06;
//! `contracts/display-adapter.md` section 11, "The rule in effect"): how a `--capture` client form
//! that evaluates the Runtime's frames itself (`do --capture --dry-run`, `ensure --capture`, `wait
//! --capture`) judges whether each frame set maps onto its package's base, before it decides
//! anything on it.
//!
//! - **A Runtime whose installation's manifest declares `runtime-client` 22 or later**
//!   (`crate::runtime_revision`): the form asks it how its own frame gate judges a frame of that
//!   size on the instance, for the game the package's control names and the package's base
//!   (`DisplayRuleView`, on the connection the instance's settings were read on; no rotation: the
//!   Runtime capture the form reads records none; since 0.12.198 a Runtime whose manifest declares
//!   `runtime-client` 45 or later is given the frame's identity instead, and takes the rotation the
//!   frame recorded), and judges by the answer. The identity and a
//!   pure scale are evaluated as before; a translation is refused `display_map_unresolved`
//!   (`translation_unsupported`) at `display_map_build` with both sizes, as under the instance's
//!   own rule; a frame the gate refuses is refused with the answer's outcome, its code and values
//!   unchanged. So a game root's own layout decides for these forms as for the Runtime's.
//! - **Any other** (a declaration below 22, a program run from no installation, a declaration
//!   that cannot be read): the instance's own rule in effect as before (DA-2b-C1b), byte for byte;
//!   no request is sent.

use super::*;
use crate::session_backend::LiveRule;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{DisplayMapKind, DisplayRuleSource, FrameId};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError};

/// The rule a `--capture` client form judges each of its frame sets by: where it is learnt from
/// (`session_backend::LiveRule`), for the instance `instance` and the game its package's control
/// names.
pub(super) struct FrameRule {
    rule: LiveRule,
    instance: String,
    /// The `game` of the package's control, which `DisplayRuleView` names; `None` when it names
    /// none.
    game: Option<String>,
    /// Since 0.12.198: whether the Runtime asked takes the identity of the frame it is asked about.
    takes_frame: bool,
}

impl FrameRule {
    /// `rule` for the Runtime instance `instance` (its alias) and the package `resources`.
    pub(super) fn new(
        rule: LiveRule,
        instance: &str,
        resources: &actingcommand_lab::ExternallyVerifiedBundle,
    ) -> Self {
        let game = resources
            .loaded_bundle()
            .control()
            .and_then(|control| control.get("game"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let takes_frame = matches!(rule, LiveRule::Runtime(_))
            && crate::runtime_revision::takes_frame_of_display_rule_view();
        Self {
            rule,
            instance: instance.to_owned(),
            game,
            takes_frame,
        }
    }

    /// Whether the form may evaluate a frame of `device` size (width, height) on the package's
    /// base `base` itself (see the module header): `Ok` under the identity and a pure scale, and
    /// where the instance's own rule is read and it declares none; otherwise the refusal, before
    /// anything is decided or sent. `frame` is the frame's identity, where the Runtime gave one.
    pub(super) fn judge(
        &self,
        base: (u32, u32),
        device: (u32, u32),
        frame: Option<FrameId>,
    ) -> CliOutcome<()> {
        match &self.rule {
            LiveRule::Instance(None) => Ok(()),
            LiveRule::Instance(Some(rule)) => {
                actingcommand_lab::client_frame_under_rule(base, device, rule)
                    .map_err(|refused| super::refused_under_rule(&refused, base, device))
            }
            LiveRule::Runtime(client) => judged_by_the_runtime(
                client,
                &self.instance,
                self.game.as_deref(),
                base,
                device,
                frame.filter(|_| self.takes_frame),
            ),
        }
    }
}

/// The Runtime's own judgement of a frame of `device` size on `instance` for the package of `game`
/// whose base is `base` (`DisplayRuleView`), and what the form does by it (see the module header).
/// With `frame`, its identity, the Runtime judges it at the rotation it recorded, else at an unknown
/// one. A package whose control names no game is refused `package_invalid`; a request the Runtime
/// refuses, with the Runtime's own code ([`view_refused`]).
fn judged_by_the_runtime(
    client: &RuntimeClient,
    instance: &str,
    game: Option<&str>,
    base: (u32, u32),
    device: (u32, u32),
    frame: Option<FrameId>,
) -> CliOutcome<()> {
    let Some(game) = game else {
        return Err(CliError::package_invalid(
            "the package's control names no game, by which the Runtime is asked the display \
             layout rule its frames are judged under; nothing was decided or sent",
        ));
    };
    let view = match frame {
        Some(frame) => client.display_rule_view_of_frame(instance, game, device, Some(base), frame),
        None => client.display_rule_view(instance, game, device, Some(base), None),
    }
    .map_err(|error| view_refused(instance, error))?;
    match (view.map_kind, view.unresolved.as_ref()) {
        (Some(DisplayMapKind::Identity | DisplayMapKind::Scale), None) => Ok(()),
        (Some(DisplayMapKind::Translate), None) => {
            Err(translation_refused(view.rule_source, base, device))
        }
        (None, Some(refused)) => Err(unresolved_refused(refused, view.rule_source, base, device)),
        _ => Err(CliError::device(
            "the Runtime's answer of the display layout rule holds neither one map kind nor one \
             refusal; nothing was decided or sent",
        )),
    }
}

/// How a refusal's text names where the Runtime's rule came from.
fn source_text(source: DisplayRuleSource) -> &'static str {
    match source {
        DisplayRuleSource::GameRoot => "the game root's display layout",
        DisplayRuleSource::Instance => "the instance's display layout rule",
        DisplayRuleSource::None => "no display layout rule",
    }
}

/// The refusal of a frame of `device` size the Runtime maps onto the base `base` by a translation
/// under the rule from `source`: `display_map_unresolved` (`translation_unsupported`) at
/// `display_map_build` with both sizes (`actingcommand_lab::client_translation_refused`), its
/// values in `details`; the text names the forms the Runtime evaluates under the rule.
fn translation_refused(
    source: DisplayRuleSource,
    base: (u32, u32),
    device: (u32, u32),
) -> CliError {
    let refused = actingcommand_lab::client_translation_refused(base, device);
    CliError::new(
        ErrorKind::DeviceInstance,
        refused.code().as_str(),
        format!(
            "the Runtime maps the frame of {}x{} onto the package's base of {}x{} by a \
             translation under {}, which this form does not evaluate on the Lab's side (its \
             display_problem is in details); nothing was decided or sent. observe --capture and \
             do --capture with an element id are evaluated in the Runtime, under the rule",
            device.0,
            device.1,
            base.0,
            base.1,
            source_text(source)
        ),
        &["device"],
    )
    .with_details(Value::Object(refused.values().clone()))
}

/// The refusal of a frame of `device` size the Runtime's frame gate refuses for the base `base`
/// under the rule from `source`: the answer's outcome `refused` as it is, its code the refusal's
/// and its values the `details`.
fn unresolved_refused(
    refused: &Outcome,
    source: DisplayRuleSource,
    base: (u32, u32),
    device: (u32, u32),
) -> CliError {
    CliError::new(
        ErrorKind::DeviceInstance,
        refused.code().as_str(),
        format!(
            "the Runtime's frame gate does not map the frame of {}x{} onto the package's base of \
             {}x{} under {} (its code and values, in details, are the Runtime's answer); nothing \
             was decided or sent",
            device.0,
            device.1,
            base.0,
            base.1,
            source_text(source)
        ),
        &["device"],
    )
    .with_details(Value::Object(refused.values().clone()))
}

/// A `DisplayRuleView` the Runtime refused (`instance_unknown`, or a game root's
/// `display-layout.json` that cannot be read or is not one, as a Lab request is refused): its own
/// code, its values in `details`. A failure without a receipt is mapped as every Runtime-backed Lab
/// command maps it.
fn view_refused(instance: &str, error: RuntimeClientError) -> CliError {
    let Some(outcome) = error.receipt_outcome() else {
        return crate::runtime_slice_cli::map_runtime_error(error);
    };
    CliError::new(
        ErrorKind::DeviceInstance,
        outcome.code().as_str(),
        format!(
            "the Runtime refused to say how it judges a frame of {instance} ({}); nothing was \
             decided or sent",
            outcome.code().as_str()
        ),
        &["instance"],
    )
    .with_details(Value::Object(outcome.values().clone()))
}
