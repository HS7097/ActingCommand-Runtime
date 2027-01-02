// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 B1-2 (the coordinator's rulings 27 to 31 on board #513, and 32 to 38 of fix round
//! 1; `contracts/install-cli.md`, "Without a restart"; `contracts/runtime-interface.md`, "Changing
//! one instance while the Runtime runs"): the rescue module's `instance add` while a Runtime runs
//! that applies an added instance (`ApplyInstanceChange`, `runtime-client` 21), without a hold, a
//! pause of another instance, a shutdown or a start.
//!
//! - **Who is asked** ([`applies`]): a Runtime whose root's Runtime manifest declares
//!   `runtime-client` 21 or later. The module reads no revision from the Runtime itself (its
//!   `runtime-info` carries none); a declaration below 21, or one that cannot be read, keeps the
//!   restart path as it was.
//! - **The dry run** ([`dry_run`]): after check-config, the candidate's part and hash. The answer
//!   "this one instance added" takes the hot path; a refusal whose `instance_change_problem` is
//!   `not_single_instance`, `subsystems_changed` or `unsupported_change` ([`RESTART_PROBLEMS`]),
//!   and (fix round 1, ruling 34) a Runtime that does not know the request, the restart path with
//!   the same candidate; every other refusal refuses the command (`config_refused_by_target`, the
//!   Runtime's refusal as its cause) and a dry run with no answer (`runtime_not_running`, the
//!   client's failure as its cause), each before anything is held, swapped or journalled.
//! - **The operation**: one `config_replace` with no hold, S0 or guards: the candidate staged (it
//!   is the part), swapped in (the live file kept as `.prev-<ms>`), then the step `apply_change`
//!   ([`planned`], [`apply_step`]): the apply of the new file's hash, and after it a read of the
//!   Runtime's status and one of its configuration facts with three checks (ruling 30): the alias
//!   registered (`bindings`), held by `instance.added` (`pauses`, judged of a registered instance),
//!   and `config.selection` the new file's hash (`config`). A check that fails ends the operation
//!   `post_check_failed` (`alias`, `count`, `failed_checks`); the file stays (the Runtime applied
//!   it).
//! - **A refused apply** (rulings 28, 36, 37): the Runtime wrote nothing. The refusal is recorded
//!   in the step's evidence first; then the Runtime is read: the new file already in use (a Runtime
//!   that came up on it) is the change applied, checked as above; no Runtime answering, the stopped
//!   rule. Otherwise the swap is put back (`config_swap::put_back`: only the operation's own file is
//!   replaced) and the operation ends `config_refused_by_target`, the refusal its cause; a file
//!   another hand replaced since the swap is left as it is and the operation ends refused all the
//!   same, naming the files (`config_swap::replaced`). The command takes the restart path only for
//!   `unsupported_change` with the file put back (ruling 34, [`restarts`]).
//! - **An apply with no answer** (ruling 28; ruling 38: a connection dropped before the apply's
//!   receipt too): nothing is moved and the step stays `started`, the operation
//!   `install_operation_interrupted`. `op resume` of such a step (rulings 29, 35, 36) keeps what
//!   the first run recorded and adds its own record to `resumed`: a refusal recorded, the refused
//!   apply's end above; no Runtime answering, the stopped rule and, while the new file is there, the
//!   step done unchecked (the Runtime's next start reads it, and its entry starts paused; the answer
//!   says so and names the start and the undo, [`finished`]); the new file in use, the checks above,
//!   no apply; otherwise the apply is sent again.
//! - **Undo** ([`undo_allowed`], rulings 29, 35, 36): before the apply is sent, after a refusal
//!   (the file put back, or not taken as applied), or once it was sent while no Runtime runs, the
//!   swap is put back as any swap; once it is sent, while a Runtime answers, the undo is refused
//!   `change_applied` (`alias`): only removing the instance takes it back.
//! - **An Android handset** (Workflow #513 B1-H2; the coordinator's rulings of 12-05, 40 to 61;
//!   `contracts/install-cli.md`, "An Android handset without a restart"): the operation also
//!   stages and swaps the private binding file, its swap before the configuration's
//!   (`config_swap::BindingsSwap`), and the step names it (`bindings_swap`). The checks stay three
//!   (ruling 50: with the binding file swapped first, the three passing say it is in place too). A
//!   refused apply puts both back, the configuration first ([`refused_apply`]). Fix round 1 (ruling
//!   62): a file another hand replaced is left as it is, and the answer lists both files as they are
//!   now (`files`); hot slice 5 fix round 1: what that file has of the instance says where the other
//!   one goes ([`fitted`]), and two files that do not agree never end the operation. Every
//!   stop resumes and undoes as above: between the two swaps `op resume` swaps the configuration in
//!   and sends the apply, `undo` puts the binding file back. The checks also read the handset's
//!   link (`device.link` of the fact snapshot, `super::runtime::config_seen`); `unwatched`, which
//!   only a person's self-check opens again (ruling 61), has the answer's `next` name `emu
//!   selfcheck <alias>` ([`finished`]). `next` naming `instance add` again names the command and
//!   the alias alone (ruling 52: the journal keeps no device key).
//! - **An instance removed** (Workflow #513 B1-3b; the coordinator's rulings 88 to 96 on board
//!   #513; `contracts/install-cli.md`, "Removing an instance"): `instance remove` takes the same
//!   dry run ([`dry_run`] of [`InstanceChangeKind::Remove`]), and its one `config_replace` holds its
//!   target first (the hold's pause step of that one instance, `instance.removing`); its step
//!   `apply_change` says so (`remove: true`, [`removes`]) and differs where the rulings say: the
//!   three checks are the alias no longer registered (`bindings`), no pause row of it, neither in the
//!   status nor in the fact snapshot's pauses (`pauses`), and the new file in use (`config`); a
//!   refused apply puts the file back, then hands back the pause the operation set (ruling 91,
//!   [`end_hold`]), naming `config replace` of the candidate for a problem the restart path
//!   answers; `op resume` of the old file in use holds the target again when nothing holds it any
//!   more (ruling 94, [`hold_target`]); its undo is refused `change_applied` once the apply was
//!   sent, whether a Runtime runs or not, naming `instance add` again (ruling 95, [`way_back`]), and
//!   before it hands the pause back too (`super::undo`).
//! - **An entry changed** (Workflow #513 B1-4; `contracts/install-cli.md`, "Replacing the
//!   configuration without a restart"): `config replace` and `config restore` of a file that changes
//!   one instance's entry in members the running Runtime takes ([`dry_run_replace`]). Everything the
//!   dry run answers otherwise, a refusal and no answer too, takes the restart path as before, its
//!   step saying which keys do. The step `apply_change` says so (`change: true`; `quiet: true` when a
//!   member needs the instance quiet): then the operation's own pause step holds that one instance
//!   first and its release step hands it back after the apply. Its checks are three: the instance
//!   still registered (`bindings`), the new file in use (`config`) and (fix round 1, the
//!   coordinator's ruling) its run-time instructions as they were (`instructions`,
//!   `super::postcheck::instructions_after_apply`; fix round 2: the instance's own alone, since the
//!   Runtime runs on and others set theirs meanwhile): S0's are recorded just before the apply is
//!   sent ([`record_instructions`]), and an instruction the new file dropped or superseded ends the
//!   operation `post_check_failed` naming its key, the file in place and the operation's own hold
//!   kept, as after a restart. A refused apply puts the file back,
//!   then hands the pause back, as a removal's; one refused because another party holds the instance
//!   names the way on from that hold ([`way_on`]); its `op resume` holds the instance again likewise;
//!   its undo is allowed as an addition's (before the apply is sent, or once it was with no Runtime
//!   running), but refused `change_applied` while the running Runtime uses the new file, naming
//!   `config restore` of the kept file ([`way_back`]).
//! - **Hot slice 1** (Workflow #513, since 0.12.196), of all three kinds: a file from before that
//!   another hand put back already (the kept copy copied over it) needs no put-back
//!   (`config_swap::back_already`), so a refused apply ends with its refusal and nothing unfinished;
//!   the candidate is gone with it, so no restart follows and `next` names the command again. A check
//!   `instructions` that failed names `config set` of the dropped ones ([`set_again`]), fix round 1:
//!   beside `next`, as a way back nobody has to take ([`OPTIONAL_REVERT`]). And the live file is looked
//!   at again before every step up to the configuration's swap, `op resume`'s above all
//!   (`config_swap::base_changed`): another hand's change since is never swapped over. Fix round 1: an
//!   `op resume` that finds no Runtime reads the live files before it says done ([`changed_since`]):
//!   another hand's in place of the operation's ends it refused ([`ended_by_hand`]).
//! - Hot slice 4: a changed entry that names other backends ([`BackendsSaid`]): the Runtime takes them
//!   without opening them, so whether they open is what the resume that ends the operation's hold says.
//!   Fix round 1: a `release-hold` of the hold such a change kept says it as the change would have; the
//!   way back to dropped backend instructions is a command of its own ([`set_again`]); and a change
//!   refused for a resource fence names the way out of it ([`WAY_OUT`]).
//! - Hot slice 5 (since 0.12.198; `contracts/install-cli.md`, "The applications of one phone"): a handset
//!   is removed as any instance, its binding file's swap after the configuration's and put back before
//!   it ([`ApplyIntent::put_back_order`]); and an addition or a removal the Runtime refuses because the
//!   instance or its phone is not free now never restarts it: the answer says who has the phone and until
//!   when ([`waits_for`]). Fix round 1: with one of a handset's two files replaced by another hand, the
//!   two end agreeing on the instance, or the operation does not end ([`fitted`], [`end_replaced`]); and
//!   the restart that gives an application its group is not taken while somebody has its phone
//!   ([`phone_in_use`]).
//! - An emulator renumbered (Workflow #513, since 0.12.200; the coordinator's rulings of 12-28): the
//!   apply of a change that says which emulator the entry is also asks for the emulator before and the
//!   one now ([`send`]), and the answer says both ([`DeviceSaid`]). When the two do not have one name, or
//!   the Runtime did not say, the pause the operation set is not handed back by it: a person looks first
//!   whether it is the emulator meant, then ends it with `release-hold`, or takes the change back. So too
//!   where `op resume` finds no Runtime running: the release step then ends refused as the release of any
//!   hold does, and its answer says what to look at once a Runtime runs on the file.
//! - **An application moved to another device** (Workflow #513, since 0.12.201; the coordinator's
//!   rulings of 12-28; `contracts/install-cli.md`, "Between an emulator and a handset without a
//!   restart"): `instance device` asks a Runtime that answers devices ([`DEVICE_REVISION`]) for its dry
//!   run ([`dry_run_device`]); one that takes the change applies it ([`moves_device`]), any other answer
//!   takes the restart path unless `--hot-only` forbids it. Its operation holds the instance with
//!   `instance.device_changed` before a file is moved and never releases it: a person's resume does,
//!   which opens the new device for the first time. To a handset the binding file goes in before the
//!   configuration, back to an emulator after it, and a refused apply puts them back the other way
//!   round ([`ApplyIntent::put_back_order`]), so that a stop between the two leaves a row no handset has.
//!   A fourth check says that the instance is still held. The pause goes back with a refused apply only
//!   while the configuration in place is certain to name the device from before ([`end_hold`]): another
//!   hand's file that has the change is what the next start reads. On resume the Runtime's selection
//!   must identify one of the two versions. Without a Runtime there is no proof that the pause
//!   survives: reverse the swaps before a start, even if the apply was never sent ([`resume_device`]).

use super::config_swap::{self, BY_HAND, Candidate, PAIR, PairSaid};
use super::deploy::StepEnd;
use super::files;
use super::hold::{HoldReport, OwnRelease};
use super::host::Host;
use super::instance_device::{
    DEVICE_CHANGED_PAUSE_REASON, EMULATOR_KIND, HANDSET_KIND, KEPT_MEMBERS, kept_answer,
};
use super::journal::{Journal, Operation, PlannedStep, StepKind, StepState};
use super::manifest::{self, Half};
use super::plan::{self, Loaded};
use super::postcheck::INSTRUCTIONS;
use super::runtime::{ChangeFailed, ConfigSeen, PauseFailed, RuntimeSeen};
use super::state::{KindLocation, Paths};
use crate::codes::{InstallLocation, InstallRefusal};
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};
use actingcommand_contract::outcome::{CauseRelation, Detail, Outcome, OutcomeEnvelope};
use actingcommand_contract::{
    BACKEND_MEMBERS, DeviceLinkState, EMULATOR_MEMBERS, INSTANCE_ADDED_PAUSE_REASON,
    InstanceChange, InstanceChangeKind, SchedulingPauseReason, SchedulingResumeSelfCheck,
    TAKEOVER_RUNNING_OUT_PAUSE_REASON,
};
use actingcommand_lab_ops::devices::AliasRow;
use actingcommand_lab_ops::takeover::{HANDBACK, TakeoverId};
use actingcommand_runtime_client::ClientCode;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::path::Path;

/// The `runtime-client` revision of `ApplyInstanceChange`.
pub(crate) const APPLY_REVISION: u64 = 21;
/// The interface whose declaration says which revisions a Runtime serves.
const CLIENT_INTERFACE: &str = "runtime-client";
/// The problems of a refused dry run that the restart path answers (ruling 27): a change of more
/// than one instance (hot slice 5: an addition that gives another entry its device group among them), of
/// the subsystems, or one this Runtime does not apply (the handset whose id keys the others of its phone
/// removed, a member of an entry only a restart takes, an installed Runtime, a Runtime that
/// serves the dry run alone).
pub(crate) const RESTART_PROBLEMS: [&str; 3] = [
    "not_single_instance",
    "subsystems_changed",
    "unsupported_change",
];
/// Fix round 1 (ruling 34): the one problem of a refused apply that the restart path answers; a
/// dry run that passed and an apply refused otherwise say that something changed in between.
const APPLY_RESTART_PROBLEM: &str = "unsupported_change";
/// The value that says why the Runtime refused a change (`instance_change_refused` carries it).
const CHANGE_PROBLEM: &str = "instance_change_problem";
/// The three checks after an apply (ruling 30), named as the restart path's post-start rows that
/// judge the same: the alias registered, its pause, the configuration the Runtime uses.
const BINDINGS: &str = "bindings";
const PAUSES: &str = "pauses";
pub(crate) const CONFIG: &str = "config";
/// The members of the step's evidence: the Runtime's refusal (fix round 1, ruling 36: recorded
/// before anything else), the swap put back, the checks, and each run after the first (ruling 38).
const REFUSED: &str = "refused";
pub(crate) const PUT_BACK: &str = "put_back";
pub(crate) const VERIFIED: &str = "verified";
pub(crate) const RESUMED: &str = "resumed";
/// Workflow #513 B1-H2: the intent member naming the binding file's swap, and the member of the
/// checks' record that holds the handset's link as the fact snapshot showed it.
const BINDINGS_SWAP: &str = "bindings_swap";
const LINK: &str = "link";
/// Workflow #513 B1-H2 (ruling 52): the member of a handset's record (`instance_add`'s input) that
/// tells it from an emulator's; its record holds no device key.
const DEVICE_MEMBER: &str = "device";
/// Workflow #513 B1-H2 (ruling 61): the `next` form that names the self-check of an instance (the
/// Lab's row `emu selfcheck`).
pub(crate) const SELF_CHECK: &str = "selfcheck";
/// Workflow #513 B1-3b: the intent member of a removal's step (`true`; absent for an addition), the
/// member of its checks' record that says whether the fact snapshot's pauses hold a row of the alias,
/// and the member of a resumed run's record that says it held the target again.
const REMOVE_MEMBER: &str = "remove";
const PAUSE_ROW: &str = "pause_row";
const REPAUSED: &str = "repaused";
/// Workflow #513 B1-3b fix round 1 (ruling 102): the member of a removal's checks' record that says
/// the held pauses' fact could not be read (`pause_row` then `null`, the check `pauses` failed).
const PAUSE_ROWS_UNREAD: &str = "pause_rows_unread";
/// Workflow #513 B1-3b (ruling 88): the `next` form of `config replace` of the candidate.
pub(crate) const CONFIG_REPLACE: &str = "config_replace";
/// Workflow #513 B1-4: the intent members of the step of a changed entry (`true`; absent for any
/// other): that it is one, and that its instance is held first; the same name as the member of the
/// journal's record of the change.
const CHANGE_MEMBER: &str = "change";
const QUIET_MEMBER: &str = "quiet";
/// Workflow #513 B1-4: the `next` form of `config restore` of the file a change replaced.
const CONFIG_RESTORE: &str = "config_restore";
/// Workflow #513 hot slice 1: the `next` form of a removal whose candidate is gone.
const INSTANCE_REMOVE: &str = "instance_remove";
/// The `next` form of `instance add` again.
const INSTANCE_ADD: &str = "instance_add";
/// Workflow #513 hot slice 5: the problem of an apply refused because its instance, or its phone, is
/// not free now: no restart is the answer to it.
const NOT_QUIET_PROBLEM: &str = "instance_not_quiet";
/// Workflow #513 hot slice 5: the member of an answer that says what an addition or a removal waits for
/// ([`waits_for`]), and what it says of itself in words.
const WAITING_FOR: &str = "waiting_for";
const BUSY_NOTE: &str = "these applications have the phone now, and it was not taken from them: run the \
                         command again once what they run is over; nothing was changed and the Runtime \
                         was not restarted";
const HELD_NOTE: &str = "these applications are held until due_at_unix_ms: have whoever holds them hand \
                         them back (or declare a realtime takeover normal), or wait for that time, then \
                         run the command again; nothing was changed and the Runtime was not restarted";
const RUNNING_OUT_NOTE: &str = "a battle runs out after its takeover was handed back: nobody holds these \
                                applications any more, so there is nothing to hand back. It is over when \
                                the battle is, at due_at_unix_ms at the latest, or once a person resumes \
                                the application; then run the command again. Nothing was changed and the \
                                Runtime was not restarted";
const FENCED_NOTE: &str = "a close of these applications' session is not confirmed, which keeps the phone: \
                           a self-check of theirs that passes ends that; then run the command again. The \
                           configuration was not changed and the Runtime was not restarted";
const CHANGED_WAIT_NOTE: &str = "these applications have the phone now. Both files have the change \
                                 already, so there is nothing to run again: the Runtime takes it at its \
                                 next start; restart it only once they are free";
const RESUME_WAIT_NOTE: &str = "the move is unfinished. Leave both files in place and run op resume \
                                 after the pause with a deadline ends";
