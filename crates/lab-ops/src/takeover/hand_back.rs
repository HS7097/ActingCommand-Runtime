// SPDX-License-Identifier: AGPL-3.0-only

//! The hand-back of a takeover (`handback <instance> --takeover <id>`; `contracts/lab-two-entries.md`
//! §9.3, "Taking an application over", "Hand back").
//!
//! For each member of the device only a pause with exactly the takeover id and exactly its deadline is
//! resumed, by the pause the status shows then (that owner epoch, that revision); a member that shows
//! none, or another pause, is `already_gone`, which is no failure (#517 TAKEOVER).
//!
//! Since 0.12.197 (the owner's direction that an application handed back while its battle still runs is
//! resumed and marked as being operated; the coordinator's rulings of 12-28 on it): where the takeover
//! holds an application declared realtime, `hand_over` (`RealtimeControl`, `runtime-client`
//! [`REALTIME_HAND_OVER_REVISION`]) is sent to that application, before any hold of the device is
//! released: any other application answers `normal`, which says nothing of the battle, and released on
//! that answer it could take the game from the front while its battle runs. Whether an application is
//! declared so is read beside the device's members, in the one read of the Runtime's facts; a takeover
//! without one sends what it always sent and answers byte for byte as before. What follows is read from
//! the Runtime alone, never from a frame of the Lab's own:
//!
//! | the hand-over | the holds | the row |
//! |---|---|---|
//! | answered with `run_out` | the Runtime's own pause `takeover.running_out` took their place: nothing is released | succeeds, `release` `running_out`, with `run_out` as the Runtime said it and its warnings |
//! | answered without it (no battle on, or `normal`) | released as before, each by the revision the status shows | as before, with what the Runtime saw |
//! | failed, or not answered: the application then shows `takeover.running_out` | as with `run_out` | succeeds, the failure a warning |
//! | the application still shows the takeover's hold | all kept, nothing sent | fails with that failure, `note` and `next` saying the way on |
//! | the application shows neither | the others' released as before | as before, the failure a warning |
//! | the status cannot be read | nothing sent | fails, `result_unknown` |
//!
//! The status after a failure is read on a connection of its own, since a failure may have ended the
//! call's, and the hand-over is not sent again by the row itself, but for one refusal: `lease_busy`,
//! the device held by another work of the Runtime's for a moment. That may be the Runtime's own look
//! at the battle once the takeover's deadline came, while the application still shows the takeover's
//! hold: a second later the pause has changed. So the row waits [`HAND_OVER_RETRY_PAUSE_MS`], reads the
//! status, on the same connection, which a refusal leaves whole, and, where the takeover still holds
//! the application, asks again, for [`HAND_OVER_BUSY_WAIT_MS`] from the first such refusal; what else
//! the status shows is one of the rows above. Refused so to the end, the row fails with it and every
//! hold is kept.
//!
//! Since 0.12.198 an application may be gone when its takeover is handed back: a running Runtime takes
//! one out of the applications of a phone while the others are held (Workflow #513;
//! `contracts/runtime-interface.md`, "The applications of one phone"). It has no hold left, so its
//! hand-back is done, not failed. One gone after the row's first status read shows no pause any more and
//! is `already_gone`. One gone before it, when it is the application named, is that too, its row
//! `registered` `false`, and the device is the one the takeover still holds, by its id.

use super::*;
use crate::live_view_probe::ProbeClock;
use actingcommand_contract::outcome::CauseRelation;
use actingcommand_contract::{
    REALTIME_JUDGEMENT_BOUND_MS, RealtimeProblem, RuntimeErrorCode, RuntimeReceiptState,
};

/// The `runtime-client` revision from which a Runtime takes a hand-over
/// ([`RealtimeAction::HandOver`]).
pub const REALTIME_HAND_OVER_REVISION: u64 = 44;

/// How long a hand-over refused `lease_busy` is asked again, from the first such refusal, in
/// milliseconds (45 000): the longest the Runtime judges one battle under the lease in the way, its own
/// look at the deadline among them ([`REALTIME_JUDGEMENT_BOUND_MS`], 40 000), and 5 000 for what it
/// does under that lease beside judging (the package loaded, the pauses replaced, the record written).
pub const HAND_OVER_BUSY_WAIT_MS: u64 = REALTIME_JUDGEMENT_BOUND_MS + 5_000;
/// The wait between such a refusal and the status read before the next hand-over, in milliseconds.
pub const HAND_OVER_RETRY_PAUSE_MS: u64 = 1_500;