/// Workflow #513 hot slice 5 fix round 1: the members of an addition's record that name its device group
/// and the applications given that group with it (`super::instance_add`).
const DEVICE_GROUP: &str = "device_group";
const GROUPED: &str = "grouped";
/// Workflow #513 hot slice 1 fix round 1 (the coordinator's ruling): the member of an answer, beside
/// `next`, that holds the way back to the instructions an applied file dropped, for who wants their
/// old values: `config set` of them ([`set_again`]) and what it says of itself. `next` names only what
/// is left to do, and whoever ran this command as such would put the old values over the file's.
const OPTIONAL_REVERT: &str = "optional_revert";
const CONFIG_SET: &str = "config_set";
/// Hot slice 4 fix round 1: the same of the dropped instructions on the instance's backends, which the
/// Runtime takes with no other key in one command.
const CONFIG_SET_BACKENDS: &str = "config_set_backends";
const OPTIONAL_REVERT_NOTE: &str = "optional, no step of this change: the change dropped these \
                                    run-time instructions, and each command here sets their old \
                                    values again over the ones the new file gives; run one only to \
                                    have those old values back";
/// Workflow #513 hot slice 4: the member of an answer, and of its release step's evidence, that says
/// whether the backends a changed entry names opened ([`BackendsSaid`]), and what it says of itself
/// while they are not known to.
pub(crate) const BACKENDS: &str = "backends";
const BACKENDS_NOTE: &str = "the new backends are opened for the first time when the instance's \
                             pause ends and its device is prepared, and the file is in place by \
                             then: ones that do not open leave the instance unavailable until the \
                             file is changed back, or to others, the same way, or a config set \
                             sets others";
/// Hot slice 4 fix round 1 (the coordinator's ruling): the member of a refused change's answer that
/// holds the way out when the instance is fenced for a cause other backends do not remedy: the
/// commands (`steps`) in their order, which no form of `next` has, and what it says of itself. Since
/// 0.12.205 also of an `op resume` that only a restart lets go on
/// ([`super::instance_binding::SettledBy::restart_first`]).
pub(crate) const WAY_OUT: &str = "way_out";
const WAY_OUT_NOTE: &str = "the instance is fenced, and only a self-check that passes ends that while \
                            the Runtime runs; when the backends in use cannot pass one, or the \
                            emulator in use is gone, a restart ends it: run these in order, the file \
                            put in place while no Runtime runs";
/// Since 0.12.200: the `runtime-client` revision whose apply answers the device a changed instance had
/// and the one it has now, when it is asked.
pub(crate) const DEVICE_REVISION: u64 = 46;
/// Since 0.12.200: the member of an answer that says both emulators of a changed entry
/// ([`DeviceSaid`]), its member that says whether they have one name, and what it says of itself when
/// they do not or it is not known.
pub(crate) const DEVICE: &str = "device";
const SAME_NAME: &str = "same_name";
const DEVICE_NOTE: &str = "the emulator under the new number is not known to have the name the one \
                           before had: the pause this change set stays until somebody has looked \
                           whether it is the emulator meant; next names the release-hold that ends \
                           it, and change_back takes the change back";
/// [`DEVICE_NOTE`] where the pause on the instance is not the operation's to keep.
const DEVICE_THEIRS_NOTE: &str = "the emulator under the new number is not known to have the name the \
                                  one before had: look whether it is the emulator meant before the \
                                  instance's pause, which this change did not set, ends; change_back \
                                  takes the change back";
/// [`DEVICE_NOTE`] where `op resume` took the change for made with no Runtime running, so that none said
/// which emulator the instance is on now.
const DEVICE_UNREAD_NOTE: &str = "the instance's emulator number was changed in the file, and no Runtime \
                                  ran to say which emulator that is: once one runs on the file, look \
                                  whether it is the emulator meant before the instance's pause ends; \
                                  change_back takes the change back";
/// Since 0.12.200: what a release step that hands nothing back says for it ([`DeviceSaid::kept`]).
pub(crate) const DEVICE_TO_CHECK: &str = "device_to_check";
/// Since 0.12.201: what the member [`DEVICE`] of `instance device` without a restart says of itself
/// ([`say_moved`]): held by the pause its reason names; by another party's; by none, which fails the
/// checks; and refused with another hand's
/// configuration in place that may have the change ([`held_on`]).
const MOVED_NOTE: &str = "the application stays paused: its new device is opened for the first time when \
                          that pause ends, which next.resume does. Look at that device first; change_back \
                          is the way back to the one before";
const MOVED_THEIRS_NOTE: &str = "the application stays under the pause it had, which this change did not \
                                 set: its new device is opened for the first time when that pause ends. \
                                 Look at that device first; change_back is the way back to the one before";
const MOVED_DEADLINE_NOTE: &str = "the pause now on the application expires at due_at_unix_ms. It cannot \
                                   keep the application stopped for inspection of its new device";
const MOVED_UNPAUSED_NOTE: &str = "the application is on its new device and is not paused: somebody ended \
                                   its pause meanwhile. next.pause_changed pauses it again; change_back is \
                                   the way back to the device before";
const MOVED_OFFLINE_NOTE: &str = "the move could not be confirmed with the Runtime stopped. The previous \
                                  files are in place. Check the application and its pause after startup \
                                  before moving it again";
const LEFT_RUNNING_NOTE: &str = "The emulator was running. The Runtime leaves it running and no longer \
                                 manages it.";
const HELD_ON_NOTE: &str = "the application stays paused though the Runtime refused the change: another \
                            hand's configuration is in place, which may name the new device, and the \
                            Runtime's next start takes it. Look at the file and at both devices before \
                            the application is resumed";
/// Since 0.12.201: the `next` forms of `instance device`, and of the pause of an instance it moved.
const INSTANCE_DEVICE: &str = "instance_device";
/// The switch and the journal input that keep a device move on the single-instance path.
pub(crate) const HOT_ONLY: &str = "hot_only";
const UNCONFIRMED: &str = "unconfirmed";
const REPAUSE_REFUSED: &str = "repause_refused";
const PAUSE_CHANGED: &str = "pause_changed";
const RESUME: &str = "resume";
/// Since 0.12.201: [`BUSY_NOTE`] and [`WAY_OUT_NOTE`] of `instance device`.
const DEVICE_BUSY_NOTE: &str = "these applications are not quiet: something of theirs runs, waits or holds \
                                the device. Run the command again once it is over; both files are as \
                                before and the Runtime was not restarted";
const DEVICE_WAY_OUT_NOTE: &str = "the instance is fenced, and only a self-check that passes ends that \
                                   while the Runtime runs; when its device cannot pass one, or is gone, \
                                   a restart ends it: run these in order";
/// Workflow #513 B1-4: the member of the restart path's step `dry_run` that names the keys the
/// Runtime takes only with a restart, and the member that holds a change it answered.
const RESTART_KEYS: &str = "restart_keys";
/// Workflow #513 B1-3b (ruling 88): the edge's check that a Runtime is asked a removal only once its
/// manifest declares [`APPLY_REVISION`].
const APPLY_EDGE_CHECK: &str = "runtime_serves_apply";

/// Workflow #513 B1-4: what the step `apply_change` of an operation asks of the running Runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApplyKind {
    /// `instance add`: the instance added.
    Add,
    /// Workflow #513 B1-3b: `instance remove`: the instance removed.
    Remove,
    /// `config replace` and `config restore`: one instance's entry changed.
    Change,
    /// Since 0.12.201: `instance device`: a changed entry whose instance is held and stays so.
    Device,
}

impl ApplyKind {
    /// The kind of an operation whose journal input is `input`. One of the external runners
    /// (`config_swap::RUNNER_INPUT`) is of no instance and holds none, as an addition holds none; its
    /// step is planned and run by `super::runner_change`, which reads no kind.
    pub(crate) fn of(input: Option<&str>) -> Self {
        match input {
            Some(config_swap::REMOVED_INPUT) => Self::Remove,
            Some(config_swap::CHANGED_INPUT) => Self::Change,
            Some(config_swap::DEVICE_INPUT) => Self::Device,
            _ => Self::Add,
        }
    }
}

/// Whether the root's Runtime applies an added instance: its Runtime manifest declares
/// `runtime-client` [`APPLY_REVISION`] or later. A manifest or a declaration that cannot be read
/// says no.
pub(crate) fn applies(paths: &Paths) -> bool {
    declares(paths, APPLY_REVISION)
}

/// Whether the root's Runtime manifest declares `runtime-client` `revision` or later; one that
/// cannot be read says no.
pub(crate) fn declares(paths: &Paths, revision: u64) -> bool {
    declares_of(paths, CLIENT_INTERFACE, revision)
}

/// External runners L1: whether the root's Runtime manifest declares `revision` or later of
/// `interface`; one that cannot be read says no.
pub(crate) fn declares_of(paths: &Paths, interface: &str, revision: u64) -> bool {
    declared(paths, interface).is_some_and(|[_, max]| max >= revision)
}

/// The range of `interface` the root's Runtime manifest declares; `None` when the manifest or the
/// declaration cannot be read.
fn declared(paths: &Paths, interface: &str) -> Option<[u64; 2]> {
    manifest::read_manifest(&paths.root.join(Half::Runtime.dir()))
        .ok()
        .and_then(|manifest| manifest.speaks())
        .and_then(|speaks| speaks.get(interface).copied())
}

/// Workflow #513 B1-3b (ruling 88): the interface edge a removal is refused by when the root's
/// Runtime is not asked ([`applies`] says no): the range its manifest declares (none when it cannot
/// be read) against the revision of `ApplyInstanceChange`, failed.
pub(crate) fn apply_edge(paths: &Paths) -> plan::Edge {
    apply_edge_at(paths, APPLY_REVISION)
}

/// [`apply_edge`] against the revision `revision` (External runners E3: the one that applies a change
/// of the external runners, `super::runner_change`).
pub(crate) fn apply_edge_at(paths: &Paths, revision: u64) -> plan::Edge {
    edge_at(paths, CLIENT_INTERFACE, APPLY_EDGE_CHECK, revision)
}

/// External runners L1: the failed edge `check` of `interface`: the range the root's Runtime manifest
/// declares (none when it cannot be read) against the revision `revision` the command needs.
pub(crate) fn edge_at(
    paths: &Paths,
    interface: &'static str,
    check: &'static str,
    revision: u64,
) -> plan::Edge {
    let party = |party: &'static str, source: &'static str, range: Option<[u64; 2]>| plan::Party {
        party,
        source,
        range,
        game: None,
    };
    plan::Edge {
        interface,
        check,
        result: plan::EdgeResult::Fail,
        parties: vec![
            party("R", "manifest", declared(paths, interface)),
            party("I", "request", Some([revision, revision])),
        ],
        keys: Vec::new(),
    }
}

/// The `instance_change_problem` of the Runtime's refusal of a change in `outcome`: its own, or
/// that of a cause below it. Fix round 1: found by the value the refusal alone carries.
pub(crate) fn problem(outcome: &Outcome) -> Option<&str> {
    outcome
        .value(CHANGE_PROBLEM)
        .and_then(Value::as_str)
        .or_else(|| {
            outcome
                .causes()
                .iter()
                .find_map(|link| problem(link.outcome()))
        })
}

/// Fix round 1 (rulings 34 and 37): whether the hot path's operation that ended as `outcome`, its
/// step `apply_change` having recorded `evidence`, sends the command to the restart path: the apply
/// refused `unsupported_change` and the file put back. Workflow #513 hot slice 1: by the operation,
/// not by another hand ([`BY_HAND`]): the candidate the restart would swap in is gone then, and that
/// hand wants the file from before.
pub(crate) fn restarts(outcome: &Outcome, evidence: &Value) -> bool {
    let says = |member: &str| evidence.get(member).and_then(Value::as_bool) == Some(true);
    problem(outcome) == Some(APPLY_RESTART_PROBLEM) && says(PUT_BACK) && !says(BY_HAND)
}

/// What the dry run decided.
pub(crate) enum DryRun {
    /// The Runtime takes the candidate as the one instance added: the hot path. Workflow #513
    /// B1-3b: or removed.
    Applies(InstanceChange),
    /// The Runtime refused it with a problem of [`RESTART_PROBLEMS`], or (fix round 1) does not
    /// know the request: the restart path; its answer. Workflow #513 B1-3b: a removal, which has no
    /// restart path, is refused then (ruling 88).
    Restart(Outcome),
}

/// The id an answer names, as the configuration spells it.
fn id_text(change: &InstanceChange) -> Option<String> {
    change
        .instance_id
        .as_ref()
        .and_then(|id| serde_json::to_value(id).ok())
        .and_then(|id| id.as_str().map(str::to_owned))
}

/// Whether `change` is the change of `kind` of the instance `record` records (`instance_add`'s
/// record; Workflow #513 B1-3b: or `instance_remove`'s): its alias and id.
fn names(change: &InstanceChange, record: &Value, kind: InstanceChangeKind) -> bool {
    change.kind == kind
        && change.instance_alias.as_deref() == record.get("alias").and_then(Value::as_str)
        && id_text(change).as_deref() == record.get("instance_id").and_then(Value::as_str)
}

/// The dry run of `candidate`, staged as `part` beside the configuration file, for the change of
/// `kind` of the instance `record` records, as the command `command` (module documentation).
/// Nothing is written.
pub(crate) fn dry_run(
    host: &dyn Host,
    loaded: &Loaded,
    candidate: &Candidate,
    part: &str,
    record: &Value,
    kind: InstanceChangeKind,
    command: InstallLocation,
) -> Result<DryRun, Outcome> {
    let config_sha256 = format!("sha256:{}", candidate.sha256);
    let refused_by_target = |cause: Outcome| {
        super::refusal(command, InstallRefusal::ConfigRefusedByTarget)
            .path(&candidate.path)
            .joined(CauseRelation::CausedBy, cause)
    };
    match host
        .runtime()
        .apply_instance_change(&loaded.state_root, &config_sha256, Some(part), true)
    {
        Ok(change) if names(&change, record, kind) => Ok(DryRun::Applies(change)),
        // Another change than the one composed: the configuration in use is not the one the
        // candidate was composed from.
        Ok(_) => Err(refused_by_target(Outcome::new(
            ClientCode::RuntimeResultUnexpected,
        ))),
        Err(ChangeFailed::Refused(refused))
            if problem(&refused).is_some_and(|value| RESTART_PROBLEMS.contains(&value)) =>
        {
            Ok(DryRun::Restart(refused))
        }
        Err(ChangeFailed::Refused(refused)) => Err(refused_by_target(refused)),
        // Fix round 1 (ruling 34, review K1): a Runtime that does not know the request.
        Err(ChangeFailed::Unsupported(unsupported)) => Ok(DryRun::Restart(unsupported)),
        Err(ChangeFailed::Unknown(cause)) => {
            Err(super::refusal(command, InstallRefusal::RuntimeNotRunning)
                .path(&loaded.state_root)
                .joined(CauseRelation::CausedBy, cause))
        }
    }
}

/// Workflow #513 B1-4: what the dry run of a file `config replace` or `config restore` puts in place
/// decided.
pub(crate) enum ReplaceDryRun {
    /// The Runtime takes it as one instance's entry changed: the hot path.
    Applies(InstanceChange),
    /// The restart path, as before the dry run was asked: its step's outcome (the Runtime's refusal,
    /// or what kept it from answering; none when it answered another change than that) and result.
    Restart(Option<Outcome>, Value),
}

/// Workflow #513 B1-4: the keys the Runtime's refusal of a change in `outcome` names, its own or
/// those of a cause below it.
fn refused_keys(outcome: &Outcome) -> Option<&Value> {
    if outcome.value(CHANGE_PROBLEM).is_some() {
        return outcome.value("keys");
    }
    outcome
        .causes()
        .iter()
        .find_map(|link| refused_keys(link.outcome()))
}

/// Workflow #513 hot slice 5: what the step `dry_run` of an addition its refusal `refused` sends to the
/// restart path says beside it, as `config replace`'s says it: the keys that need the restart
/// ([`RESTART_KEYS`]); nothing when the refusal names none.
pub(crate) fn restart_result(refused: &Outcome) -> Value {
    refused_keys(refused).map_or(Value::Null, |keys| json!({ RESTART_KEYS: keys }))
}

/// Workflow #453 P3 fix round 1: the subsystem a Runtime's manifest has only once its configuration names
/// a recognition package, on once it can use one; its refusal of a change names it in `keys`.
const RECOGNITION_PACKAGES: &str = "recognition_packages";

/// Workflow #453 P3 fix round 1 (`contracts/install-cli.md`, "The packages its server declares"): whether
/// `refused`, the Runtime's refusal of an instance added, says that the instance brings the first
/// recognition package the Runtime would use: the subsystem [`RECOGNITION_PACKAGES`] is not there, or off,
/// until then, and a change that turns a subsystem on takes a restart.
pub(crate) fn brings_first_recognition_package(refused: &Outcome) -> bool {
    refused_keys(refused)
        .and_then(Value::as_array)
        .is_some_and(|keys| keys.iter().any(|key| key == RECOGNITION_PACKAGES))
}

/// Workflow #513 B1-4: the dry run of `candidate`, staged as `part` beside the configuration file, for
/// `config replace` or `config restore`. Only a change of one instance's entry takes the hot path. An
/// instance added or removed so, the external runners alone (which this command applies only with a
/// restart), a file that is the one in use, every refusal (`restart_keys` the keys it names) and a
/// dry run with no answer take the restart path as it was before: check-config passed the file
/// already, and the restart path judges what it judged. Nothing is written.
pub(crate) fn dry_run_replace(
    host: &dyn Host,
    loaded: &Loaded,
    candidate: &Candidate,
    part: &str,
) -> ReplaceDryRun {
    let config_sha256 = format!("sha256:{}", candidate.sha256);
    match host
        .runtime()
        .apply_instance_change(&loaded.state_root, &config_sha256, Some(part), true)
    {
        Ok(change)
            if change.kind == InstanceChangeKind::Change && change.instance_alias.is_some() =>
        {
            ReplaceDryRun::Applies(change)
        }
        Ok(change) => ReplaceDryRun::Restart(None, json!(change)),
        Err(ChangeFailed::Refused(refused)) => {
            let keys = refused_keys(&refused).cloned().unwrap_or(Value::Null);
            ReplaceDryRun::Restart(Some(refused), json!({ RESTART_KEYS: keys }))
        }
        Err(ChangeFailed::Unsupported(cause) | ChangeFailed::Unknown(cause)) => {
            ReplaceDryRun::Restart(Some(cause), Value::Null)
        }
    }
}

/// Since 0.12.201 (`contracts/install-cli.md`, "Between an emulator and a handset without a restart"):
/// the dry run of `candidate`, staged as `part` beside the configuration file, for `instance device` of
/// the instance `record` records: [`dry_run_replace`]'s, whose every answer but the change of that one
/// instance's entry takes the restart path as before the dry run was asked. A Runtime that declares less
/// than [`DEVICE_REVISION`] never took such a change and is not asked: `None`. Nothing is written.
pub(crate) fn dry_run_device(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    candidate: &Candidate,
    part: &str,
    record: &Value,
) -> Option<ReplaceDryRun> {
    if !declares(paths, DEVICE_REVISION) {
        return None;
    }
    Some(match dry_run_replace(host, loaded, candidate, part) {
        ReplaceDryRun::Applies(change) if !names(&change, record, InstanceChangeKind::Change) => {
            ReplaceDryRun::Restart(None, json!(change))
        }
        judged => judged,
    })
}

/// Since 0.12.201: whether `change` is of which device drives its instance. `config replace` and `config
/// restore` of such a file restart as before: they release their hold, and only `instance device` swaps
/// the private binding file with the configuration and leaves the instance paused.
pub(crate) fn names_the_device(change: &InstanceChange) -> bool {
    change
        .changed_members
        .iter()
        .any(|member| member == DEVICE_MEMBER)
}

/// The step `apply_change` of the operation that swaps `candidate` in for the instance `added`
/// records, the configuration's swap its step `swap`. Workflow #513 B1-H2: the binding file's swap
/// its step `bindings_swap`, when the operation has one (an Android handset's; the member is
/// absent otherwise). Workflow #513 B1-3b: of [`ApplyKind::Remove`], the instance `added` records is
/// removed (`remove: true`; absent for an addition, whose intent is the one of before). Workflow
/// #513 B1-4: of [`ApplyKind::Change`], its entry is changed (`change: true`), the instance held
/// first when the record says so (`quiet: true`). Since 0.12.201: of [`ApplyKind::Device`] both, always.
pub(crate) fn planned(
    candidate: &Candidate,
    added: &Value,
    swap: usize,
    bindings_swap: Option<usize>,
    kind: ApplyKind,
) -> PlannedStep {
    let mut intent = json!({
        "config_sha256": format!("sha256:{}", candidate.sha256),
        "replaced_sha256": format!("sha256:{}", candidate.live_sha256),
        "alias": added.get("alias"),
        "instance_id": added.get("instance_id"),
        "swap": swap,
    });
    if let Some(bindings_swap) = bindings_swap {
        intent[BINDINGS_SWAP] = json!(bindings_swap);
    }
    match kind {
        ApplyKind::Add => {}
        ApplyKind::Remove => intent[REMOVE_MEMBER] = Value::Bool(true),
        ApplyKind::Change => {
            intent[CHANGE_MEMBER] = Value::Bool(true);
            if added.get(QUIET_MEMBER).and_then(Value::as_bool) == Some(true) {
                intent[QUIET_MEMBER] = Value::Bool(true);
            }
        }
        ApplyKind::Device => {
            intent[CHANGE_MEMBER] = Value::Bool(true);
            intent[QUIET_MEMBER] = Value::Bool(true);
        }
    }
    (StepKind::ApplyChange, "runtime".to_owned(), intent)
}

/// The intent members the step reads. Workflow
/// #513 B1-H2: `instance_id`, whose link the checks read, and `bindings_swap`, the binding file's
/// swap put back after the configuration's. Workflow #513 B1-3b: `remove`, the instance removed.
/// Workflow #513 B1-4: `change`, its entry changed, and `quiet`, the instance held first.
#[derive(Debug, Deserialize)]
struct ApplyIntent {
    config_sha256: String,
    replaced_sha256: Option<String>,
    alias: String,
    swap: usize,
    #[serde(default)]
    instance_id: Option<String>,
    #[serde(default)]
    bindings_swap: Option<usize>,
    #[serde(default)]
    remove: bool,
    #[serde(default)]
    change: bool,
    #[serde(default)]
    quiet: bool,
}

impl ApplyIntent {
    /// Whether the operation holds the instance before its apply: a removal's, and (Workflow #513
    /// B1-4) a change's that needs it quiet.
    fn holds_target(&self) -> bool {
        self.remove || self.quiet
    }

    /// Workflow #513 B1-H2 (ruling 51): the operation's swaps: the configuration's, then the binding
    /// file's.
    fn swaps(&self) -> Vec<usize> {
        std::iter::once(self.swap)
            .chain(self.bindings_swap)
            .collect()
    }

    /// Whether the operation takes a handset's row out of the binding file, the last of its swaps: a
    /// removal's, and since 0.12.201 that of an application moved back to an emulator. One that puts a
    /// row in has that swap first.
    fn takes_row_out(&self) -> bool {
        self.bindings_swap
            .is_some_and(|bindings| bindings > self.swap)
    }

    /// Workflow #513 B1-H2 (ruling 51): the swaps in the order a refused apply puts them back, the
    /// reverse of the one they went in: the configuration's first. Hot slice 5: where a row is taken out
    /// the other way round, the binding file having gone in last: a stop between the two leaves a row of
    /// an alias no handset has, never a handset the file does not bind.
    fn put_back_order(&self) -> Vec<usize> {
        let mut swaps = self.swaps();
        if self.takes_row_out() {
            swaps.reverse();
        }
        swaps
    }
}

/// Whether a journal is a hot one: it has a step `apply_change`.
pub(crate) fn is_hot(journal: &Journal) -> bool {
    journal
        .steps
        .iter()
        .any(|step| step.kind == StepKind::ApplyChange)
}

/// Workflow #513 B1-3b: whether a journal is a removal's: its step `apply_change` says `remove`.
pub(crate) fn removes(journal: &Journal) -> bool {
    journal.steps.iter().any(|step| {
        step.kind == StepKind::ApplyChange
            && step.intent.get(REMOVE_MEMBER).and_then(Value::as_bool) == Some(true)
    })
}

/// Workflow #513 B1-4: whether a journal is a changed entry's: its step `apply_change` says
/// `change`.
fn changes(journal: &Journal) -> bool {
    journal.steps.iter().any(|step| {
        step.kind == StepKind::ApplyChange
            && step.intent.get(CHANGE_MEMBER).and_then(Value::as_bool) == Some(true)
    })
}

/// Workflow #513 B1-4: whether the operation of a journal holds the one instance its apply is of, a
/// removal's or a change's that needs it quiet ([`held_target`]), and has not handed it back by its
/// own release step (since 0.12.200: one that kept the hold for a look, [`DEVICE_TO_CHECK`], handed
/// nothing back).
pub(crate) fn holds_target(journal: &Journal) -> bool {
    held_target(journal).is_some()
        && !journal.steps.iter().any(|step| {
            step.kind == StepKind::ReleaseHold
                && step.state == StepState::Done
                && step
                    .evidence
                    .as_ref()
                    .is_none_or(|evidence| evidence.get("skipped").is_none())
        })
}

/// Whether the Runtime uses the file the step applies.
fn selected(config: &ConfigSeen, intent: &ApplyIntent) -> bool {
    config.selection.as_deref() == Some(intent.config_sha256.as_str())
}

/// Only these two selections identify the files of a move. A missing or unrelated selection
/// must never turn an unanswered apply (or a refusal of its replay) into permission to undo it.
fn device_selected(
    operation: &Operation<'_>,
    config: &ConfigSeen,
    intent: &ApplyIntent,
) -> Result<bool, Outcome> {
    if selected(config, intent) {
        return Ok(true);
    }
    if config.selection.is_some() && config.selection == intent.replaced_sha256 {
        return Ok(false);
    }
    Err(super::refusal(
        operation.journal().kind.location(),
        InstallRefusal::ConfigBaseChanged,
    )
    .path(operation.paths().config()))
}

/// A move that stopped during a put-back can have one file of each version. Check both sources
/// before moving either. For a proven new selection recover only our parts in the original order;
/// to return to the old pair reverse the swaps that began. Never overwrite another writer's file.
fn recover_device_files(
    operation: &mut Operation<'_>,
    intent: &ApplyIntent,
    new: bool,
) -> Result<(), Outcome> {
    let mut swaps = intent.put_back_order();
    if new {
        swaps.reverse();
    }
    let command = operation.journal().kind.location();
    for &swap in &swaps {
        if let Some(other) = config_swap::replaced(operation, swap)? {
            return Err(other);
        }
        let file: super::update::SwapIntent = operation.intent(swap)?;
        let (source, hash) = if new {
            (Some(file.part.as_str()), Some(file.sha256.as_str()))
        } else {
            (file.old.as_deref(), file.old_sha256.as_deref())
        };
        let paths = operation.paths();
        if !config_swap::file_is(&paths.step(&file.dst), hash)
            && hash.is_some()
            && !source.is_some_and(|source| config_swap::file_is(&paths.step(source), hash))
        {
            return Err(super::refusal(command, InstallRefusal::SwapNotReversed)
                .files(config_swap::swap_files(operation, swap)?));
        }
    }
    for swap in swaps {
        if new {
            config_swap::keep_own(operation, swap)?;
        } else if operation.journal().steps[swap - 1].state != StepState::Planned {
            put_one_back(operation, swap, None)?;
        }
        let file: super::update::SwapIntent = operation.intent(swap)?;
        let hash = if new {
            Some(file.sha256.as_str())
        } else {
            file.old_sha256.as_deref()
        };
        if !config_swap::file_is(&operation.paths().step(&file.dst), hash) {
            return Err(super::refusal(command, InstallRefusal::SwapNotReversed)
                .files(config_swap::swap_files(operation, swap)?));
        }
    }
    Ok(())
}

/// Under the writer lock, before continuing any step of an unfinished device move. With no
/// Runtime even the pause may have been lifted since the stop. Record the direction before
/// reversing the first file, so another stop never turns the put-back into a fresh apply.
pub(crate) fn resume_device(
    operation: &mut Operation<'_>,
    loaded: &Loaded,
) -> Result<Option<super::Answer>, Outcome> {
    let prior = device_request_error(operation.journal());
    resume_device_inner(operation, loaded).map_err(|cause| match prior {
        Some(original) if original != cause => cause.joined(CauseRelation::Related, original),
        _ => cause,
    })
}

fn resume_device_inner(
    operation: &mut Operation<'_>,
    loaded: &Loaded,
) -> Result<Option<super::Answer>, Outcome> {
    config_swap::fixed_bindings(operation.journal(), &loaded.state_root)?;
    let step = operation
        .journal()
        .steps
        .iter()
        .find(|step| step.kind == StepKind::ApplyChange)
        .ok_or_else(|| {
            super::journal::state_invalid(
                InstallLocation::Resume,
                operation.paths().journal(operation.id()),
                None,
            )
        })?;
    let done = step.state == StepState::Done;
    let before_apply = step.state == StepState::Planned;
    if done
        && step
            .evidence
            .as_ref()
            .is_some_and(|e| e.get(VERIFIED).is_some())
    {
        return Ok(None);
    }
    let n = step.n;
    let intent: ApplyIntent = operation.intent(n)?;
    let mut evidence = step.evidence.clone().unwrap_or_else(|| json!({}));
    let repause_refused = evidence
        .get(REPAUSE_REFUSED)
        .filter(|_| before_apply && hot_only_move(operation.journal()))
        .map(|record| serde_json::from_value::<OutcomeEnvelope>(record.clone()))
        .transpose()
        .map_err(|error| files::json_failure(&error))?
        .map(OutcomeEnvelope::into_outcome);
    let returning = repause_refused.is_some()
        || evidence
            .get(RESUMED)
            .and_then(Value::as_array)
            .is_some_and(|runs| {
                runs.iter()
                    .any(|run| run.get("runtime_running") == Some(&Value::Bool(false)))
            });
    let host = operation.host();
    let runtime = host.runtime();
    let state_root = &loaded.state_root;
    let running = runtime.status(state_root)?.is_some();
    if running {
        if !returning && pending_device_pause(operation.journal()) {
            return Err(unfinished_device_request(operation.journal()));
        }
        let config = runtime.config(state_root, &operation.paths().root)?;
        if device_selected(operation, &config, &intent)? {
            recover_device_files(operation, &intent, true)?;
            if done {
                operation.started_again(n, evidence)?;
            }
            return Ok(None);
        }
        if !returning {
            if refusal_record(&evidence).is_some() {
                return Ok(None);
            }
            // The first apply can still finish after this read. Its old selection is not a refusal.
            if hot_only_move(operation.journal()) && !before_apply {
                return Err(unfinished_device_request(operation.journal()));
            }
            if let Some(changed) = changed_since(operation, &intent)? {
                return Err(changed);
            }
            // A different installation may now be answering. Only forward progress needs
            // device support; never block verification or the return of the original files.
            require_hot_device(operation)?;
            // A completed pause is not a live lease on the instance. Before continuing even
            // the first staged file, recover a lifted hold or refuse another party's takeover.
            let paused = operation
                .journal()
                .steps
                .iter()
                .any(|step| step.kind == StepKind::Pause && step.state == StepState::Done);
            if before_apply
                && paused
                && intent.swaps().into_iter().any(|swap| {
                    matches!(
                        operation.journal().steps[swap - 1].state,
                        StepState::Planned | StepState::Started
                    )
                })
            {
                hold_target(operation, n, loaded, &intent, evidence)?;
                let now = runtime.config(state_root, &operation.paths().root)?;
                config_swap::fixed_bindings(operation.journal(), state_root)?;
                if device_selected(operation, &now, &intent)? {
                    recover_device_files(operation, &intent, true)?;
                    return Ok(None);
                }
                if let Some(changed) = changed_since(operation, &intent)? {
                    return Err(changed);
                }
                if let Some(refusal) = device_instructions(operation, loaded, &intent, &now)? {
                    return Err(refusal);
                }
            }
            return Ok(None);
        }
    } else {
        super::launch::refuse_running(
            host,
            operation.paths(),
            state_root,
            InstallLocation::Resume,
        )?;
    }
    let command = operation.journal().kind.location();
    let (mut refusal, note) = match repause_refused {
        Some(cause) => (
            super::hold::stop_failed(command, cause),
            "The replacement pause was refused. The original files are in place; no apply was sent.",
        ),
        None => (
            super::refusal(command, InstallRefusal::RuntimeNotRunning).path(state_root),
            MOVED_OFFLINE_NOTE,
        ),
    };
    if let Some(cause) = device_request_error(operation.journal()) {
        refusal = refusal.joined(CauseRelation::Related, cause);
    }
    if let Some(record) = refusal_record(&evidence) {
        let refused = serde_json::from_value::<OutcomeEnvelope>(record.clone())
            .map_err(|error| files::json_failure(&error))?
            .into_outcome();
        refusal = refusal.joined(CauseRelation::Related, refused);
    }
    if !returning {
        evidence = resumed(evidence, json!({"sent": false, "runtime_running": false}));
        operation.progress(n, evidence.clone())?;
    }
    recover_device_files(operation, &intent, false)?;
    evidence[PUT_BACK] = Value::Bool(true);
    operation.close_with_end(n, evidence);
    let mut members = Map::new();
    members.insert(
        DEVICE.to_owned(),
        json!({"alias": intent.alias, "note": note}),
    );
    if !running && !device_record(operation.journal()).is_some_and(hot_only) {
        next_form(&mut members, "up", json!(["up"]));
    }
    let (name, words) = again_words(operation.journal(), &intent);
    next_form(&mut members, name, words);
    Ok(Some(super::Answer {
        outcome: refusal,
        members,
        text: None,
    }))
}

/// An outcome as a step's evidence keeps it: its full envelope.
pub(crate) fn envelope(outcome: &Outcome) -> Result<Value, Outcome> {
    serde_json::to_value(outcome.envelope(Detail::Full))
        .map_err(|error| files::json_failure(&error))
}

/// Fix round 1 (ruling 38): `evidence` with `record` added to the runs after the first
/// (`resumed`), what the first run recorded kept as it was.
pub(crate) fn resumed(mut evidence: Value, record: Value) -> Value {
    if !evidence.is_object() {
        evidence = json!({});
    }
    if let Some(runs) = evidence.get_mut(RESUMED).and_then(Value::as_array_mut) {
        runs.push(record);
    } else {
        evidence[RESUMED] = Value::Array(vec![record]);
    }
    evidence
}

/// Fix round 1 (ruling 36): the Runtime's refusal `evidence` records, the first run's or a later
/// one's (a refused apply is never sent again, so there is at most one).
pub(crate) fn refusal_record(evidence: &Value) -> Option<&Value> {
    evidence.get(REFUSED).or_else(|| {
        evidence
            .get(RESUMED)?
            .as_array()?
            .iter()
            .rev()
            .find_map(|run| run.get(REFUSED))
    })
}

/// Fix round 1 (ruling 36): whether `evidence` says the apply took no effect: refused and never
/// taken as applied (no checks ran on it), or its swap put back. Workflow #513 hot slice 1 fix round 1:
/// or its end recorded that another hand's file is there instead (`put_back` false, [`ended_by_hand`]);
/// only an end without effect records that member.
pub(crate) fn not_applied(evidence: &Value) -> bool {
    evidence.get(PUT_BACK).is_some_and(Value::is_boolean)
        || (refusal_record(evidence).is_some() && evidence.get(VERIFIED).is_none())
}