/// The members of the row's line that say what a hand-over came to.
const RUN_OUT: &str = "run_out";
const RESULT_UNKNOWN: &str = "result_unknown";
const NEXT: &str = "next";
/// Since 0.12.198: `false` in the row of an application named that the Runtime holds no more.
const REGISTERED: &str = "registered";

/// How the row connects again: one more connection to the same Runtime, of its own.
pub type ConnectAgain<'a> = dyn Fn() -> Result<RuntimeClient, RuntimeClientError> + 'a;

/// `handback <instance> --takeover <id>` on `client` (the module's description): `root` the install
/// root, whose manifest says how its Runtime's facts are read and whether it takes a hand-over;
/// `connect_again` a connection of its own, made only after a hand-over that failed; `clock` the wait
/// while the device is held, read and paused only after a hand-over refused `lease_busy`. The answer:
/// `{instance, members}`, each member `{alias, release, resumed?, pause_reason?, outcome?,
/// realtime?}`, and after a hand-over `run_out` and `warnings` where there are any. A resume the
/// Runtime denies while the member still shows the takeover's pause, refuses otherwise or does not
/// answer, fails the row after every member was asked, the members beside the first such failure. Since
/// 0.12.198 an application named that the Runtime holds no more is `already_gone` with `registered`
/// `false`, a `note` saying so, beside the members of the device the takeover still holds.
pub fn hand_back(
    client: &RuntimeClient,
    selector: &str,
    id: &TakeoverId,
    root: Option<&Path>,
    connect_again: &ConnectAgain<'_>,
    clock: &dyn ProbeClock,
) -> Result<Map<String, Value>, Refusal> {
    let status = client.status().map_err(|error| Refusal::runtime(&error))?;
    let (named, unknown) = match select(&status, selector) {
        Ok(named) => (Some(named), None),
        Err(refusal) if refusal.outcome.is(RuntimeErrorCode::InstanceUnknown) => {
            (None, Some(refusal))
        }
        Err(refusal) => return Err(refusal),
    };
    let keys = [
        CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX,
        REALTIME_HOLDS_FACT_KEY,
    ];
    let facts = facts_of(client, &keys, root)?;
    // Since 0.12.198: with the application named gone, its device is the one the takeover still holds.
    let held = status
        .instances()
        .iter()
        .filter(|member| member.pause().is_some_and(|pause| id.holds(pause)))
        .collect::<Vec<_>>();
    let members = match named.or(held.first().copied()) {
        Some(member) => members_in(&status, member, &facts)?,
        None => Vec::new(),
    };
    let device = Device {
        named: named.map_or(selector, |named| named.instance_alias()),
        registered: named.is_some(),
        members,
        id,
    };
    // An id is a deadline, which two takeovers of two devices may share: nothing says then which of the
    // two was the gone application's, so neither is handed back.
    if let Some(unknown) = unknown
        && held.iter().any(|held| !device.holds_member(held))
    {
        return Err(unknown);
    }
    let handed = device.hand_over(client, &facts, root, (connect_again, clock))?;
    device.release(handed)
}

/// The device a takeover hands back: the application named, every member of it as the row's first
/// status read shows them, the one named first, and the takeover id. Since 0.12.198 the application
/// named may be `registered` no more: it is then no member.
struct Device<'s> {
    named: &'s str,
    registered: bool,
    members: Vec<&'s RuntimeInstanceStatus>,
    id: &'s TakeoverId,
}

/// What the hand-overs of a takeover came to, before any hold is released.
struct HandedOver {
    /// The connection the row goes on with: the call's, or the one made after a failure.
    client: RuntimeClient,
    /// By application asked, what the Runtime saw and pressed ([`realtime_view`]).
    judged: BTreeMap<String, Value>,
    /// The pause that took the place of the takeover's holds, where one did: as the answer gives it,
    /// and the applications it holds.
    run_out: Option<(Value, Vec<String>)>,
    warnings: Vec<Value>,
}

impl HandedOver {
    /// What `answer` says the Runtime saw and pressed on its application, kept for that member's row.
    fn saw(&mut self, answer: &RealtimeControlAnswer) {
        if let Some(judged) = realtime_view(answer) {
            self.judged.insert(answer.instance_alias.clone(), judged);
        }
    }