/// Runs the step `apply_change` `n` of `operation` (module documentation). A failure here (a read
/// of the Runtime that fails, an apply with no answer, a swap that cannot be put back, the stopped
/// rule) is the caller's `install_operation_interrupted`, the step left as it is. Workflow #513
/// B1-3b: `notes` take the failure of a removal's hand-back, as the hold's notes do.
pub(crate) fn apply_step(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let intent: ApplyIntent = operation.intent(n)?;
    let state_root = loaded.state_root.as_path();
    let step = &operation.journal().steps[n - 1];
    let first = step.state != StepState::Started;
    let moving = moves_device(operation.journal());
    if first && !moving {
        if intent.change {
            let root = &operation.paths().root;
            let config = operation.host().runtime().config(state_root, root)?;
            record_instructions(operation, &config)?;
        }
        // From here on the apply counts as sent.
        operation.start(n)?;
        return send(operation, n, loaded, &intent, None, notes);
    }
    // A device move checks the actual selection even before the first send: a Runtime might
    // already have started on the candidate. Keep the first run's record on every later run.
    let evidence = step.evidence.clone().unwrap_or_else(|| json!({}));
    if let Some(record) = refusal_record(&evidence) {
        // A recorded refusal is never sent again. A prior unanswered request may have succeeded:
        // `refused_apply` resolves the selection before touching either file.
        let refused = serde_json::from_value::<OutcomeEnvelope>(record.clone())
            .map_err(|error| files::json_failure(&error))?
            .into_outcome();
        return refused_apply(
            operation, n, loaded, &intent, evidence, refused, true, notes,
        );
    }
    let host = operation.host();
    let runtime = host.runtime();
    if runtime.status(state_root)?.is_none() {
        if moving {
            // It went away during the operation. The next resume checks the stopped rule before
            // putting anything back; this is never the unchecked success of an addition.
            return Err(super::refusal(
                operation.journal().kind.location(),
                InstallRefusal::RuntimeNotRunning,
            )
            .path(state_root));
        }
        // Ruling 35: no Runtime answers: its next start reads the new file, whose entry starts
        // paused. Nothing is checked; the answer says so and how to go on (`finished`). Workflow
        // #513 B1-3b (ruling 94): a removal's alike: its next start holds no such instance.
        super::launch::refuse_running(
            host,
            operation.paths(),
            state_root,
            InstallLocation::Resume,
        )?;
        let evidence = resumed(evidence, json!({"sent": false, "runtime_running": false}));
        // Workflow #513 hot slice 1 fix round 1: that holds only while the live files are the
        // operation's own: what another hand put there since is what the next start reads.
        return match changed_since(operation, &intent)? {
            Some(changed) => {
                ended_by_hand(operation, n, state_root, &intent, evidence, changed, notes)
            }
            None => Ok(StepEnd::Done(Some(evidence))),
        };
    }
    let config = runtime.config(state_root, &operation.paths().root)?;
    let in_use = if moving {
        device_selected(operation, &config, &intent)?
    } else {
        selected(&config, &intent)
    };
    if in_use {
        let evidence = resumed(evidence, json!({"sent": false}));
        return verify(operation, n, state_root, &intent, evidence);
    }
    if hot_only_move(operation.journal()) && (!first || pending_device_pause(operation.journal())) {
        return Err(unfinished_device_request(operation.journal()));
    }
    if intent.change && !moving {
        record_instructions(operation, &config)?;
    }
    // Workflow #513 B1-3b (ruling 94): the old file in use: a removal's target is held again
    // first when nothing holds it any more, recorded before the apply is sent again.
    let evidence = match hold_target(operation, n, loaded, &intent, evidence) {
        Err(refusal) if moving && in_the_way(&refusal).is_some() => {
            return Ok(device_wait(operation, refusal));
        }
        result => result?,
    };
    if moving {
        // The drain can outlive a change of instructions or even the original apply. Only
        // this post-drain snapshot can authorize the send and serve as its comparison point.
        let now = runtime.config(state_root, &operation.paths().root)?;
        config_swap::fixed_bindings(operation.journal(), state_root)?;
        if device_selected(operation, &now, &intent)? {
            return verify(
                operation,
                n,
                state_root,
                &intent,
                resumed(evidence, json!({"sent": false})),
            );
        }
        if (!first || evidence.get(RESUMED).is_some())
            && let Some(changed) = changed_since(operation, &intent)?
        {
            return Err(changed);
        }
        if let Some(refusal) = device_instructions(operation, loaded, &intent, &now)? {
            return Ok(device_wait(operation, refusal));
        }
        record_instructions(operation, &now)?;
        // A refusal here is still before the first send. Do not mark it started and
        // thereby change the undo boundary for a request never issued.
        check_device_hold(operation, loaded)?;
        if let Some(bindings) = intent.bindings_swap
            && let Some(file) = config_swap::not_in_place(operation, bindings)?
        {
            return Err(super::refusal(
                operation.journal().kind.location(),
                InstallRefusal::BindingsChanged,
            )
            .path(file));
        }
        require_hot_device(operation)?;
    }
    if first {
        operation.start(n)?;
    }
    let earlier = (!first || evidence.get(RESUMED).is_some()).then_some(evidence);
    send(operation, n, loaded, &intent, earlier, notes)
}

/// An instruction set after the pause is still the person's to clear. Reuse the restart check
/// on the exact current rows before sending, including the discovery-only instruction it cannot see.
fn device_instructions(
    operation: &Operation<'_>,
    loaded: &Loaded,
    intent: &ApplyIntent,
    config: &ConfigSeen,
) -> Result<Option<Outcome>, Outcome> {
    if device_record(operation.journal())
        .and_then(|record| record.get("to"))
        .and_then(Value::as_str)
        == Some(HANDSET_KIND)
        && let Some(id) = intent.instance_id.as_deref()
        && let Some(key) = super::instance_device::conflicting_instruction(id, &config.instructions)
    {
        return Ok(Some(
            super::refusal(
                operation.journal().kind.location(),
                InstallRefusal::InstanceInstructionConflict,
            )
            .alias(intent.alias.clone())
            .config_key(key),
        ));
    }
    if config.instruction_rows.is_empty() {
        return Ok(None);
    }
    // At a stop between swaps one input may be live and the other still staged. Check
    // the candidate versions, not a mixture assembled from whichever paths happen to exist.
    let candidate = |n| -> Result<std::path::PathBuf, Outcome> {
        let file: super::update::SwapIntent = operation.intent(n)?;
        let paths = operation.paths();
        let live = paths.step(&file.dst);
        let part = paths.step(&file.part);
        let digest = Some(file.sha256.as_str());
        if config_swap::file_is(&live, digest) {
            return Ok(live);
        }
        if matches!(
            operation.journal().steps[n - 1].state,
            StepState::Planned | StepState::Started
        ) && config_swap::file_is(&part, digest)
        {
            return Ok(part);
        }
        let changed = if n == intent.swap {
            InstallRefusal::ConfigBaseChanged
        } else {
            InstallRefusal::BindingsChanged
        };
        Err(super::refusal(operation.journal().kind.location(), changed).path(live))
    };
    let file = candidate(intent.swap)?;
    let bindings = intent.bindings_swap.map(candidate).transpose()?;
    config_swap::check_instructions(
        operation,
        loaded,
        &config.instruction_rows,
        &file,
        bindings.as_deref(),
    )
}

/// A refusal before a replay says nothing about the first attempt. Keep both files and the
/// pause, and name this operation, never another move.
fn device_wait(operation: &Operation<'_>, refusal: Outcome) -> StepEnd {
    let members = device_wait_members(operation, &refusal);
    StepEnd::Stays(refusal, members)
}

pub(crate) fn device_wait_members(
    operation: &Operation<'_>,
    refusal: &Outcome,
) -> Map<String, Value> {
    let mut members = Map::new();
    let resume = json!(["op", "resume", operation.id()]);
    if !waits_for(&mut members, refusal, Some((RESUME, resume.clone()))) {
        next_form(&mut members, RESUME, resume);
    }
    members
}

/// Workflow #513 hot slice 1 fix round 1: whether the live files are still the ones the operation
/// swapped in. Before completing a device move only completed swaps count. `None` while they are; else the
/// refusal the operation ends with, naming the first file another hand changed since: the
/// configuration (`config_base_changed`), else an Android handset's binding file
/// (`bindings_changed`), whichever version is there now.
fn changed_since(
    operation: &Operation<'_>,
    intent: &ApplyIntent,
) -> Result<Option<Outcome>, Outcome> {
    let command = operation.journal().kind.location();
    for swap in intent.swaps() {
        if moves_device(operation.journal())
            && matches!(
                operation.journal().steps[swap - 1].state,
                StepState::Planned | StepState::Started
            )
        {
            continue;
        }
        if let Some(file) = config_swap::not_in_place(operation, swap)? {
            let changed = if swap == intent.swap {
                InstallRefusal::ConfigBaseChanged
            } else {
                InstallRefusal::BindingsChanged
            };
            return Ok(Some(super::refusal(command, changed).path(file)));
        }
    }
    Ok(None)
}

/// Workflow #513 hot slice 1 fix round 1 (`contracts/install-cli.md`, "The base, looked at again"): the
/// end of an operation whose apply got no answer, found by `op resume` with no Runtime running and
/// another hand's file in place of one it swapped in (`changed`, [`changed_since`]): the next start
/// reads that hand's, so nothing of the change is in place and it is refused, never done. Its files
/// end as a refused apply's do ([`files_back`]), and so does its hold ([`end_hold`]): a pause its
/// operation set on its instance waits for the next start, which restores it: the answer says so (`hold`
/// kept) and `next` names the start, then its `release-hold`.
fn ended_by_hand(
    operation: &mut Operation<'_>,
    n: usize,
    state_root: &Path,
    intent: &ApplyIntent,
    mut evidence: Value,
    changed: Outcome,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let back = files_back(operation, intent, None)?;
    let members = end_hold(operation, state_root, intent, &back, notes, true)?;
    evidence[PUT_BACK] = Value::Bool(back.replaced.is_empty());
    if back.by_hand {
        evidence[BY_HAND] = Value::Bool(true);
    }
    if !back.replaced.is_empty() {
        return end_replaced(operation, n, intent, evidence, changed, None, back, members);
    }
    operation.close_with_end(n, evidence);
    Ok(StepEnd::Ends(changed, members))
}

/// Workflow #513 hot slice 1 fix round 1: what became of the files of an apply that took no effect
/// ([`files_back`]).
struct FilesBack {
    /// `swap_not_reversed` of each file another hand replaced since its swap, left as it is
    /// (`config_swap::replaced`).
    replaced: Vec<Outcome>,
    /// Whether another hand had put one of them back already ([`BY_HAND`]).
    by_hand: bool,
    /// Hot slice 5 fix round 1: of a handset's two files, one of which another hand replaced: how the
    /// two stand now, and what each has of the instance ([`fitted`]).
    stands: Option<(Stands, PairSaid)>,
}

impl FilesBack {
    /// Since 0.12.201: whether the configuration in place is certain to name the device `instance device`
    /// was to change (`takes_row_out`, a handset it moved to an emulator): every file put back, or another
    /// hand's that has a handset of the alias exactly where the one from before had. Another hand's
    /// configuration of an operation without a binding file is compared with nothing, so it is not.
    fn names_the_device_before(&self, takes_row_out: bool) -> bool {
        match &self.stands {
            Some((_, said)) => said.config == Some(takes_row_out),
            None => self.replaced.is_empty(),
        }
    }
}

/// Workflow #513 B1-3b (the coordinator's ruling 91): the end of the hold of an operation whose apply took
/// no effect, its files left as `back` says: the pause of its reason it set on its target, by its hold's
/// pause step or (ruling 103) by a resumed run ([`hold_target`]), as the module's journals record them
/// (`super::deploy::owned_hold`, which reads both), handed back; `super::deploy::hand_back_own_at` lifts
/// such a pause only while it shows that reason, so another party's pause of the target is left as it is.
/// The answer's members it gives: `hold`, and `next` naming the way out of a hold no Runtime took back
/// and, with `runtime_down`, the start. Since
/// 0.12.201 `instance device`'s pause goes back only while the configuration in place names the device
/// from before ([`FilesBack::names_the_device_before`]): any other is what the Runtime's next start
/// reads, and that pause is all that keeps the application from running on its new device then, so it
/// stays and the answer says so ([`held_on`]).
fn end_hold(
    operation: &Operation<'_>,
    state_root: &Path,
    intent: &ApplyIntent,
    back: &FilesBack,
    notes: &mut Vec<Outcome>,
    runtime_down: bool,
) -> Result<Map<String, Value>, Outcome> {
    if moves_device(operation.journal()) && !back.names_the_device_before(intent.takes_row_out()) {
        return Ok(held_on(operation, runtime_down));
    }
    super::deploy::hand_back_own_at(operation, state_root, notes, runtime_down)
}

/// Since 0.12.201: the members of the answer of an `instance device` whose pause stays with a refused
/// apply ([`end_hold`]): the hold kept, when the pause is this command's kind, and the note of
/// [`DEVICE`]. No form of `next` resumes the instance: a person looks at the file first.
fn held_on(operation: &Operation<'_>, runtime_down: bool) -> Map<String, Value> {
    let journal = operation.journal();
    let mut members = super::deploy::hold_kept(operation.paths(), None, runtime_down);
    keep_hold(journal, &mut members);
    let alias = device_record(journal).and_then(|record| record.get("alias"));
    members.insert(
        DEVICE.to_owned(),
        json!({"alias": alias, "note": HELD_ON_NOTE}),
    );
    members
}

/// Workflow #513 hot slice 5 fix round 1 (`contracts/install-cli.md`, "The applications of one phone"):
/// how the configuration and the private binding file stand once an apply took no effect and another
/// hand's file is left in place of one of them, judged by what the two files have of the instance,
/// whoever wrote them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stands {
    /// Neither file has the change: as far as the instance goes, both are as before the command.
    Before,
    /// Both files have it, though the Runtime runs without it: its next start takes them.
    Changed,
    /// The configuration has no such handset, and the binding file a row of it, the only one of its
    /// phone, which a start only notes.
    RowLeft,
    /// The two do not agree, or one of them cannot be read: only a person can say which is right.
    Apart,
}

const BEFORE_NOTE: &str = "another hand replaced one of the two files meanwhile; the other one was put \
                           back to go with it, so neither has this change";
const CHANGED_NOTE: &str = "another hand replaced one of the two files meanwhile, with one that has this \
                            change already; the other one was left to go with it. So both files have the \
                            change, though the Runtime refused it: it runs as before until its next \
                            start, which takes it. There is nothing to run again and nothing to undo";
const ROW_LEFT_NOTE: &str = "another hand replaced the binding file meanwhile, which keeps a row of this \
                             application the configuration has no handset for: the only one of its \
                             phone, so a start notes it and binds nothing by it";

impl Stands {
    /// What `said` means of an operation that takes its handset out (`remove`) or puts it in.
    fn of(said: PairSaid, remove: bool) -> Self {
        match said.agreed() {
            Some(has) if has != remove => Self::Changed,
            Some(_) => Self::Before,
            None if said.row_left() => Self::RowLeft,
            None => Self::Apart,
        }
    }
}

/// The files of an apply that took no effect put back, each recorded undone (rulings 37, 51 and 62):
/// the configuration's first, then an Android handset's binding file, hot slice 5: a removal's in its
/// own order ([`ApplyIntent::put_back_order`]). A swap recorded undone by an earlier run is not put back
/// again. One that cannot be put back is the caller's failure, caused by `refused` too, the Runtime's
/// refusal, when there is one. A file another hand replaced since its swap is left as it is; hot slice 5
/// fix round 1: of a handset's two files, the other one is then put where it goes with that file
/// ([`fitted`]).
fn files_back(
    operation: &mut Operation<'_>,
    intent: &ApplyIntent,
    refused: Option<&Outcome>,
) -> Result<FilesBack, Outcome> {
    let swaps = intent.put_back_order();
    let mut replaced = Vec::new();
    for &swap in &swaps {
        if let Some(found) = config_swap::replaced(operation, swap)? {
            replaced.push((swap, found));
        }
    }
    let mut stands = None;
    if replaced.is_empty() {
        for &swap in &swaps {
            put_one_back(operation, swap, refused)?;
        }
    } else if let Some(bindings) = intent.bindings_swap {
        let own = swaps
            .iter()
            .copied()
            .find(|swap| !replaced.iter().any(|(other, _)| other == swap));
        stands = Some(fitted(operation, intent, bindings, own, refused)?);
    }
    let by_hand = swaps
        .iter()
        .any(|&swap| config_swap::put_back_by_hand(operation.journal(), swap));
    Ok(FilesBack {
        replaced: replaced.into_iter().map(|(_, found)| found).collect(),
        by_hand,
        stands,
    })
}

/// The file of the swap step `swap` of `operation` put back and recorded undone ([`files_back`]);
/// nothing when an earlier run did.
fn put_one_back(
    operation: &mut Operation<'_>,
    swap: usize,
    refused: Option<&Outcome>,
) -> Result<(), Outcome> {
    let undone = operation
        .journal()
        .steps
        .get(swap.saturating_sub(1))
        .is_some_and(|step| step.state == StepState::Undone);
    if undone {
        return Ok(());
    }
    // Workflow #513 hot slice 1: another hand put the file from before back already: that is the
    // put-back.
    let by_hand = config_swap::back_already(operation, swap)?;
    if !by_hand {
        config_swap::put_back(operation, swap).map_err(|failure| match refused {
            Some(refused) => failure.joined(CauseRelation::CausedBy, refused.clone()),
            None => failure,
        })?;
    }
    operation.undone(swap, Some(config_swap::put_back_record(by_hand)))?;
    operation.host().after_undone(operation.id(), swap)
}

/// Workflow #513 hot slice 5 fix round 1: the two files of a handset's operation, one or both replaced by
/// another hand since their swaps (`own`: the step of the one still the operation's, if any). That hand's
/// file is never touched, and what it has of the instance says which version of the other goes with it:
/// the one swapped in, which stays or is swapped in again (`config_swap::keep_own`), or the one from
/// before, put back. One that cannot be read says nothing, and nothing is moved. An addition whose row
/// is the only one of its phone has its configuration put back as before (ruling 62), the row then being
/// one a start only notes. How the two stand is then read from the files themselves.
fn fitted(
    operation: &mut Operation<'_>,
    intent: &ApplyIntent,
    bindings: usize,
    own: Option<usize>,
    refused: Option<&Outcome>,
) -> Result<(Stands, PairSaid), Outcome> {
    let said = PairSaid::live(operation, intent.swap, bindings, &intent.alias)?;
    if let Some(own) = own {
        let configuration = own == intent.swap;
        let has = if configuration {
            said.bound()
        } else {
            said.config
        };
        let takes_out = intent.takes_row_out();
        let row_alone = configuration && !takes_out && said.row == Some(AliasRow::Alone);
        match has {
            Some(has) if has != takes_out && !row_alone => {
                config_swap::keep_own(operation, own)?;
            }
            Some(_) => put_one_back(operation, own, refused)?,
            None => {}
        }
    }
    let said = PairSaid::live(operation, intent.swap, bindings, &intent.alias)?;
    Ok((Stands::of(said, intent.takes_row_out()), said))
}

/// Rulings 37 and 62: the end of an apply that took no effect with a file another hand replaced left in
/// place: `refusal` naming each such file as a related link and, of a handset's operation, both its
/// files as they are now (`files`), nothing of the operation unfinished and no restart after it. Hot
/// slice 5 fix round 1: `members` say how the two files stand ([`PAIR`]), and `next` names only what
/// leaves them agreeing: of files without the change the command again, of a row left alone the undo,
/// which then moves nothing; of files that have the change nothing: there an undo would take the two
/// apart. Two files that do not agree keep the operation unfinished (`config_swap::stays_apart`).
/// `refused` is the Runtime's refusal, none when none answered; one because the phone is not free says
/// who has it all the same ([`waits_for`]).
#[allow(clippy::too_many_arguments)]
fn end_replaced(
    operation: &mut Operation<'_>,
    n: usize,
    intent: &ApplyIntent,
    mut evidence: Value,
    refusal: Outcome,
    refused: Option<&Outcome>,
    back: FilesBack,
    mut members: Map<String, Value>,
) -> Result<StepEnd, Outcome> {
    let refusal = back.replaced.into_iter().fold(refusal, |refusal, found| {
        refusal.joined(CauseRelation::Related, found)
    });
    let Some((stands, said)) = back.stands else {
        evidence[PUT_BACK] = Value::Bool(false);
        operation.close_with_end(n, evidence);
        return Ok(StepEnd::Ends(refusal, members));
    };
    let mut files = Vec::new();
    for swap in intent.swaps() {
        files.extend(config_swap::swap_files(operation, swap)?);
    }
    let refusal = refusal.files(files);
    let note = match stands {
        Stands::Before => BEFORE_NOTE,
        Stands::Changed => CHANGED_NOTE,
        Stands::RowLeft => ROW_LEFT_NOTE,
        Stands::Apart => {
            // Not an end: neither `put_back` is recorded, so that nothing takes the apply for settled
            // but by its refusal.
            if let Some(record) = evidence.as_object_mut() {
                record.remove(PUT_BACK);
                record.remove(BY_HAND);
            }
            operation.progress(n, evidence)?;
            return Ok(config_swap::stays_apart(
                operation,
                refusal,
                members,
                &intent.alias,
                said,
            ));
        }
    };
    let pair = said.value(&intent.alias, note);
    evidence[PUT_BACK] = Value::Bool(false);
    evidence[PAIR] = pair.clone();
    members.insert(PAIR.to_owned(), pair);
    if let Some(refused) = refused {
        // The row left alone is an addition's file without the change; of a removal it is one with it.
        let row_put_in = stands == Stands::RowLeft && !intent.takes_row_out();
        let without = stands == Stands::Before || row_put_in;
        let again = without.then(|| again_words(operation.journal(), intent));
        if row_put_in {
            next_form(
                &mut members,
                "undo",
                undo_words(operation.paths(), operation.id()),
            );
        } else if let Some((name, words)) = again.clone() {
            next_form(&mut members, name, words);
        }
        if problem(refused) == Some(NOT_QUIET_PROBLEM) {
            waits_for(&mut members, refused, again);
        }
    }
    operation.close_with_end(n, evidence);
    Ok(StepEnd::Ends(refusal, members))
}

/// Workflow #513 B1-4 fix round 1: the instructions the Runtime that answered `config` holds recorded
/// as S0's before the apply of a changed entry is sent, as the close of the restart path records them
/// before it asks the Runtime to stop.
fn record_instructions(operation: &mut Operation<'_>, config: &ConfigSeen) -> Result<(), Outcome> {
    operation.record_s0_instructions(super::hold::instructions_value(&config.instructions))
}

/// A move shares its pause reason with other moves. Only the pause this operation observed
/// taking, in the same owner epoch and revision, can be handed back automatically.
pub(crate) fn owns_device_pause(journal: &Journal, seen: &RuntimeSeen, alias: &str) -> bool {
    let evidence = journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::Pause)
        .and_then(|step| step.evidence.as_ref());
    let latest = evidence.and_then(|e| e.get(REPAUSED)).or(evidence);
    super::hold::OwnPauses::of(latest).is_some_and(|own| {
        (!hot_only_move(journal) || own.from_receipt) && own.matches(seen, alias)
    })
}

/// A previously held instance may stay under the pause it had at S0. A new holder, an
/// incomplete drain or ambiguous occupancy is never permission to advance a swap.
fn device_quiet(
    journal: &Journal,
    seen: &RuntimeSeen,
    alias: &str,
    may_pause: bool,
) -> Result<(), Outcome> {
    let command = journal.kind.location();
    if let Some(refusal) = super::hold::held_until_deadline(
        seen,
        [alias],
        &super::instance_device::pause_reason()?,
        command,
    ) {
        return Err(refusal);
    }
    let busy = || {
        super::refusal(command, InstallRefusal::InstancesNotIdle).aliases(vec![alias.to_owned()])
    };
    let instance = seen.instance(alias).ok_or_else(busy)?;
    // Status counts queued requests without their kinds. A startup package or ladder can
    // wait behind this very pause. The Runtime checks each kind under its queue-order lock.
    if instance.lease_active || instance.device_withheld {
        return Err(busy());
    }
    let Some(pause) = &instance.pause else {
        return if may_pause { Ok(()) } else { Err(busy()) };
    };
    if !pause.released {
        return Err(busy());
    }
    if !known_device_pause(journal, seen, alias) {
        return Err(super::hold::not_owned(
            command,
            &pause.reason,
            vec![alias.to_owned()],
        ));
    }
    Ok(())
}

/// The exact S0 pause may be kept, but only a receipt of this operation can justify release.
fn known_device_pause(journal: &Journal, seen: &RuntimeSeen, alias: &str) -> bool {
    let Some(pause) = seen
        .instance(alias)
        .and_then(|instance| instance.pause.as_ref())
    else {
        return false;
    };
    let known = journal
        .s0
        .as_ref()
        .filter(|s0| s0.epoch.as_deref() == Some(seen.owner_epoch.as_str()))
        .and_then(|s0| s0.pauses.as_ref()?.get("instances")?.as_array())
        .is_some_and(|rows| {
            rows.iter().any(|row| {
                row["alias"] == alias
                    && row["reason"] == pause.reason.as_str()
                    && row["revision"].as_u64() == Some(pause.revision)
            })
        });
    known || owns_device_pause(journal, seen, alias)
}

/// Recheck immediately before each file exchange and the send. No pause is acquired here.
pub(crate) fn check_device_hold(operation: &Operation<'_>, loaded: &Loaded) -> Result<(), Outcome> {
    let journal = operation.journal();
    if !moves_device(journal) {
        return Ok(());
    }
    let alias = held_target(journal).ok_or_else(|| {
        super::journal::state_invalid(
            journal.kind.location(),
            operation.paths().journal(operation.id()),
            None,
        )
    })?;
    let seen = operation
        .host()
        .runtime()
        .status(&loaded.state_root)?
        .ok_or_else(|| {
            super::refusal(journal.kind.location(), InstallRefusal::RuntimeNotRunning)
                .path(&loaded.state_root)
        })?;
    device_quiet(journal, &seen, &alias, false)?;
    config_swap::fixed_bindings(journal, &loaded.state_root)
}

/// Workflow #513 B1-3b (the coordinator's ruling 94): before `op resume` sends a removal's apply
/// again, its target must still be held: one the running Runtime shows registered and unpaused
/// (its pause lifted since) is paused again with the removal's reason and drained as the hold's
/// pause step drains it, before anything is sent; one held by any pause (this operation's, or
/// another party's, which is left as it is) or not registered (the apply answers) is not. Ruling
/// 103: the run's record (`repaused`) is written into the step's evidence before the pause is
/// asked, so that `release-hold` of the reason knows the pause whatever follows
/// ([`repaused_target`]); its drain is added once the pause is answered. `evidence` with that
/// record, as it is when nothing is paused and for an addition. A pause that fails is the caller's
/// failure, the step left `started`. Workflow #513 B1-4: a change's that needs its instance quiet
/// alike, with the reason of the operation's hold.
fn hold_target(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    intent: &ApplyIntent,
    evidence: Value,
) -> Result<Value, Outcome> {
    if !intent.holds_target() {
        return Ok(evidence);
    }
    let runtime = operation.host().runtime();
    let state_root = loaded.state_root.as_path();
    let Some(seen) = runtime.status(state_root)? else {
        if moves_device(operation.journal()) {
            return Err(super::refusal(
                operation.journal().kind.location(),
                InstallRefusal::RuntimeNotRunning,
            )
            .path(state_root));
        }
        return Ok(evidence);
    };
    let moving = moves_device(operation.journal());
    if moving {
        device_quiet(operation.journal(), &seen, &intent.alias, true)?;
    }
    let unpaused = seen
        .instance(&intent.alias)
        .is_some_and(|instance| instance.pause.is_none());
    if !unpaused {
        return Ok(evidence);
    }
    let once = hot_only_move(operation.journal());
    if once && repaused_target(operation.journal()).is_some() {
        return Err(unfinished_device_request(operation.journal()));
    }
    let reason = match super::deploy::hold_of(operation.journal()) {
        Some(reason) if intent.quiet => reason,
        _ => super::instance_remove::pause_reason()?,
    };
    let mut evidence = resumed(evidence, json!({REPAUSED: true}));
    operation.progress(n, evidence.clone())?;
    let receipt = match runtime.pause_receipt(
        state_root,
        &intent.alias,
        &reason,
        loaded.settings.stop_drain_timeout_ms,
    ) {
        Ok(receipt) => receipt,
        Err(PauseFailed::Failed(cause)) if once => {
            // No apply was sent. Only a confirmed failure permits the exact return on resume.
            evidence["sent"] = Value::Bool(false);
            evidence[REPAUSE_REFUSED] = envelope(&cause)?;
            operation.progress(n, evidence)?;
            return Err(cause);
        }
        Err(error) if once => return Err(record_device_error(operation, n, error.into_outcome())),
        Err(error) => return Err(error.into_outcome()),
    };
    let drained = receipt.drained;
    let mut checked = None;
    if moving {
        if once
            && let Some(run) = evidence[RESUMED]
                .as_array_mut()
                .and_then(|runs| runs.last_mut())
        {
            run["answered"] =
                json!({"owner_epoch": receipt.owner_epoch, "revision": receipt.revision});
            operation.progress(n, evidence.clone())?;
        }
        // Keep the proof on the pause step: undo may reverse the apply step before it
        // reaches this pause. An unanswered pause request by itself proves no ownership.
        let journal = operation.journal();
        let after = runtime.status(state_root).and_then(|status| {
            status.ok_or_else(|| {
                super::refusal(journal.kind.location(), InstallRefusal::RuntimeNotRunning)
                    .path(state_root)
            })
        });
        let after = match after {
            Ok(after) => after,
            Err(cause) if once => return Err(record_device_error(operation, n, cause)),
            Err(cause) => return Err(cause),
        };
        let own = if once {
            super::hold::OwnPauses::answered(&intent.alias, &reason, &receipt)
        } else {
            super::hold::OwnPauses::seen(&after, &reason, std::slice::from_ref(&intent.alias))
        };
        if seen.owner_epoch != after.owner_epoch
            || (once && !own.matches(&after, &intent.alias))
            || !after
                .instance(&intent.alias)
                .and_then(|instance| instance.pause.as_ref())
                .is_some_and(|pause| {
                    pause.reason == reason && pause.expires_at_unix_ms.is_none() && pause.released
                })
        {
            let cause = super::refusal(journal.kind.location(), InstallRefusal::RuntimeStopFailed)
                .alias(intent.alias.clone());
            return Err(if once {
                record_device_error(operation, n, cause)
            } else {
                cause
            });
        }
        let step = journal
            .steps
            .iter()
            .find(|step| step.kind == StepKind::Pause)
            .ok_or_else(|| {
                super::journal::state_invalid(
                    journal.kind.location(),
                    operation.paths().journal(operation.id()),
                    None,
                )
            })?;
        let mut pause_record = step.evidence.clone().unwrap_or_else(|| json!({}));
        let pause_n = step.n;
        pause_record[REPAUSED] = json!({});
        pause_record[REPAUSED][super::hold::OWN_PAUSES] = own.value();
        operation.progress(pause_n, pause_record)?;
        if once {
            // Persist the matching receipt before checking transient occupancy. A busy
            // device does not turn an answered pause into an unanswered request.
            checked = Some(after);
        } else {
            device_quiet(operation.journal(), &after, &intent.alias, false)?;
        }
    }
    if let Some(run) = evidence
        .get_mut(RESUMED)
        .and_then(Value::as_array_mut)
        .and_then(|runs| runs.last_mut())
    {
        run["drained"] = json!(drained);
    }
    operation.progress(n, evidence.clone())?;
    if let Some(after) = checked {
        device_quiet(operation.journal(), &after, &intent.alias, false)?;
    }
    Ok(evidence)
}

/// The apply of `intent` sent by the step `n`: by its first run (`earlier` none: its record is the
/// evidence), or by a later one (`earlier` what the runs before recorded: its record is added to
/// it). An answered change is recorded and checked ([`verify`]); a refusal is recorded before
/// anything else (ruling 36), then ended ([`refused_apply`]); no answer that settles it is the
/// caller's failure, the step left `started`. Since 0.12.200 the apply of a changed emulator asks for
/// both emulators too, of a Runtime that declares [`DEVICE_REVISION`], and since 0.12.201 that of an
/// application moved to another device for both devices.
fn send(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    intent: &ApplyIntent,
    earlier: Option<Value>,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let state_root = loaded.state_root.as_path();
    let resuming = earlier.is_some();
    let record = |answer: Value| match &earlier {
        None => answer,
        Some(evidence) => resumed(evidence.clone(), answer),
    };
    let runtime = operation.host().runtime();
    let journal = operation.journal();
    // The hot-only request was checked before marking it sent. Never downgrade it to a
    // different request if the manifest changes between that check and this send.
    let asks_for_the_device = device_record(journal).is_some_and(hot_only)
        || ((emulator_record(journal).is_some() || moves_device(journal))
            && declares(operation.paths(), DEVICE_REVISION));
    let answered = if asks_for_the_device {
        runtime.apply_instance_change_with_device(state_root, &intent.config_sha256)
    } else {
        runtime.apply_instance_change(state_root, &intent.config_sha256, None, false)
    };
    match answered {
        Ok(change) => {
            let evidence = record(json!({"sent": true, "change": change}));
            operation.progress(n, evidence.clone())?;
            verify(operation, n, state_root, intent, evidence)
        }
        Err(ChangeFailed::Refused(refused)) => {
            let refusal = envelope(&refused)?;
            let evidence = record(json!({"sent": true, "refused": refusal}));
            operation.progress(n, evidence.clone())?;
            refused_apply(
                operation, n, loaded, intent, evidence, refused, resuming, notes,
            )
        }
        // Ruling 28; ruling 38: an apply's dropped connection settles nothing either.
        Err(ChangeFailed::Unsupported(cause) | ChangeFailed::Unknown(cause)) => {
            if hot_only_move(operation.journal()) {
                return Err(record_device_error(operation, n, cause));
            }
            Err(cause)
        }
    }
}

/// Ruling 30: one read of the Runtime's status and one of its configuration facts after the
/// change, three checks; the step done with `evidence` and what they read, or the operation ended
/// `post_check_failed` naming the checks that failed. A read that fails leaves the step for `op
/// resume`. Workflow #513 B1-3b (ruling 93): a removal's three: the alias not registered, no pause
/// row of it (none in the status, none among the fact snapshot's pauses, `pause_row`), the new file
/// in use; the pause is not handed back after them (its row went with the instance). Workflow #513
/// B1-4: a changed entry's three: the instance still registered, the new file in use, and (since fix
/// round 1) the instance's instructions recorded before the apply still in effect as they were, what
/// the comparison read in `instructions` of the step's record and, when it failed, of the answer;
/// one with nothing recorded fails. A pause it is held with is the release step's, and kept, the
/// answer naming its release, when a check failed. Since 0.12.201 an application moved to another
/// device has a fourth, `pauses`: a pause without a deadline, this operation's or the one it found, holds the
/// instance ([`say_moved`] says which, and how to go on, when a check failed too).
fn verify(
    operation: &mut Operation<'_>,
    n: usize,
    state_root: &Path,
    intent: &ApplyIntent,
    mut evidence: Value,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let runtime = operation.host().runtime();
    let seen = runtime.status(state_root)?.ok_or_else(|| {
        super::refusal(command, InstallRefusal::RuntimeNotRunning).path(state_root)
    })?;
    let config = runtime.config(state_root, &operation.paths().root)?;
    let moving = moves_device(operation.journal());
    if moving {
        config_swap::fixed_bindings(operation.journal(), state_root)?;
        if !selected(&config, intent) {
            return Err(super::refusal(command, InstallRefusal::ConfigBaseChanged)
                .path(operation.paths().config()));
        }
        if let Some(changed) = changed_since(operation, intent)? {
            return Err(changed);
        }
    }
    let instance = seen.instance(&intent.alias);
    let held = instance.and_then(|instance| instance.pause.as_ref());
    let pause = held.map(|pause| pause.reason.as_str().to_owned());
    // Fix round 1 (ruling 102): `None` when the held pauses' fact does not read, which fails the
    // removal's check `pauses` as unread.
    let pause_row = config
        .paused
        .as_ref()
        .map(|paused| paused.contains(&intent.alias));
    // Workflow #513 B1-4 fix round 1: the instructions the change must keep, fix round 2: those of
    // the changed instance.
    let instructions = if intent.change {
        let s0 = operation.journal().s0.as_ref();
        super::postcheck::instructions_after_apply(
            s0.and_then(|s0| s0.instructions.as_ref()),
            &config.instructions,
            intent.instance_id.as_deref(),
        )
    } else {
        None
    };
    // Each check names its own fault: the pause is judged of a registered instance alone.
    let checks = if intent.remove {
        vec![
            (BINDINGS, instance.is_none()),
            (PAUSES, pause.is_none() && pause_row == Some(false)),
            (CONFIG, selected(&config, intent)),
        ]
    } else if intent.change {
        let mut checks = vec![
            (BINDINGS, instance.is_some()),
            (CONFIG, selected(&config, intent)),
            (
                INSTRUCTIONS,
                instructions.as_ref().is_some_and(|row| !row.fails_class()),
            ),
        ];
        if moving {
            checks.push((
                PAUSES,
                instance.is_none() || held.is_some_and(|pause| pause.expires_at_unix_ms.is_none()),
            ));
        }
        checks
    } else {
        vec![
            (BINDINGS, instance.is_some()),
            (
                PAUSES,
                instance.is_none() || pause.as_deref() == Some(INSTANCE_ADDED_PAUSE_REASON),
            ),
            (CONFIG, selected(&config, intent)),
        ]
    };
    let failed = checks
        .iter()
        .filter(|(_, passed)| !passed)
        .map(|(name, _)| *name)
        .collect::<Vec<_>>();
    evidence[VERIFIED] = json!({
        "registered": instance.is_some(),
        "pause": pause,
        "selection": config.selection,
        "failed": failed,
    });
    if moving && let Some(due) = held.and_then(|pause| pause.expires_at_unix_ms) {
        evidence[VERIFIED]["due_at_unix_ms"] = json!(due);
    }
    if hot_only_move(operation.journal())
        && held.is_some()
        && !known_device_pause(operation.journal(), &seen, &intent.alias)
    {
        evidence[VERIFIED]["other_pause"] = Value::Bool(true);
    }
    if intent.remove {
        evidence[VERIFIED][PAUSE_ROW] = json!(pause_row);
        if pause_row.is_none() {
            evidence[VERIFIED][PAUSE_ROWS_UNREAD] = Value::Bool(true);
        }
    }
    // Workflow #513 B1-H2 (ruling 61): a handset's link as the same snapshot shows it, no check of
    // its own; an instance with none (an emulator) records none.
    if let Some(link) = intent
        .instance_id
        .as_deref()
        .and_then(|id| config.links.get(id))
    {
        evidence[VERIFIED][LINK] = json!(link);
    }
    let instructions = instructions.map(|row| row.values);
    if let Some(compared) = &instructions {
        evidence[VERIFIED][INSTRUCTIONS] = compared.clone();
    }
    if failed.is_empty() {
        return Ok(StepEnd::Done(Some(evidence)));
    }
    operation.close_with_end(n, evidence);
    let refusal = super::refusal(command, InstallRefusal::PostCheckFailed)
        .alias(intent.alias.clone())
        .count(failed.len());
    // Workflow #513 B1-4 fix round 1: the hold of a changed entry's operation stays, as after a
    // restart whose checks failed, and the answer says so and how to release it.
    let mut members = if moves_device(operation.journal()) {
        let mut members = Map::new();
        say_moved(operation.journal(), &mut members);
        members
    } else if intent.change && intent.quiet {
        let reason = super::deploy::hold_of(operation.journal());
        super::deploy::hold_kept(operation.paths(), reason.as_ref(), false)
    } else {
        Map::new()
    };
    if failed.contains(&INSTRUCTIONS)
        && let Some(compared) = instructions
    {
        // Workflow #513 hot slice 1: and how to have an instruction again, for who still wants it; fix
        // round 1: beside `next`, never in it: it is no step of this change.
        if !moving && let Some(mut revert) = set_again(&compared) {
            revert.insert("note".to_owned(), json!(OPTIONAL_REVERT_NOTE));
            members.insert(OPTIONAL_REVERT.to_owned(), Value::Object(revert));
        }
        members.insert(INSTRUCTIONS.to_owned(), compared);
    }
    members.insert("failed_checks".to_owned(), json!(failed));
    Ok(StepEnd::Ends(refusal, members))
}