    /// Whether the pause under which the battle runs out holds the application `alias`.
    fn runs_out(&self, alias: &str) -> bool {
        self.run_out
            .as_ref()
            .is_some_and(|(_, held)| held.iter().any(|member| member == alias))
    }
}

impl Device<'_> {
    /// Whether `member` is one of the device's.
    fn holds_member(&self, member: &RuntimeInstanceStatus) -> bool {
        self.members
            .iter()
            .any(|own| own.instance_alias() == member.instance_alias())
    }

    /// The row of the application named when the Runtime holds it no more: it has no hold left.
    fn unregistered(&self) -> Option<Value> {
        (!self.registered).then(|| {
            let mut row = released(self.named, ALREADY_GONE);
            row.insert(REGISTERED.to_owned(), Value::Bool(false));
            Value::Object(row)
        })
    }

    /// `hand_over` sent to each application of the device that this takeover holds and declared
    /// realtime by `facts`, one after another, until one of them is answered with the pause that took
    /// the holds' place: before any hold of the device is released. None declared: nothing is sent.
    fn hand_over(
        &self,
        client: &RuntimeClient,
        facts: &RuntimeFactSnapshot,
        root: Option<&Path>,
        again: (&ConnectAgain<'_>, &dyn ProbeClock),
    ) -> Result<HandedOver, Refusal> {
        let mut handed = HandedOver {
            client: client.clone(),
            judged: BTreeMap::new(),
            run_out: None,
            warnings: Vec::new(),
        };
        let declared = self
            .members
            .iter()
            .filter(|member| member.pause().is_some_and(|pause| self.id.holds(pause)))
            .map(|member| member.instance_alias())
            .filter(|alias| declared_realtime(facts, alias, self.id))
            .collect::<Vec<_>>();
        if let Some(first) = declared.first() {
            realtime_hand_over_served(root)
                .map_err(|refusal| self.kept(first, refusal, NOTE_UNSERVED, None))?;
        }
        for alias in declared {
            self.hand_over_one(&mut handed, alias, again)?;
            if handed.run_out.is_some() {
                break;
            }
        }
        Ok(handed)
    }

    /// `hand_over` sent to the application `alias`, and again while the device is held
    /// ([`HAND_OVER_BUSY_WAIT_MS`] by the clock), what it came to in `handed`. The refusal of the row
    /// where the takeover still holds the application at the end, or the status after a failure was
    /// not read.
    fn hand_over_one(
        &self,
        handed: &mut HandedOver,
        alias: &str,
        (connect_again, clock): (&ConnectAgain<'_>, &dyn ProbeClock),
    ) -> Result<(), Refusal> {
        let mut busy_since = None;
        loop {
            let holder = issued_holder()?;
            let asked = handed.client.realtime_control_as(
                alias,
                holder,
                self.id.reason.clone(),
                RealtimeAction::HandOver,
            );
            let error = match asked {
                Ok(completed) => {
                    handed.saw(&completed.answer);
                    if let Some(run_out) = &completed.answer.run_out {
                        handed.run_out = Some((json!(run_out), run_out.instance_aliases.clone()));
                        let causes = completed.outcome.causes().iter();
                        handed
                            .warnings
                            .extend(causes.map(|cause| cli_line::warning(cause.outcome())));
                    }
                    return Ok(());
                }
                Err(error) => error,
            };
            // Whether the holds were replaced is not in a failure: the application's pause says it.
            if let Some(answer) = answered_on_failure(&error, alias) {
                handed.saw(answer);
            }
            let busy = device_busy(&error);
            let mut ask_again = false;
            let read = if busy {
                let now = clock.now_ms();
                let waited = now.saturating_sub(*busy_since.get_or_insert(now));
                ask_again = waited < HAND_OVER_BUSY_WAIT_MS;
                if ask_again {
                    clock.pause(HAND_OVER_RETRY_PAUSE_MS);
                }
                handed.client.status()
            } else {
                connect_again().and_then(|client| {
                    handed.client = client;
                    handed.client.status()
                })
            };
            let now = read.map_err(|unread| self.not_known(&error, &unread))?;
            let shown = scheduling::instance_pause(&now, alias);
            if shown.is_some_and(|pause| self.id.holds(pause)) {
                if ask_again {
                    continue;
                }
                let note = if busy {
                    NOTE_BUSY
                } else if package_changed(&error.outcome()) {
                    NOTE_PACKAGE_CHANGED
                } else {
                    NOTE_KEPT
                };
                let judged = handed.judged.remove(alias);
                return Err(self.kept(alias, Refusal::runtime(&error), note, judged));
            }
            handed.warnings.push(cli_line::warning(&error.outcome()));
            if let Some(deadline) = shown.and_then(running_out_until) {
                handed.run_out = Some(self.shown_running_out(&now, alias, deadline));
            }
            return Ok(());
        }
    }

    /// The pause of the application `alias` under which its battle runs out until `deadline`, as the
    /// status `now` shows it where the Runtime's own answer was lost: `run_out` without `watched`,
    /// which no status says, and the applications of the device it holds.
    fn shown_running_out(
        &self,
        now: &RuntimeControlPlaneStatus,
        alias: &str,
        deadline: u64,
    ) -> (Value, Vec<String>) {
        let others = self.members.iter().map(|member| member.instance_alias());
        let others = others.filter(|member| {
            *member != alias
                && scheduling::instance_pause(now, member).and_then(running_out_until)
                    == Some(deadline)
        });
        let held = std::iter::once(alias)
            .chain(others)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut run_out = Map::new();
        run_out.insert(
            "pause_reason".to_owned(),
            json!(TAKEOVER_RUNNING_OUT_PAUSE_REASON),
        );
        run_out.insert("expires_at_unix_ms".to_owned(), json!(deadline));
        run_out.insert("instance_aliases".to_owned(), json!(held));
        (Value::Object(run_out), held)
    }

    /// Every member released after `handed`: one the pause of a battle that runs out holds is left as
    /// it is (`running_out`), every other one's hold of this takeover is resumed by the pause the
    /// status shows then. The row's answer, or its first failure with it.
    fn release(&self, mut handed: HandedOver) -> Result<Map<String, Value>, Refusal> {
        let mut rows = Vec::from_iter(self.unregistered());
        let mut failed = None;
        for member in &self.members {
            let alias = member.instance_alias();
            let mut row = if handed.runs_out(alias) {
                let mut row = released(alias, RUNNING_OUT);
                row.insert(
                    "pause_reason".to_owned(),
                    json!(TAKEOVER_RUNNING_OUT_PAUSE_REASON),
                );
                row
            } else {
                let (row, error) = self.release_one(&handed.client, alias);
                failed = failed.or(error);
                row
            };
            if let Some(judged) = handed.judged.remove(alias) {
                row.insert(REALTIME.to_owned(), judged);
            }
            rows.push(Value::Object(row));
        }
        let mut answer = Map::new();
        answer.insert("instance".to_owned(), json!(self.named));
        answer.insert("members".to_owned(), Value::Array(rows));
        if let Some((run_out, _)) = handed.run_out {
            answer.insert(RUN_OUT.to_owned(), run_out);
        }
        if !handed.warnings.is_empty() {
            answer.insert(WARNINGS.to_owned(), Value::Array(handed.warnings));
        }
        if !self.registered {
            answer.insert(NOTE.to_owned(), json!(NOTE_UNREGISTERED));
        }
        match failed {
            None => Ok(answer),
            Some(error) => Err(Refusal {
                answer: Some(answer),
                ..Refusal::runtime(&error)
            }),
        }
    }

    /// The hold of this takeover on `alias` resumed, and the member's row; with the failure that kept
    /// it.
    fn release_one(
        &self,
        client: &RuntimeClient,
        alias: &str,
    ) -> (Map<String, Value>, Option<RuntimeClientError>) {
        let error =
            match scheduling::release_hold_where(client, alias, |pause| self.id.holds(pause)) {
                Ok(RecordingHoldReleased::Resumed(resumed)) => {
                    let mut row = released(alias, RESUMED);
                    row.insert("resumed".to_owned(), json!(resumed));
                    return (row, None);
                }
                Ok(RecordingHoldReleased::Gone(shown)) => return (gone(alias, shown), None),
                Err(error) => error,
            };
        match gone_after_denial(client, alias, self.id, &error) {
            Some(shown) => (gone(alias, shown), None),
            None => {
                let mut row = released(alias, KEPT);
                row.insert("outcome".to_owned(), outcome_value(&error.outcome()));
                (row, Some(error))
            }
        }
    }

    /// The hand-back that released nothing: the hand-over of `asked` failed with `refusal` (or was not
    /// sent) and the takeover still holds the device, as the row's first status read showed it. The
    /// refusal's line: `{instance, takeover, expires_at_unix_ms, members, note, next}`, `note` why it
    /// stands and what may follow, `next` the ways on, each a command line's words (the shape of the
    /// rescue module's `next`): the mode switched to normal, after which a hand-back leaves the game's
    /// own pause as it is; where the declaration's package changed the takeover declared realtime
    /// again; and the hand-back once more. `judged` is what the Runtime pressed before it failed,
    /// where it said so: on the row of `asked`.
    fn kept(&self, asked: &str, refusal: Refusal, note: &str, judged: Option<Value>) -> Refusal {
        let rows = self.members.iter().map(|member| {
            let alias = member.instance_alias();
            let mut row = match member.pause() {
                Some(pause) if self.id.holds(pause) => released(alias, KEPT),
                shown => gone(alias, shown.map(|pause| pause.pause_reason.clone())),
            };
            if alias == asked {
                row.insert("outcome".to_owned(), outcome_value(&refusal.outcome));
                if let Some(judged) = &judged {
                    row.insert(REALTIME.to_owned(), judged.clone());
                }
            }
            Value::Object(row)
        });
        let rows = self.unregistered().into_iter().chain(rows);
        let rows = rows.collect::<Vec<_>>();
        let mode = |mode: RealtimeMode| {
            json!([
                "takeover",
                "mode",
                asked,
                "--takeover",
                self.id.reason,
                "--mode",
                mode
            ])
        };
        let mut next = Map::new();
        if package_changed(&refusal.outcome) {
            next.insert(
                "takeover_mode_realtime".to_owned(),
                mode(RealtimeMode::Realtime),
            );
        }
        next.insert(
            "takeover_mode_normal".to_owned(),
            mode(RealtimeMode::Normal),
        );
        next.insert(HANDBACK.to_owned(), self.again());
        let mut answer = self.unreleased();
        answer.insert("members".to_owned(), Value::Array(rows));
        answer.insert(NOTE.to_owned(), json!(note));
        answer.insert(NEXT.to_owned(), Value::Object(next));
        Refusal {
            answer: Some(answer),
            ..refusal
        }
    }

    /// The hand-back that released nothing and does not know what became of its hand-over: it failed
    /// with `error`, and the status after it was not read (`unread`, a link of the row's outcome). The
    /// refusal's line: `{instance, takeover, expires_at_unix_ms, result_unknown, note, next}`.
    fn not_known(&self, error: &RuntimeClientError, unread: &RuntimeClientError) -> Refusal {
        let mut next = Map::new();
        next.insert(HANDBACK.to_owned(), self.again());
        let mut answer = self.unreleased();
        answer.insert(RESULT_UNKNOWN.to_owned(), Value::Bool(true));
        answer.insert(NOTE.to_owned(), json!(NOTE_NOT_KNOWN));
        answer.insert(NEXT.to_owned(), Value::Object(next));
        Refusal {
            outcome: error
                .outcome()
                .joined(CauseRelation::Related, unread.outcome()),
            text: Some(format!(
                "{error}; the status after it was not read: {unread}"
            )),
            answer: Some(answer),
        }
    }

    /// The members a refusal that released nothing begins with: the application named, the takeover id
    /// and its deadline.
    fn unreleased(&self) -> Map<String, Value> {
        let mut answer = Map::new();
        answer.insert("instance".to_owned(), json!(self.named));
        answer.insert("takeover".to_owned(), json!(self.id.reason));
        answer.insert("expires_at_unix_ms".to_owned(), json!(self.id.deadline));
        answer
    }

    /// This hand-back's own words.
    fn again(&self) -> Value {
        json!([HANDBACK, self.named, "--takeover", self.id.reason])
    }
}

/// Why nothing was released, for the caller to go on by (`note`).
const NOTE_KEPT: &str = "nothing was released: the takeover still holds the device. The Runtime may \
     have resumed the game before it failed: look before you press. At the takeover's deadline the \
     Runtime hands it over by itself. To end it sooner, hand back again once what the outcome names \
     is over, or switch the takeover to normal first, which leaves the game's own pause as it is.";
const NOTE_BUSY: &str = "nothing was released: the takeover still holds the device. The device was held \
     by other work each time the hand-over was asked for, over 45 seconds: hand back again in a \
     moment, or leave it, and at the takeover's deadline the Runtime hands it over by itself.";
const NOTE_PACKAGE_CHANGED: &str = "nothing was released: the takeover still holds the device. The \
     game's realtime declaration or its package changed since the takeover was declared realtime, so \
     the Runtime no longer judges its battle: declare it realtime again and hand back, or switch it to \
     normal and hand back, which leaves the game's own pause as it is.";
const NOTE_UNSERVED: &str = "nothing was sent and nothing released: the takeover still holds the \
     device until its deadline. The installed Runtime does not hand a realtime takeover over: update \
     it, or switch the takeover to normal and hand back, which leaves the game's own pause as it is.";
const NOTE_NOT_KNOWN: &str = "whether the takeover was handed over is not known, and nothing was \
     released. Read the application's pause in status: takeover.running_out, it was handed over and \
     nothing is left to do; the takeover id, hand back again.";

/// What a hand-back whose application the Runtime holds no more says of it (`note`).
const NOTE_UNREGISTERED: &str = "the Runtime holds no application of this name now: it was removed since \
     the takeover, or the name is another. Nothing of it is left to hand back; what the takeover still \
     held of its device was handed back by its id.";

/// Whether the Runtime of the install root `root` takes a hand-over: its manifest declares
/// `runtime-client` [`REALTIME_HAND_OVER_REVISION`] or later. Any other root is refused as
/// [`realtime_served`] refuses one, before the request is sent.
fn realtime_hand_over_served(root: Option<&Path>) -> Result<(), Refusal> {
    served_from(
        root,
        REALTIME_HAND_OVER_REVISION,
        "the install root's Runtime does not declare runtime-client 44 or later, which hands a \
         realtime takeover over: update the Runtime, or switch the takeover to normal and hand back",
    )
}

/// Whether `error` is the Runtime's refusal of a hand-over because the device is held (the wire code
/// `lease_busy`; nothing was looked at and nothing pressed).
fn device_busy(error: &RuntimeClientError) -> bool {
    error
        .projection()
        .is_some_and(|projection| projection.code == RuntimeErrorCode::LeaseBusy)
}

/// Whether `outcome` refuses a hand-over because the realtime declaration, or the package it names, is
/// no longer the one the takeover was declared under ([`RealtimeProblem::PackageChanged`]).
fn package_changed(outcome: &Outcome) -> bool {
    outcome.value("realtime_problem").and_then(Value::as_str)
        == Some(RealtimeProblem::PackageChanged.as_str())
}

/// A member's row: `{alias, release}`.
fn released(alias: &str, release: &str) -> Map<String, Value> {
    let mut row = Map::new();
    row.insert("alias".to_owned(), json!(alias));
    row.insert("release".to_owned(), json!(release));
    row
}

/// The row of a member that shows no pause of the takeover, `shown` the reason of the one it shows.
fn gone(alias: &str, shown: Option<SchedulingPauseReason>) -> Map<String, Value> {
    let mut row = released(alias, ALREADY_GONE);
    if let Some(shown) = shown {
        row.insert("pause_reason".to_owned(), json!(shown));
    }
    row
}

/// After the resume of the pause of the takeover `id` on `alias` failed with `error`: when the
/// Runtime denied it (a refusal before it changed anything) and one status read after it shows
/// that pause no more (it ended at its deadline, a person's pause took its place, another hand
/// lifted it, after the hand-back's read), `Some` with the reason of the pause shown then, or
/// none; `None` when the resume was not denied, that read failed, or the takeover's pause still
/// stands, which the row then reports as kept. Fix round 1: decided by what the status shows, not
/// by the denial's code.
fn gone_after_denial(
    client: &RuntimeClient,
    alias: &str,
    id: &TakeoverId,
    error: &RuntimeClientError,
) -> Option<Option<SchedulingPauseReason>> {
    let denied = error
        .received_receipt()
        .is_some_and(|receipt| receipt.state() == RuntimeReceiptState::Denied);
    if !denied {
        return None;
    }
    match scheduling::instance_pause_shown(client, alias).ok()? {
        Some(pause) if id.holds(&pause) => None,
        shown => Some(shown.map(|pause| pause.pause_reason)),
    }
}