/// Workflow #513 hot slice 1 (`contracts/install-cli.md`, "Replacing the configuration without a
/// restart"): `config set` of every instruction the applied file dropped or superseded, as the check
/// `compared` them (its `dropped` keys, each with the value its `expected` row recorded): one command,
/// as the core row's words (`<key>=<json>`). The file's own value of such a key is in use until then,
/// so it is for who still wants the instruction ([`OPTIONAL_REVERT`]). `None` when none was dropped.
/// Hot slice 4 fix round 1: the instance's two backends in a command of their own
/// ([`CONFIG_SET_BACKENDS`]), since the Runtime refuses them beside any other key
/// (`backend_switch_not_alone`); each command is there only when it has a key.
fn set_again(compared: &Value) -> Option<Map<String, Value>> {
    let dropped = compared.get("dropped")?.as_array()?;
    let (backends, others): (Vec<_>, Vec<_>) = compared
        .get("expected")?
        .as_array()?
        .iter()
        .filter(|row| {
            row.get("config_key")
                .is_some_and(|key| dropped.contains(key))
        })
        .filter_map(|row| {
            Some((
                row.get("config_key")?.as_str()?,
                row.get("value_json")?.as_str()?,
            ))
        })
        .partition(|(key, _)| {
            key.rsplit_once('.')
                .is_some_and(|(_, member)| BACKEND_MEMBERS.contains(&member))
        });
    let commands = [(CONFIG_SET, others), (CONFIG_SET_BACKENDS, backends)]
        .into_iter()
        .filter(|(_, changes)| !changes.is_empty())
        .map(|(name, changes)| {
            let words = ["config".to_owned(), "set".to_owned()]
                .into_iter()
                .chain(
                    changes
                        .into_iter()
                        .map(|(key, value)| format!("{key}={value}")),
                )
                .collect::<Vec<_>>();
            (name.to_owned(), json!(words))
        })
        .collect::<Map<_, _>>();
    (!commands.is_empty()).then_some(commands)
}

/// Workflow #513 hot slice 4 (`contracts/install-cli.md`, "Replacing the configuration without a
/// restart"): what the release of a change that names other backends for `alias` says of them, the
/// answer's [`BACKENDS`]: `{alias, members, opened, cause?, note?, change_back?}`. `opened` is
/// [`backends_opened`] of the self-check the resume's reconnect answered: `true` when it passed; `false`
/// when it did not, whose code is `failed`; `null` when it says nothing of them: the device could not be
/// prepared for another reason (`cause`: an emulator that does not run, for one), or no resume of the
/// operation's own ran one (another party's pause stays).
pub(crate) struct BackendsSaid {
    pub(crate) alias: String,
    pub(crate) value: Value,
    pub(crate) failed: Option<Outcome>,
}

impl BackendsSaid {
    /// What `released` says of the backends the `config_replace` `journal` changed; `None` for an
    /// operation that changed none without a restart (fix round 1: one whose apply took no effect, or
    /// that was undone, among them).
    pub(crate) fn of(journal: &Journal, released: &OwnRelease) -> Option<Self> {
        let record = journal
            .inputs
            .get(config_swap::CHANGED_INPUT)
            .filter(|_| took_effect(journal))?;
        let alias = record.get("alias")?.as_str()?.to_owned();
        let changed = record.get("changed_members")?.as_array()?;
        let members = BACKEND_MEMBERS
            .into_iter()
            .filter(|member| changed.iter().any(|name| name.as_str() == Some(*member)))
            .collect::<Vec<_>>();
        if members.is_empty() {
            return None;
        }
        let check = released.selfchecks.get(&alias);
        let opened = check.and_then(backends_opened);
        let cause = check.and_then(failure_of);
        let mut value = json!({"alias": alias, "members": members, "opened": opened});
        if let Some(cause) = &cause {
            value["cause"] = json!(cause);
        }
        if opened != Some(true) {
            value["note"] = json!(BACKENDS_NOTE);
            if let Some(words) = restore_words(journal) {
                value["change_back"] = words;
            }
        }
        Some(Self {
            failed: cause
                .filter(|_| opened == Some(false))
                .map(|cause| Outcome::relayed(&cause)),
            alias,
            value,
        })
    }
}

/// Hot slice 4 fix round 1: whether the apply of the change `journal` records is in effect: its step
/// `apply_change` begun, not ended without effect ([`not_applied`]), and the operation not undone.
fn took_effect(journal: &Journal) -> bool {
    journal.undo.is_none()
        && journal.steps.iter().any(|step| {
            step.kind == StepKind::ApplyChange
                && matches!(step.state, StepState::Started | StepState::Done)
                && !step.evidence.as_ref().is_some_and(not_applied)
        })
}

/// Since 0.12.200: the journal's record of a change that says which emulator the entry is
/// ([`EMULATOR_MEMBERS`]); `None` for any other operation.
fn emulator_record(journal: &Journal) -> Option<&Value> {
    journal
        .inputs
        .get(config_swap::CHANGED_INPUT)
        .filter(|record| {
            record
                .get("changed_members")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|member| EMULATOR_MEMBERS.contains(&member))
        })
}

/// What the step `apply_change` of `journal` recorded.
fn apply_evidence(journal: &Journal) -> Option<&Value> {
    journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::ApplyChange)?
        .evidence
        .as_ref()
}

/// Both devices as the newest run of an apply that was answered with them recorded them in `evidence`.
fn answered_device(evidence: &Value) -> Option<&Value> {
    let runs = evidence.get(RESUMED).and_then(Value::as_array);
    runs.into_iter()
        .flatten()
        .rev()
        .chain(std::iter::once(evidence))
        .find_map(|run| run.get("change")?.get(DEVICE))
}

/// Whether both devices have one name, as the Runtime answered it.
fn same_name(answered: Option<&Value>) -> Option<bool> {
    answered?.get(SAME_NAME)?.as_bool()
}

/// The answer's member [`DEVICE`] of the instance `record` names, with each device the Runtime answered.
fn both_sides(record: &Value, answered: Option<&Value>) -> Value {
    let mut value = json!({"alias": record.get("alias")});
    for side in ["from", "to"] {
        if let Some(device) = answered.and_then(|device| device.get(side)) {
            value[side] = device.clone();
        }
    }
    value
}

/// Since 0.12.201: the journal's record of an `instance device` applied without a restart
/// (`super::instance_device::Changed::moved_value`); `None` for any other operation, that command's on
/// its restart path among them.
fn device_record(journal: &Journal) -> Option<&Value> {
    journal
        .inputs
        .get(config_swap::DEVICE_INPUT)
        .filter(|_| is_hot(journal))
}

fn hot_only(record: &Value) -> bool {
    record.get(HOT_ONLY) == Some(&Value::Bool(true))
}

pub(crate) fn hot_only_move(journal: &Journal) -> bool {
    device_record(journal).is_some_and(hot_only)
}

/// A process can stop after the send and before its receipt was written. The first pause
/// uses its own started step; a replacement pause is recorded before sending even while
/// apply_change is still planned. Neither a later status nor an empty queue settles it.
fn pending_device_pause(journal: &Journal) -> bool {
    hot_only_move(journal)
        && !journal.finished()
        && journal.steps.iter().any(|step| match step.kind {
            StepKind::Pause => {
                step.state == StepState::Started
                    && step
                        .intent
                        .get("instances")
                        .and_then(Value::as_array)
                        .is_none_or(|aliases| !aliases.is_empty())
                    && super::hold::OwnPauses::of(step.evidence.as_ref())
                        .is_none_or(|own| !own.from_receipt)
            }
            StepKind::ApplyChange => step
                .evidence
                .as_ref()
                .filter(|evidence| evidence.get(REPAUSE_REFUSED).is_none())
                .and_then(|evidence| evidence.get(RESUMED))
                .and_then(Value::as_array)
                .is_some_and(|runs| {
                    runs.iter().any(|run| {
                        run.get(REPAUSED) == Some(&Value::Bool(true))
                            && run.get("drained").is_none()
                    })
                }),
            _ => false,
        })
}

/// Preserve the first failure on its own step, including across an explicit resume.
pub(crate) fn record_device_error(
    operation: &mut Operation<'_>,
    n: usize,
    cause: Outcome,
) -> Outcome {
    let mut evidence = operation.journal().steps[n - 1]
        .evidence
        .clone()
        .unwrap_or_else(|| json!({}));
    let written = envelope(&cause).and_then(|record| {
        evidence[UNCONFIRMED] = record;
        operation.progress(n, evidence)
    });
    match written {
        Ok(()) => cause,
        Err(error) => error.joined(CauseRelation::Related, cause),
    }
}

fn device_request_error(journal: &Journal) -> Option<Outcome> {
    if !hot_only_move(journal) {
        return None;
    }
    let record = journal
        .steps
        .iter()
        .find_map(|step| step.evidence.as_ref()?.get(UNCONFIRMED))?;
    Some(
        match serde_json::from_value::<OutcomeEnvelope>(record.clone()) {
            Ok(answer) => answer.into_outcome(),
            Err(error) => files::json_failure(&error),
        },
    )
}

pub(crate) fn unfinished_device_request(journal: &Journal) -> Outcome {
    device_request_error(journal).unwrap_or_else(|| {
        super::refusal(journal.kind.location(), InstallRefusal::OperationUnfinished)
            .install_operation_id(journal.operation_id.clone())
    })
}

fn require_hot_device(operation: &Operation<'_>) -> Result<(), Outcome> {
    let journal = operation.journal();
    if device_record(journal).is_some_and(hot_only) && !declares(operation.paths(), DEVICE_REVISION)
    {
        return Err(
            super::refusal(journal.kind.location(), InstallRefusal::InterfaceEdge).count(1_u32),
        );
    }
    Ok(())
}

/// Since 0.12.201: whether a journal is an `instance device`'s applied without a restart.
pub(crate) fn moves_device(journal: &Journal) -> bool {
    device_record(journal).is_some()
}

/// Since 0.12.201: the reason of the pause the instance of `journal`, an `instance device`'s without a
/// restart, is held by: the one the checks after its apply saw (`None`: they saw none); before them the
/// one the operation found there, or its own, set then or by `op resume` since.
fn moved_pause<'a>(journal: &'a Journal, record: &Value) -> Option<&'a str> {
    if let Some(verified) = apply_evidence(journal).and_then(|evidence| evidence.get(VERIFIED)) {
        return verified.get("pause").and_then(Value::as_str);
    }
    let alias = record.get("alias").and_then(Value::as_str)?;
    let found = journal
        .inputs
        .get("known_pauses")
        .and_then(|known| known.get(alias))
        .filter(|_| repaused_target(journal).is_none());
    found.or_else(|| journal.inputs.get("hold"))?.as_str()
}

/// Since 0.12.201: `members` with the hold an `instance device` without a restart keeps, when what holds
/// its instance is `instance.device_changed`, this command's or an earlier one's that a person has not
/// ended; whether it is. Another party's pause is not said to be the command's.
fn keep_hold(journal: &Journal, members: &mut Map<String, Value>) -> bool {
    if apply_evidence(journal)
        .and_then(|evidence| evidence.get(VERIFIED))
        .is_some_and(|verified| {
            verified.get("due_at_unix_ms").is_some() || verified.get("other_pause").is_some()
        })
    {
        return false;
    }
    let reason = super::deploy::hold_of(journal);
    let held = device_record(journal).and_then(|record| moved_pause(journal, record));
    let Some(reason) = reason.filter(|reason| held == Some(reason.as_str())) else {
        return false;
    };
    let report = HoldReport {
        reason: &reason,
        kept: true,
        release: None,
    };
    members.insert("hold".to_owned(), report.value());
    true
}

/// Since 0.12.201: `next` of `members` naming the resume of the instance `alias`: the pause of a changed
/// device is ended by a person's resume of that instance, as an added one's is, never by a
/// `release-hold`, which would hand back every instance that waits under the same reason.
fn name_resume(alias: Option<&Value>, members: &mut Map<String, Value>) {
    next_form(members, RESUME, json!([[RESUME, alias]]));
}

/// Since 0.12.201: `members`, whose hold could not be handed back, with the way out of the pause of an
/// `instance device` without a restart in place of a `release-hold` ([`name_resume`]); any other
/// operation's as they are.
pub(crate) fn resume_for_release(journal: &Journal, members: &mut Map<String, Value>) {
    let Some(record) = device_record(journal) else {
        return;
    };
    if let Some(Value::Object(next)) = members.get_mut("next") {
        next.remove("release_hold");
    }
    name_resume(record.get("alias"), members);
}

/// Since 0.12.201 (`contracts/install-cli.md`, "Between an emulator and a handset without a restart"):
/// what the end of the `instance device` `journal` without a restart, its change in place, says in the
/// answer's `members`: [`DEVICE`], both devices as the Runtime answered them, a note and the way back;
/// the hold it keeps, or the pause it found, and in `next` the resume a person ends it with, or the pause
/// again when nothing holds the instance; and the members of the entry left as they were
/// ([`KEPT_MEMBERS`]). `same_name` is said of two emulators alone: no name of a
/// handset is known. Nothing for any other operation.
pub(crate) fn say_moved(journal: &Journal, members: &mut Map<String, Value>) {
    let Some(record) = device_record(journal) else {
        return;
    };
    let alias = record.get("alias");
    let evidence = apply_evidence(journal);
    let answered = evidence.and_then(answered_device);
    let Some(verified) = evidence.and_then(|evidence| evidence.get(VERIFIED)) else {
        return;
    };
    let mut said = both_sides(record, answered);
    let of_emulators =
        |member: &str| record.get(member).and_then(Value::as_str) == Some(EMULATOR_KIND);
    if of_emulators("from") && of_emulators("to") {
        said[SAME_NAME] = json!(same_name(answered));
    }
    let registered = verified.get("registered").and_then(Value::as_bool);
    let own = keep_hold(journal, members);
    let note = if registered != Some(true) {
        None
    } else if own {
        Some(MOVED_NOTE)
    } else if let Some(reason) = moved_pause(journal, record) {
        said["pause_reason"] = json!(reason);
        if let Some(due) = verified.get("due_at_unix_ms") {
            said["due_at_unix_ms"] = due.clone();
            Some(MOVED_DEADLINE_NOTE)
        } else {
            Some(MOVED_THEIRS_NOTE)
        }
    } else {
        let words = json!(["pause", alias, "--reason", DEVICE_CHANGED_PAUSE_REASON]);
        next_form(members, PAUSE_CHANGED, words);
        Some(MOVED_UNPAUSED_NOTE)
    };
    if own {
        name_resume(alias, members);
    }
    if let Some(note) = note {
        said["note"] = if of_emulators("from")
            && !of_emulators("to")
            && said["from"]["running"].as_bool() == Some(true)
        {
            json!(format!("{note}. {LEFT_RUNNING_NOTE}"))
        } else {
            json!(note)
        };
    }
    if let Some(words) = device_back(journal, record) {
        said["change_back"] = words;
    } else if hot_only(record) && note.is_some() && verified.get("due_at_unix_ms").is_none() {
        said["note"] = json!(
            "Check the device and the application's pause before resuming. Restoring the entire configuration could restart the Runtime."
        );
    }
    members.insert(DEVICE.to_owned(), said);
    if let Some(kept) = record.get(KEPT_MEMBERS) {
        members.insert(KEPT_MEMBERS.to_owned(), kept_answer(kept));
    }
}

/// Since 0.12.201: the way back from the change of the `instance device` `journal` records in `record`:
/// to the emulator the instance was on its restore form; to a handset the command and the alias alone,
/// since no journal keeps a device key; between two of one kind `config restore` of the file replaced,
/// whose binding file did not change. Never suggest that restart-capable command for a hot-only move.
fn device_back(journal: &Journal, record: &Value) -> Option<Value> {
    let kind = |member: &str| record.get(member).and_then(Value::as_str);
    let alias = record.get("alias")?;
    let words = match (kind("from")?, kind("to")?) {
        (EMULATOR_KIND, HANDSET_KIND) => vec![
            json!("instance"),
            json!("device"),
            alias.clone(),
            json!("--restore"),
        ],
        (HANDSET_KIND, EMULATOR_KIND) => vec![json!("instance"), json!("device"), alias.clone()],
        _ if hot_only(record) => return None,
        _ => return restore_words(journal),
    };
    Some(device_command(record, words))
}

fn device_command(record: &Value, mut words: Vec<Value>) -> Value {
    if hot_only(record) {
        words.push(json!("--hot-only"));
    }
    Value::Array(words)
}

/// Since 0.12.201: `instance device` that made the change `record` records again, as the rescue row's
/// words: the restore form, or an emulator by its index and backends; of a handset the command and the
/// alias alone, as [`device_back`] names one.
fn device_again(record: &Value) -> Value {
    let mut words = vec![
        json!("instance"),
        json!("device"),
        record.get("alias").cloned().unwrap_or(Value::Null),
    ];
    if record.get("restored_from").is_some() {
        words.push(json!("--restore"));
    } else if record.get(DEVICE_MEMBER).is_none() {
        push_flags(
            &mut words,
            record,
            &[
                ("--mumu-index", "instance_index"),
                ("--touch-backend", "touch_backend"),
                ("--capture-backend", "capture_backend"),
                ("--application-id", "application_id"),
            ],
        );
    }
    device_command(record, words)
}

/// Since 0.12.201: the ways on of an `instance device` refused with `refusal` that its command
/// answers later, in the answer's `members`: who has the instance and until when ([`waits_for`]), and
/// for a fence the way out of one no self-check ends ([`WAY_OUT`]); a refusal that names nobody, and one
/// only a restart answers (found by `op resume`), the command again alone. Whether there is such a way.
pub(crate) fn device_way_on(
    members: &mut Map<String, Value>,
    refusal: &Outcome,
    record: &Value,
) -> bool {
    let again = device_again(record);
    if !hot_only(record) && fenced(refusal) {
        members.insert(
            WAY_OUT.to_owned(),
            json!({"steps": [["restart"], again], "note": DEVICE_WAY_OUT_NOTE}),
        );
    }
    if waits_for(members, refusal, Some((INSTANCE_DEVICE, again.clone()))) {
        return true;
    }
    let later = matches!(
        problem(refusal),
        Some(NOT_QUIET_PROBLEM | APPLY_RESTART_PROBLEM)
    );
    if later {
        next_form(members, INSTANCE_DEVICE, again);
    }
    later
}

/// Since 0.12.200 (`contracts/install-cli.md`, "Replacing the configuration without a restart"): what
/// the Runtime answered of the emulator a changed entry was on and the one it is on now, the answer's
/// [`DEVICE`]: `{alias, from?, to?, same_name, note?, change_back?}`. `same_name` as the Runtime
/// answered it, `null` when its answer never came or named no device.
pub(crate) struct DeviceSaid {
    value: Value,
    change_back: Option<Value>,
    /// Whether the operation keeps the pause it set, for a person to look: unless the two are known to
    /// have one name.
    pub(crate) kept: bool,
    /// Whether a running Runtime was checked on the change; `false` when `op resume` found none, whose
    /// next start takes the file.
    pub(crate) checked: bool,
}

impl DeviceSaid {
    /// Of the `config_replace` `journal`, whose apply step is done with the change in place; `None` for
    /// any other operation.
    pub(crate) fn of(journal: &Journal) -> Option<Self> {
        let record = emulator_record(journal).filter(|_| took_effect(journal))?;
        let evidence = apply_evidence(journal)?;
        let answered = answered_device(evidence);
        let same_name = same_name(answered);
        let mut value = both_sides(record, answered);
        value[SAME_NAME] = json!(same_name);
        Some(Self {
            value,
            change_back: restore_words(journal),
            kept: same_name != Some(true),
            checked: evidence.get(VERIFIED).is_some(),
        })
    }

    /// The answer's member, whose hold `hold_kept` says the operation kept: where a person is to look,
    /// a note and the way back too.
    pub(crate) fn answer(&self, hold_kept: bool) -> Value {
        let mut value = self.value.clone();
        if self.kept {
            value["note"] = json!(if !self.checked && value.get("to").is_none() {
                DEVICE_UNREAD_NOTE
            } else if hold_kept {
                DEVICE_NOTE
            } else {
                DEVICE_THEIRS_NOTE
            });
            if let Some(words) = &self.change_back {
                value["change_back"] = words.clone();
            }
        }
        value
    }
}

/// What a code of the Runtime host says that this module reads ([`host_said`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostSaid {
    /// A reconnect's self-check ended for a reason that says nothing of the backends.
    NotOpenedYet,
    /// The instance is fenced.
    Fenced,
}

/// Hot slice 4 fix round 1: the codes of the Runtime host, and of the device behind it, this module
/// tells apart; this crate depends on neither, so this one function spells them. The reasons a
/// self-check says nothing of the backends, each looked up where the Runtime ends one so: the emulator
/// does not run, or runs and its device is not recognized, and nothing was opened; another writer has
/// the phone's one input seat; the phone is asleep. Every other failure of a reconnect counts as
/// backends that did not open ([`backends_opened`]).
fn host_said(spelling: &str) -> Option<HostSaid> {
    match spelling {
        "instance_not_running"
        | "emulator_device_unrecognized"
        | "device_in_use"
        | "device_asleep" => Some(HostSaid::NotOpenedYet),
        "instance_resources_fenced" => Some(HostSaid::Fenced),
        _ => None,
    }
}

/// Hot slice 4 fix round 1 (the coordinator's ruling: what is not known to be another reason is a
/// failure): whether a reconnect whose self-check is `check` opened its backends. `None` when it says
/// nothing of them: for the reasons [`host_said`] lists, and when no reconnect ran (a resume that
/// deferred it, whose check names no failure and saw nothing of either side). `Some(false)` for every
/// other check that did not pass, a first frame that came and failed its check, which names no code,
/// among them.
fn backends_opened(check: &SchedulingResumeSelfCheck) -> Option<bool> {
    let capture = &check.capture;
    let touch = &check.touch;
    match check.failure_code.as_deref() {
        Some(spelling) => (host_said(spelling) != Some(HostSaid::NotOpenedYet)).then_some(false),
        None if capture.ok && touch.ok => Some(true),
        None => {
            (capture.ok || touch.ok || capture.capture_backend.is_some() || touch.backend.is_some())
                .then_some(false)
        }
    }
}

/// Hot slice 4 fix round 1: the code of what `check` failed at: its own, or, for backends that did not
/// open whose check names none, the failed side's check, as the Runtime's `device.self_check` names it.
/// `None` for one that passed or never ran.
pub(super) fn failure_of(check: &SchedulingResumeSelfCheck) -> Option<String> {
    check.failure_code.clone().or_else(|| {
        let failure = if check.capture.ok {
            DeviceSelfCheckFailure::InputCheckFailed
        } else {
            DeviceSelfCheckFailure::CaptureCheckFailed
        };
        (backends_opened(check) == Some(false)).then(|| failure.as_str().to_owned())
    })
}

/// Hot slice 4 fix round 1: the instances of `released` whose reconnect's self-check failed, in alias
/// order: `{alias, cause}` each, `cause` its code. `None` when none did.
pub(crate) fn selfchecks_failed(released: &OwnRelease) -> Option<Value> {
    let failed = released
        .selfchecks
        .iter()
        .filter_map(|(alias, check)| Some(json!({"alias": alias, "cause": failure_of(check)?})))
        .collect::<Vec<_>>();
    (!failed.is_empty()).then_some(Value::Array(failed))
}

/// Hot slice 4 fix round 1: whether `outcome`, or a cause below it, says that the instance is fenced.
fn fenced(outcome: &Outcome) -> bool {
    host_said(outcome.code().as_str()) == Some(HostSaid::Fenced)
        || outcome.causes().iter().any(|link| fenced(link.outcome()))
}

/// `config restore` of the file the `config_replace` `journal` replaced.
fn restore_words(journal: &Journal) -> Option<Value> {
    let backup = journal.inputs.get(config_swap::BACKUP_INPUT)?.as_str()?;
    Some(json!(["config", "restore", backup]))
}

/// Workflow #513 hot slice 4: what the release step of `journal` recorded of the backends its change
/// named (`release`, that step's evidence) as the answer's member [`BACKENDS`]; ones that do not open
/// have their way back in `next` too, being what is left to do. Nothing for any other operation.
pub(crate) fn say_backends(
    journal: &Journal,
    release: Option<&Value>,
    members: &mut Map<String, Value>,
) {
    let Some(said) = release.and_then(|release| release.get(BACKENDS)) else {
        return;
    };
    members.insert(BACKENDS.to_owned(), said.clone());
    if said.get("opened").and_then(Value::as_bool) == Some(false)
        && let Some(words) = restore_words(journal)
    {
        next_form(members, CONFIG_RESTORE, words);
    }
}

/// Rulings 28, 35, 36 and 37: the apply refused (`refused`, which `evidence` records on disk
/// already), so the Runtime wrote nothing. The Runtime answering with the new file in use is the
/// change applied ([`verify`]); with none answering, the stopped rule first (`resuming`: as `op
/// resume`). A configuration file another hand replaced since the swap is left as it is
/// (`config_swap::replaced`); otherwise the swap is put back and recorded undone. Either way the
/// operation ends `config_refused_by_target` caused by the refusal; found by `op resume` with the
/// problem the restart path answers and the file put back, its `next` names `instance add` again.
/// Workflow #513 B1-H2 (the coordinator's rulings of 12-05, 51): an Android handset's two swaps,
/// the configuration's first, then the binding file's ([`ApplyIntent::swaps`]); a swap recorded
/// undone (by an earlier run stopped between the two) is not put back again. Fix round 1 (ruling
/// 62): a file another hand replaced is left as it is, the operation ending refused with nothing
/// unfinished and no restart, each such file named, the refusal's `files` listing both files as they
/// are now. Hot slice 5 fix round 1: where the other file goes is judged by what that hand's file has of
/// the instance ([`fitted`]), and two files that do not agree keep the operation unfinished
/// ([`end_replaced`]). Each swap put back and recorded undone lets the host stop there
/// (`Host::after_undone`, a test's crash). Workflow #513 B1-3b (the coordinator's ruling 91): a
/// removal's file put back (or left as another hand replaced it), the pause its operation set on
/// the target is handed back, and that alone ([`end_hold`]: another party's pause stays); its
/// answer carries the hand-back (`hold`) and, for a problem of [`RESTART_PROBLEMS`] with the file
/// put back, `next` names `config replace` of the candidate, which is its part again. Workflow #513
/// B1-4: a changed entry's the same where its operation held the instance; found by `op resume` with
/// the problem the restart path answers, its `next` names `config replace` of the file again.
#[allow(clippy::too_many_arguments)]
fn refused_apply(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    intent: &ApplyIntent,
    mut evidence: Value,
    refused: Outcome,
    resuming: bool,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let state_root = loaded.state_root.as_path();
    let command = operation.journal().kind.location();
    let host = operation.host();
    let runtime = host.runtime();
    match runtime.status(state_root)? {
        Some(_) => {
            let config = runtime.config(state_root, &operation.paths().root)?;
            let in_use = if moves_device(operation.journal()) {
                device_selected(operation, &config, intent)?
            } else {
                selected(&config, intent)
            };
            if in_use {
                return verify(operation, n, state_root, intent, evidence);
            }
        }
        None => {
            if moves_device(operation.journal()) {
                // The refusal could be of a replay. Settle it under the stopped rule on resume.
                return Err(super::refusal(command, InstallRefusal::RuntimeNotRunning)
                    .path(state_root)
                    .joined(CauseRelation::Related, refused));
            }
            let location = if resuming {
                InstallLocation::Resume
            } else {
                command
            };
            super::launch::refuse_running(host, operation.paths(), state_root, location)?;
        }
    }
    config_swap::fixed_bindings(operation.journal(), state_root)?;
    let refusal = super::refusal(command, InstallRefusal::ConfigRefusedByTarget)
        .path(operation.paths().config())
        .joined(CauseRelation::CausedBy, refused.clone());
    let back = files_back(operation, intent, Some(&refused))?;
    // Workflow #513 B1-3b (ruling 91): then a removal's own pause handed back (Workflow #513 B1-4:
    // and a change's), where the files left allow it.
    let mut members = if intent.holds_target() {
        end_hold(operation, state_root, intent, &back, notes, false)?
    } else {
        Map::new()
    };
    if !back.replaced.is_empty() {
        let refused = Some(&refused);
        return end_replaced(
            operation, n, intent, evidence, refusal, refused, back, members,
        );
    }
    let by_hand = back.by_hand;
    evidence[PUT_BACK] = Value::Bool(true);
    // Workflow #513 hot slice 1: the operation's own version went with the file the other hand
    // replaced, so no restart follows with it ([`restarts`]): the answer names the command again, as
    // `op resume`'s does.
    if by_hand {
        evidence[BY_HAND] = Value::Bool(true);
    }
    let again = resuming || by_hand;
    operation.close_with_end(n, evidence);
    // Since 0.12.201: `instance device`'s own ways on; none where its command goes on to the restart path
    // in the same call ([`restarts`]).
    if let Some(record) = device_record(operation.journal()) {
        if again || problem(&refused) != Some(APPLY_RESTART_PROBLEM) {
            device_way_on(&mut members, &refused, record);
        }
        return Ok(StepEnd::Ends(refusal, members));
    }
    if again
        && problem(&refused) == Some(APPLY_RESTART_PROBLEM)
        && let Some(record) = operation.journal().inputs.get(config_swap::ADDED_INPUT)
    {
        next_form(&mut members, INSTANCE_ADD, add_again(record));
    }
    if again
        && intent.change
        && problem(&refused) == Some(APPLY_RESTART_PROBLEM)
        && let Some(file) = replaced_with(operation.journal())
    {
        next_form(&mut members, CONFIG_REPLACE, file);
    }
    // Workflow #513 B1-4 fix round 1: refused because the instance's realtime takeover judges by what
    // the change is of: the way on from it.
    if intent.change
        && let Some(file) = replaced_with(operation.journal())
    {
        way_on(&mut members, &refused, file);
    }
    // Hot slice 4 fix round 1: refused for a fence that no change of backends goes past, which backends
    // that do not open never end either: the way out of both.
    if intent.change
        && fenced(&refused)
        && let Some(file) = replaced_with(operation.journal())
    {
        members.insert(
            WAY_OUT.to_owned(),
            json!({"steps": [["down"], file, ["up"]], "note": WAY_OUT_NOTE}),
        );
    }
    // Workflow #513 B1-3b (rulings 88 and 101): a removal the Runtime takes only with a restart names
    // `config replace` of the candidate (the file the operation staged, its part again) while the
    // live file is still the one the candidate was composed from; else it ends
    // `config_base_changed` (the Runtime's refusal a related link) and names no way out.
    if intent.remove && problem(&refused).is_some_and(|value| RESTART_PROBLEMS.contains(&value)) {
        if let Some(moved) = config_swap::base_moved(operation) {
            return Ok(StepEnd::Ends(
                moved.joined(CauseRelation::Related, refused),
                members,
            ));
        }
        // Workflow #513 hot slice 1: put back by another hand, the candidate is gone: the removal
        // again composes another and names it.
        if by_hand {
            let (name, words) = remove_again(&intent.alias);
            next_form(&mut members, name, words);
        } else if let Some(file) = replaced_with(operation.journal()) {
            next_form(&mut members, CONFIG_REPLACE, file);
        }
    }
    // Workflow #513 hot slice 5: not free now, which no restart is the answer to: who has the instance,
    // or its phone, and until when.
    if !intent.change && problem(&refused) == Some(NOT_QUIET_PROBLEM) {
        let again = again_words(operation.journal(), intent);
        waits_for(&mut members, &refused, Some(again));
    }
    Ok(StepEnd::Ends(refusal, members))
}

/// Workflow #513 hot slice 5: the command of an addition's or a removal's `journal` again, as a `next`
/// form's name and its words. Since 0.12.201: or of an `instance device` without a restart.
fn again_words(journal: &Journal, intent: &ApplyIntent) -> (&'static str, Value) {
    if let Some(record) = device_record(journal) {
        return (INSTANCE_DEVICE, device_again(record));
    }
    match journal.inputs.get(config_swap::ADDED_INPUT) {
        Some(record) => (INSTANCE_ADD, add_again(record)),
        None => remove_again(&intent.alias),
    }
}

/// Workflow #513 hot slice 5: `instance remove` of `alias` again, as [`again_words`] gives it.
pub(crate) fn remove_again(alias: &str) -> (&'static str, Value) {
    (INSTANCE_REMOVE, json!(["instance", "remove", alias]))
}

/// Workflow #513 hot slice 5: what `outcome`, or a cause below it, says stands in a change's way for a
/// while: the Runtime's refusal of an apply its instance, or its phone, is not free for
/// ([`NOT_QUIET_PROBLEM`]), or a pause with a deadline the operation's hold does not take
/// (`scheduling_pause_held_until_deadline`).
fn in_the_way(outcome: &Outcome) -> Option<&Outcome> {
    let refused = outcome.value(CHANGE_PROBLEM).and_then(Value::as_str) == Some(NOT_QUIET_PROBLEM);
    if refused || outcome.is(SharedCode::SchedulingPauseHeldUntilDeadline) {
        return Some(outcome);
    }
    outcome
        .causes()
        .iter()
        .find_map(|link| in_the_way(link.outcome()))
}

/// Workflow #513 hot slice 5 (since 0.12.198; `contracts/install-cli.md`, "The applications of one
/// phone"): what an addition or a removal refused with `refusal` waits for, as the member
/// [`WAITING_FOR`] of the answer's `members`: `aliases`, the applications that have the phone (the
/// instance's own when the Runtime names no other), and of a hold its `hold_reason` and its deadline
/// `due_at_unix_ms`, each as the refusal names it, with a `note` in words. `next` names the ways on that
/// are the caller's: the hand-back of a takeover, by its id (never of `takeover.running_out`, which
/// nobody holds any more), the self-check that ends a fence, and `again`, the command, for once the
/// phone is free. Whether the refusal names anyone; nothing is said otherwise. Fix round 1: with no
/// `again`, both files have the change already ([`Stands::Changed`]): who has the phone is said for the
/// restart that takes them, and `next` names nothing.
pub(crate) fn waits_for(
    members: &mut Map<String, Value>,
    refusal: &Outcome,
    again: Option<(&'static str, Value)>,
) -> bool {
    let Some(refused) = in_the_way(refusal) else {
        return false;
    };
    let text = |key: &str| refused.value(key).and_then(Value::as_str);
    let named = |outcome: &Outcome| {
        outcome
            .value("aliases")
            .and_then(Value::as_array)
            .filter(|aliases| !aliases.is_empty())
            .cloned()
    };
    // The hold's own refusal names every instance held so, its causes one each.
    let aliases = named(refused)
        .or_else(|| {
            named(refusal).filter(|_| refused.is(SharedCode::SchedulingPauseHeldUntilDeadline))
        })
        .unwrap_or_else(|| {
            text("alias")
                .map(|alias| json!(alias))
                .into_iter()
                .collect()
        });
    let Some(first) = aliases.first().cloned() else {
        return false;
    };
    let hold = text("hold_reason").or_else(|| text("pause_reason"));
    let mut waiting = Map::new();
    waiting.insert("aliases".to_owned(), Value::Array(aliases));
    let note = match hold {
        _ if again.is_none() => CHANGED_WAIT_NOTE,
        _ if matches!(again, Some((RESUME, _))) => RESUME_WAIT_NOTE,
        Some(TAKEOVER_RUNNING_OUT_PAUSE_REASON) => RUNNING_OUT_NOTE,
        Some(_) => HELD_NOTE,
        None if fenced(refused) => FENCED_NOTE,
        None if again
            .as_ref()
            .is_some_and(|(name, _)| *name == INSTANCE_DEVICE) =>
        {
            DEVICE_BUSY_NOTE
        }
        None => BUSY_NOTE,
    };
    if let Some(hold) = hold {
        waiting.insert("hold_reason".to_owned(), json!(hold));
    }
    if let Some(due) = refused.value("due_at_unix_ms") {
        waiting.insert("due_at_unix_ms".to_owned(), due.clone());
    }
    waiting.insert("note".to_owned(), json!(note));
    members.insert(WAITING_FOR.to_owned(), Value::Object(waiting));
    let Some((name, words)) = again else {
        return true;
    };
    if let Some(hold) = hold {
        if TakeoverId::parse(hold).is_some() {
            next_form(
                members,
                HANDBACK,
                json!([HANDBACK, first, "--takeover", hold]),
            );
        }
    } else if fenced(refused) {
        next_form(members, SELF_CHECK, json!(["emu", "selfcheck", first]));
    }
    next_form(members, name, words);
    true
}

/// Workflow #513 hot slice 5 fix round 1 (the coordinator's ruling): who has the phone of the addition
/// `record` records, which also gives an application that ran there alone its group ([`GROUPED`]) and so
/// is taken only with a restart: an application of the candidate `config`'s same device group that the
/// running Runtime (`seen`) shows under a takeover, of either mode, or whose battle runs out after one
/// (`super::hold::runs_out`). The refusal of `command` naming them, each with its hold and its deadline,
/// as a hold with the reason `own` that takes no such pause gives it; `None` for any other addition, and
/// while nobody has it.
pub(crate) fn phone_in_use(
    record: &Value,
    config: &Value,
    seen: &RuntimeSeen,
    own: &SchedulingPauseReason,
    command: InstallLocation,
) -> Option<Outcome> {
    record.get(GROUPED)?;
    let group = record.get(DEVICE_GROUP)?;
    let members = config
        .get("instances")
        .and_then(Value::as_array)?
        .iter()
        .filter(|entry| entry.get(DEVICE_GROUP) == Some(group))
        .filter_map(|entry| entry.get("alias")?.as_str())
        .filter(|alias| {
            seen.instance(alias)
                .and_then(|instance| instance.pause.as_ref())
                .is_some_and(|pause| {
                    super::hold::takeover_of(pause).is_some() || super::hold::runs_out(pause)
                })
        });
    super::hold::held_until_deadline(seen, members, own, command)
}

/// Workflow #513 hot slice 5 fix round 1: the command of the addition `record` records again, as
/// [`waits_for`] names it.
pub(crate) fn added_again(record: &Value) -> (&'static str, Value) {
    (INSTANCE_ADD, add_again(record))
}

/// Workflow #513 hot slice 5 fix round 1: what to run in place of the undo of `operation`, which would
/// take its two files apart (`config_swap::undo_pair`), as `next` forms: `op resume` of one that is not
/// over; of one that is, the command that changes both files the other way: the removal of the instance
/// it added, or the addition of the one it removed. `None` for any other.
pub(crate) fn instead_of_undo(operation: &Operation<'_>) -> Option<Value> {
    let journal = operation.journal();
    if !journal.finished() {
        return Some(json!({"resume": ["op", "resume", operation.id()]}));
    }
    if let Some(record) = device_record(journal) {
        return Some(json!({ INSTANCE_DEVICE: device_back(journal, record)? }));
    }
    let (name, words) = match journal.inputs.get(config_swap::ADDED_INPUT) {
        Some(record) => remove_again(record.get("alias")?.as_str()?),
        None => added_again(journal.inputs.get(config_swap::REMOVED_INPUT)?),
    };
    Some(json!({ name: words }))
}

/// `config replace` of the file a journal's operation puts in place (its input `file`), as the
/// rescue row's words.
fn replaced_with(journal: &Journal) -> Option<Value> {
    let file = journal.inputs.get("file").and_then(Value::as_str)?;
    Some(json!(["config", "replace", file]))
}

/// Workflow #513 B1-4 fix round 1: the instance and the reason of another party's hold of it that
/// `outcome`, or a cause below it, names as what a change was refused for: a pause with a deadline
/// the operation's hold does not take (`scheduling_pause_held_until_deadline`), or the hold of the
/// realtime takeover the Runtime refused the apply for (`hold_reason` of its refusal).
fn held_by(outcome: &Outcome) -> Option<(String, String)> {
    let text = |key: &str| {
        outcome
            .value(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let hold = if outcome.is(SharedCode::SchedulingPauseHeldUntilDeadline) {
        text("pause_reason")
    } else if outcome.value(CHANGE_PROBLEM).is_some() {
        text("hold_reason")
    } else {
        None
    };
    text("alias").zip(hold).or_else(|| {
        outcome
            .causes()
            .iter()
            .find_map(|link| held_by(link.outcome()))
    })
}

/// Workflow #513 B1-4 fix round 1 (the coordinator's ruling; `contracts/install-cli.md`, "Replacing the
/// configuration without a restart"): the way on from `refusal`, when another party's hold of the
/// instance stands in a changed entry's way ([`held_by`]), as `next` forms of the answer's `members`:
/// the hand-back of the takeover whose hold it is (`handback <instance> --takeover <id>`, the Lab's
/// row; none when the hold is no takeover's: it ends at the deadline the refusal names), and `again`,
/// the command that changes the entry, for once that hold is gone. Whether there is such a hold.
pub(crate) fn way_on(members: &mut Map<String, Value>, refusal: &Outcome, again: Value) -> bool {
    let Some((alias, hold)) = held_by(refusal) else {
        return false;
    };
    if TakeoverId::parse(&hold).is_some() {
        next_form(
            members,
            HANDBACK,
            json!([HANDBACK, alias, "--takeover", hold]),
        );
    }
    next_form(members, CONFIG_REPLACE, again);
    true
}

/// `config replace` of `file`, the file a command puts in place, as the rescue row's words.
pub(crate) fn replace_with(file: &Path) -> Value {
    json!(["config", "replace", files::plain(file)])
}

/// One more `next` form of an answer's members (`next` an object of forms by name).
pub(crate) fn next_form(members: &mut Map<String, Value>, name: &str, form: Value) {
    let next = members
        .entry("next".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(next) = next {
        next.insert(name.to_owned(), form);
    }
}

/// Workflow #513 B1-3b (the coordinator's ruling 103): the target a removal's `op resume` held
/// again with the removal's reason ([`hold_target`]: recorded in its step `apply_change` before it
/// pauses), which `release-hold` of that reason hands back as the module's own; `None` for any
/// other journal and when no run held it again. Workflow #513 B1-4: a change's alike.
pub(crate) fn repaused_target(journal: &Journal) -> Option<String> {
    let again = journal
        .steps
        .iter()
        .filter(|step| step.kind == StepKind::ApplyChange)
        .filter_map(|step| step.evidence.as_ref()?.get(RESUMED)?.as_array())
        .flatten()
        .any(|run| run.get(REPAUSED).and_then(Value::as_bool) == Some(true));
    if again { held_target(journal) } else { None }
}

/// Workflow #513 B1-3b: the target of a removal's journal, or (Workflow #513 B1-4) of a change's that
/// holds its instance first (its step `apply_change`'s alias); `None` for any other journal.
pub(crate) fn held_target(journal: &Journal) -> Option<String> {
    let says =
        |intent: &Value, member: &str| intent.get(member).and_then(Value::as_bool) == Some(true);
    journal
        .steps
        .iter()
        .find(|step| {
            step.kind == StepKind::ApplyChange
                && (says(&step.intent, REMOVE_MEMBER) || says(&step.intent, QUIET_MEMBER))
        })
        .and_then(|step| step.intent.get("alias"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// Fix round 1 (ruling 36): the rescue module's `instance add` of the emulator `record` records
/// (the journal's input `instance_add`), as the words that run it again. Workflow #513 B1-H2
/// (the coordinator's rulings of 12-05, 52): of a handset's record, which holds no device key, the
/// command and the alias alone.
fn add_again(record: &Value) -> Value {
    let mut words = vec![
        json!("instance"),
        json!("add"),
        record.get("alias").cloned().unwrap_or(Value::Null),
    ];
    if record.get(DEVICE_MEMBER).is_some() {
        return Value::Array(words);
    }
    push_flags(
        &mut words,
        record,
        &[
            ("--game", "game"),
            ("--server", "server"),
            ("--mumu-index", "instance_index"),
            ("--touch-backend", "touch_backend"),
            ("--capture-backend", "capture_backend"),
            ("--application-id", "application_id"),
            ("--like", "like"),
        ],
    );
    Value::Array(words)
}

/// The value of each member of `record` that `flags` names, a text or a number, added to `words` after
/// its flag, in that order.
fn push_flags(words: &mut Vec<Value>, record: &Value, flags: &[(&str, &str)]) {
    for (flag, member) in flags {
        let value = match record.get(*member) {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            _ => continue,
        };
        words.push(json!(flag));
        words.push(json!(value));
    }
}

/// The undo of `operation` judged under the writer lock (rulings 29, 35 and 36): allowed for an
/// operation with no apply, before its apply was sent, once its apply took no effect (refused, or
/// its swap put back), and for an undo already under way; once the apply was sent (answered or
/// not, the operation finished or not) the Runtime of `state_root` decides: one answering refuses
/// the undo `change_applied` with the instance's `alias` (only removing the instance takes it
/// back); with none, the stopped rule (`runtime_running`, `owner_lock_held`,
/// `processes_unreadable`), and then the swap is put back as any swap: a stopped Runtime holds
/// nothing of the instance in memory, and its next start reads the old file. A status that cannot
/// be read is `processes_unreadable`. Workflow #513 B1-3b (the coordinator's ruling 95): a
/// removal's undo once its apply was sent is refused `change_applied` whether a Runtime runs or
/// not, before any read: what the removal recorded (its monitor cleared, its pause row gone) is not
/// what the old file gives back, and the same instance id is not added back without a restart; the
/// refusal names `instance add` again ([`way_back`]).
///
/// Workflow #513 B1-4: a changed entry's undo is an addition's, but one whose new file the answering
/// Runtime uses though its apply was not sent (it started on it) is refused `change_applied` alike:
/// what takes a change back is the other change, `config restore` of the kept file ([`way_back`]).
pub(crate) fn undo_allowed(operation: &Operation<'_>, state_root: &Path) -> Result<(), Outcome> {
    config_swap::fixed_bindings(operation.journal(), state_root)?;
    let Some(step) = operation
        .journal()
        .steps
        .iter()
        .find(|step| step.kind == StepKind::ApplyChange)
    else {
        return Ok(());
    };
    let sent = match step.state {
        // A refusal during a replay cannot clear the uncertainty of an earlier apply.
        StepState::Started if moves_device(operation.journal()) => true,
        StepState::Started | StepState::Done => !step.evidence.as_ref().is_some_and(not_applied),
        StepState::Planned | StepState::Undone => false,
    };
    if operation.journal().undo.is_some() {
        return Ok(());
    }
    if pending_device_pause(operation.journal()) {
        let host = operation.host();
        if host.runtime().status(state_root)?.is_some() {
            return Err(operation.interrupted(unfinished_device_request(operation.journal())));
        }
        return super::launch::refuse_running(
            host,
            operation.paths(),
            state_root,
            InstallLocation::Undo,
        );
    }
    let alias = step
        .intent
        .get("alias")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let applied = || {
        super::refusal(InstallLocation::Undo, InstallRefusal::ChangeApplied)
            .install_operation_id(operation.id())
            .alias(alias.clone())
    };
    let removal = removes(operation.journal());
    if !sent {
        if moves_device(operation.journal()) {
            let host = operation.host();
            let runtime = host.runtime();
            if runtime.status(state_root)?.is_none() {
                return super::launch::refuse_running(
                    host,
                    operation.paths(),
                    state_root,
                    InstallLocation::Undo,
                );
            }
            let config = runtime.config(state_root, &operation.paths().root)?;
            if device_selected(operation, &config, &operation.intent(step.n)?)? {
                return Err(applied());
            }
            return Ok(());
        }
        // Workflow #513 B1-3b fix round 1 (ruling 104): a removal whose new file the answering
        // Runtime uses already took effect (that Runtime started on it): refused alike.
        let new = step.intent.get("config_sha256").and_then(Value::as_str);
        if (removal || changes(operation.journal())) && runs_file(operation, state_root, new)? {
            return Err(applied());
        }
        return Ok(());
    }
    if removal {
        return Err(applied());
    }
    let host = operation.host();
    let running = host.runtime().status(state_root).map_err(|cause| {
        super::refusal(InstallLocation::Undo, InstallRefusal::ProcessesUnreadable).caused_by(cause)
    })?;
    if running.is_some() {
        return Err(applied());
    }
    super::launch::refuse_running(host, operation.paths(), state_root, InstallLocation::Undo)
}

/// Workflow #513 B1-3b fix round 1 (the coordinator's ruling 104): whether the Runtime of
/// `state_root` answers and uses the file whose hash is `config_sha256` (`sha256:<hex>`; its
/// `config.selection`); none answering, or no hash, is no. A status or a fact snapshot that cannot
/// be read is `processes_unreadable` of `install_undo`.
fn runs_file(
    operation: &Operation<'_>,
    state_root: &Path,
    config_sha256: Option<&str>,
) -> Result<bool, Outcome> {
    let unreadable = |cause: Outcome| {
        super::refusal(InstallLocation::Undo, InstallRefusal::ProcessesUnreadable).caused_by(cause)
    };
    let runtime = operation.host().runtime();
    if runtime.status(state_root).map_err(unreadable)?.is_none() {
        return Ok(false);
    }
    let selection = runtime
        .config(state_root, &operation.paths().root)
        .map_err(unreadable)?
        .selection;
    Ok(config_sha256.is_some() && selection.as_deref() == config_sha256)
}

/// Workflow #513 B1-3b (the coordinator's ruling 95): the `next` a removal's undo refused
/// `change_applied` (`refusal`) names. Fix round 1 (ruling 105): the operation unfinished, `op
/// resume` of it (`resume`), which checks and ends it; ended, the way back: `instance add` of the
/// alias again from the journal's record of the instance removed (a new instance; what the fact
/// store keeps by its alias stays). `None` for any other operation and any other refusal. Workflow
/// #513 B1-4: a changed entry's, ended, `config restore` of the file it replaced. Since 0.12.201: an
/// `instance device`'s the change back, which moves the binding file too ([`device_back`]).
pub(crate) fn way_back(operation: &Operation<'_>, refusal: &Outcome) -> Option<Value> {
    let journal = operation.journal();
    let applied = refusal.value("install_refusal").and_then(Value::as_str)
        == Some(InstallRefusal::ChangeApplied.as_str());
    let change = changes(journal);
    if !(removes(journal) || change) || !applied {
        return None;
    }
    if !journal.finished() {
        return Some(json!({"resume": ["op", "resume", operation.id()]}));
    }
    if let Some(record) = device_record(journal) {
        let words = device_back(journal, record)?;
        return Some(json!({ INSTANCE_DEVICE: words }));
    }
    if change {
        let words = restore_words(journal)?;
        return Some(json!({ CONFIG_RESTORE: words }));
    }
    let record = journal.inputs.get(config_swap::REMOVED_INPUT)?;
    Some(json!({"instance_add": add_again(record)}))
}

/// What the step `apply_change` of the operation `operation_id` recorded (`null` when its journal
/// cannot be read or has none).
pub(crate) fn applied(host: &dyn Host, paths: &Paths, operation_id: &str) -> Value {
    Operation::load(host, paths, operation_id, InstallLocation::Status)
        .ok()
        .and_then(|operation| {
            operation
                .journal()
                .steps
                .iter()
                .find(|step| step.kind == StepKind::ApplyChange)
                .and_then(|step| step.evidence.clone())
        })
        .unwrap_or(Value::Null)
}

/// The undo of the operation `operation_id` of the root `paths`, as `next` names it (the rescue
/// module answers it in its own words, `undo <id>`).
fn undo_words(paths: &Paths, operation_id: &str) -> Value {
    json!([
        "install",
        "undo",
        "--root",
        paths.plain,
        "--operation",
        operation_id
    ])
}

/// Fix round 1 (ruling 35): what the end of the `config_replace` `journal` (the operation
/// `operation_id` of the root `paths`) whose step `apply_change` is done answers beside its
/// members: what that step recorded, as the checks after the change (`post_check`), and, when it
/// was done with no Runtime to check it, how to go on (`next`): the start, and the undo should the
/// Runtime not come up. `None` for an operation with no apply. Workflow #513 B1-H2 (the
/// coordinator's rulings of 12-05, 61): checked with the handset's link `unwatched`, its
/// self-check (`emu selfcheck <alias>`): only a person's self-check opens its watch again, a
/// resume does not. Workflow #513 B1-3b (rulings 94 and 95): a removal done with no Runtime names
/// the start alone (its undo is refused once the apply was sent).
pub(crate) fn finished(
    journal: &Journal,
    paths: &Paths,
    operation_id: &str,
) -> Option<(Value, Option<Value>)> {
    let step = journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::ApplyChange)?;
    let record = step.evidence.clone().unwrap_or(Value::Null);
    let mut next = Map::new();
    match record.get(VERIFIED) {
        None => {
            next.insert(
                "up".to_owned(),
                json!(["install", "start", "--root", paths.plain]),
            );
            if !removes(journal) {
                next.insert("undo".to_owned(), undo_words(paths, operation_id));
            }
        }
        Some(verified) => {
            if verified.get(LINK).and_then(Value::as_str)
                == Some(DeviceLinkState::Unwatched.as_str())
            {
                next.insert(
                    SELF_CHECK.to_owned(),
                    json!(["emu", "selfcheck", step.intent.get("alias")]),
                );
            }
        }
    }
    let next = (!next.is_empty()).then_some(Value::Object(next));
    Some((record, next))
}
