// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #369 S6c (model-369-queue v3.1 H-5, §7 row 8): the configured emulator start at
//! daemon start, rebuilt from #643 as one claim per instance in the instance's one queue.
//!
//! An instance configured with `start_emulator` (S6a; off unless the configuration names it, and
//! allowed only on a discovery-bound instance) whose emulator is stopped when the daemon starts
//! (its endpoint is pending) gets one autostart claim (`ClaimKind::Autostart`, a Runtime-internal
//! claim with no deadline that never preempts); IDLE-1P (#405): not one whose emulator the idle
//! action `stop_emulator` holds stopped (restored at this start), which its wake starts through
//! the same claim. actingd enqueues the claims once, after policy
//! initialization and before `runtime_ready`; the enqueue does not block. Every claim is visible:
//! a holder from the enqueue, or a queued entry behind another holder. emu-watch (Alice's ruling
//! 35, #414 option 3): a scheduling pause, the instance's own or the global one (a restored one
//! included), never holds or queues the claim and never makes it yield; the pause holds only the
//! instance's dispatches and its startup package (below). PAUSE-AUTO (0.12.34, below): the
//! instance's own pause keeps the daemon start and an idle wake from requesting the claim, and
//! ends one it meets on the claim's key, without a Start; #480 PG-1 (0.12.72): so does the global
//! pause. The claim takes neither the
//! bound-endpoint check nor the performance-control gate and is granted with drain capacity
//! (Q-2a).
//!
//! emu-watch: the emulator watch (`emulator_watch`) requests the same claim, marked `watch`, for a
//! configured instance whose emulator it found stopped. Its hold is the same, except that it
//! does not ask whether the binding is pending (an emulator that stopped behind the Runtime's
//! back is still bound): with the turn, just before the Start, it reads the emulator status once
//! (`MuMuManager info`, the read that never starts anything) and ends as
//! `emulator_autostart_skipped` when the emulator process runs, or as `emulator_autostart_failed`
//! (the read's failure its cause) when the read fails; it never stops or restarts a running
//! emulator. #405 O-2 (0.12.25, review M-1): the claim an idle wake requests (after
//! `stop_emulator`) is also marked `idle_wake`; when it so finds the emulator running, it still
//! queues the instance's startup package, once, as its Start would have handed it the key, so a
//! restart that came while the woken instance's startup package waited in memory (behind a pause
//! or an install hold) does not leave the game unstarted.
//!
//! EMU-BIND (0.12.28; production 10-29: after a reboot a configured start's readiness wait failed
//! while its emulator came up, and the running emulator kept its endpoint pending for five
//! hours): the watch requests the same claim, marked `recognize`, for an instance whose emulator
//! runs with Android and an ADB port while the Runtime holds its endpoint pending or bound to
//! another port. Its hold takes no network wait and no start turn; inside a blackout it holds on
//! until the end. On its key the self-check's recognition (#411 A48) binds the reported port
//! (`runtime.instance_bound`), awaits the ADB baseline and opens input and capture, and the hold
//! then ends as after a start: the startup package takes the key through the gate, or the ladder
//! a failed preparation admitted does. It never launches or stops an emulator. A watch claim or an
//! idle wake's claim whose read finds the emulator so recognizes it the same way instead of
//! ending as skipped. EMU-BIND fix 1 (0.12.28, review M1, L1, L2): the watch also requests it for
//! an instance bound to the reported port but unprepared (`emulator_watch`); on its key, before
//! the recognition, the claim reads the emulator status once more and ends as
//! `emulator_autostart_skipped` (`watch_kind` `recognize` with the read's values, also a
//! `device_state_observed` record) without closing, preparing or queueing anything when no
//! recognition is needed any more; every end of a recognition carries `watch_kind` `recognize`.
//! EMU-HANG H4 (0.12.139; the coordinator's rulings of 12-06): a recognition that ran and whose
//! self-check passed ends as `emulator_autostart_recognized`, no longer as
//! `emulator_autostart_skipped`, which keeps "not needed any more" and "held".
//!
//! Once granted, the claim runs on its instance's worker and holds the key throughout. It reads
//! the operating system's connectivity status (`actingcommand_host_metrics`, P3; the Runtime
//! opens no connection and resolves no name) at once and every 5 s, for at most 600 s: internet
//! access goes on, an unknown status goes on at once with one warning line, and no internet in
//! time refuses the start with `emulator_autostart_network_unready`. It then waits for the start
//! turn, which the claims of one daemon start take one at a time in configuration order. The
//! wait ticks every 500 ms; at each tick it renews the key to 120 s whenever less than 30 s is
//! left (B1, review M-4), and ends the claim on a drain or a shutdown, yields to an operator
//! emulator control waiting on the instance (superseded: a release and a report line, no failure
//! pair), and ends without action on an instance that already runs. The Start is H-4's start path
//! on the claim's own key; its `command.received` is written only then, so a claim that yields
//! leaves no open command (#480 PG-1 fix round 3: only once the last ask of the hold, with the
//! instance's admission guard in hand, has passed, just before the provider's Start, so a claim a
//! pause held anywhere before leaves no `command.*` record at all). A passing preparation hands
//! the key to the startup package through the
//! gate, a failing one to the ladder it admitted; emu-watch: under a scheduling pause the startup
//! package's claim waits queued as a gated entry and runs after the resume (#411 A71: so does an
//! operator's start's; W2-B, 0.12.26: `host.idle_state` keeps it, so a restart before the resume
//! queues it again). Every outcome is one report line, which actingd writes as a daemon line; a
//! failed write never stops the daemon.
//!
//! Workflow #386 SR-4a3 (frozen scheduling model v1.4.2 C-3, T46; `scheduling-blackout.md`,
//! "Complete silence"): inside a blackout of its instance the claim gets no key and starts no
//! emulator. The routine gate holds it (`ClaimGate::Silenced`) as a queued entry, whether the
//! daemon start, a watchdog start's daemon start, the emulator watch or IDLE-1's wake asked for
//! it, so an emulator the watch found stopped stays stopped and its restart is counted once
//! (the watch requests no second claim while one waits). Its wait is bounded: the lease sweep's
//! pump grants it at the first tick after the blackout's end, and the startup package follows
//! as after every configured start. A claim granted before a blackout that then covers its
//! instance holds without its Start until the end.
//!
//! PAUSE-AUTO (0.12.34, Alice's ruling 117 A; production 10-31: every instance paused under
//! `alice-116-scheduler-stop`, and the emulators are started by hand for maintenance): every
//! automatic emulator start asks one question, `automatic_start_hold`, whether it may start the
//! instance's emulator now; the instance's own scheduling pause, in any stage, holds it, and since
//! #480 PG-1 (0.12.72) the global pause does too (`skip_reason` `global_paused`; where both hold,
//! the instance's own `instance_paused`). The configured start at daemon start asks it before it
//! requests a claim: a held instance gets none, and its skip is `emulator_autostart_skipped`
//! (`alias`, `skip_reason` the hold's word: `instance_paused`, or since 0.12.72 `global_paused`), a
//! `device_state_observed` record under the instance and its report line. Its claim, the claim of
//! IDLE-1's wake after `stop_emulator` and the emulator watch's restart and recognition claims (R3,
//! EMU-BIND; the watch asks before it requests them, WATCH-P) ask it again on their key, at every
//! tick of the hold and so in the last check just before the Start or the recognition, (#480
//! PG-1 fix round 1) once more after the claim's last status read (`held_after_last_read`), and
//! (fix round 2) once more with the instance's admission guard in hand: as the last thing before
//! the provider's Start (`drive_configured_control`, fix round 3: before the start's
//! `command.received`, which is written only after that ask, so a start held there records no
//! `command.*` and no `runtime.failed`), and before the recognition's preparation reads the status
//! and binds (`prepare_recognized_instance`, which records nothing): a claim queued before the
//! pause began ends
//! there, releases its key and starts, binds and prepares nothing, its skip recorded the same way
//! (an idle wake's with `idle_action` `stop_emulator`, and the wake stays owed,
//! `withhold_idle_wake`; the watch's with its `watch_kind`, and the request it counted against the
//! watch's bound given back, `refund_watch_request`). Each start records its skip once per pause
//! revision. The pause
//! is still no routine gate of the claim: it neither queues it nor makes it yield. An explicit
//! emulator control (a person, an agent, Lab) never asks.
//!
//! Workflow #429 R-3 (register §1.272; Alice's ruling 117 A): `start_emulator` is settable, and
//! every automatic start reads it in effect (`start_emulator_in_effect`) instead of the start-time
//! list: the daemon start enqueues the instances it is on for now (`emulator_starts_in_effect`;
//! the configured ones first, in configuration order, then any other discovery-bound instance an
//! instruction turned on, by alias), the watch restarts only such an instance, and IDLE-1's wake
//! after `stop_emulator` starts the emulator only while it is on. Each claim that would start the
//! emulator reads it once more on its key, after the pause, up to just before the Start: off, it
//! releases the key and starts nothing (`emulator_autostart_skipped`, `skip_reason`
//! `start_emulator_off`; an idle wake's is spent, not owed again, and the watch's request leaves
//! its bound). A change of the key starts and stops nothing by itself.
//!
//! #503 MEM (0.12.102; `contracts/emulator-control.md`, "Commit headroom and spacing"; register
//! §1.556): the start gate. With the turn in hand, before the last checks and the Start, the claim
//! asks the gate (`start_gate_open`) at every tick: the host's available commit
//! (`actingcommand_host_metrics::sample_commit`, read at once and every 5 s) must be at or above
//! `emulator_control.start_commit_reserve_bytes`, and `emulator_control.start_spacing_ms` must have
//! passed since the latest emulator Start of any kind returned (`note_emulator_start_returned`,
//! stamped where every Start meets the provider). Held, the claim keeps the turn and its key and
//! ticks on, so whatever ends a hold today ends the wait; there is no deadline. The first short read
//! of an episode is `emulator_autostart_commit_short`, once for the whole host; the start that
//! passes the gate again `emulator_autostart_commit_ready`; a read that fails lets the start go on
//! and is `emulator_autostart_commit_unknown`, once per failing streak. A person's, an agent's or
//! the Lab's emulator control and any stop never ask the gate: their Starts only stamp the time the
//! spacing counts from. A test build without the commit seam
//! (`RuntimeHostConfig::with_commit_sample_for_test`) consults no gate and stamps nothing.
//!
//! #503 MEM-3 (0.12.108; register §1.573): the ladder's emulator-restart rung asks the same gate,
//! through the same function (`start_gate`), once before its Start (`rung_start_gate`): it is held
//! while an automatic start holds the start turn. Fix round 1 (ruling 1): its pass sets, under the
//! turn's lock, the mark that a rung's Start is under way (`StartGateMemory::rung_starting`, held by
//! `RungStartMark`) until that Start returns, where the stamp of the spacing clears it under the
//! same lock (`note_emulator_start_returned`), or until the rung ends in any other way, where the
//! guard's drop clears it. While it is set the gate lets no automatic start go on (held as the
//! spacing holds one, telling nothing) and gives no other rung a pass; the pass itself stamps
//! nothing.
//!
//! #503 MEM-4 (0.12.120; `contracts/emulator-control.md`, "Commit headroom and spacing";
//! production 12-02: an emulator takes its commit over minutes after its Start returns, so the
//! next start read the headroom from before it, and two emulators took theirs at once): the
//! reserve the gate requires is `emulator_control.start_commit_reserve_bytes` plus
//! `emulator_control.start_ramp_reserve_bytes` for each emulator of another instance than the
//! asker's whose Start of any kind returned within `emulator_control.start_ramp_ms` and that no
//! Stop of any kind has returned stopped since (`StartGateMemory::ramping`: noted where every
//! Start returns, `note_emulator_start_returned`, an emulator started again counted once from its
//! latest Start, and forgotten where a Stop returns the emulator stopped,
//! `note_emulator_stop_returned`; a failed Stop leaves it to the window's end, and the asker's own
//! is not counted, since it asks because its emulator does not run: the coordinator's rulings of
//! 12-02). Both keys are read in effect at every ask, as the other two;
//! either `0`, or the reserve `0`, turns the share off. The rung asks the same function, so the
//! share holds it too. Held by the reserve and the share, the gate's records keep the reserve
//! alone in `commit_reserve_bytes` and add the share (`commit_ramp_reserve_bytes`) and the
//! emulators counted (`commit_ramp_count`), as does the ready line of the start that passes, while
//! the share is not 0; with no share they are what they were. Relief's line and the spacing are
//! unchanged, and a person's, an agent's or the Lab's control still never asks.
//!
//! EMU-HANG H3 (0.12.139; the coordinator's rulings of 12-06: a fenced instance's ladder skipped
//! its emulator restart, its read a little below the reserve, round after round, while the
//! emulator it would have stopped held that commit). The rung that asks before its Stop (an
//! instance its idle wake cannot bring back) counts what that Stop frees when its emulator reads
//! running in the registry (`emulator_reads_running`, no vendor command): one
//! `emulator_control.start_ramp_reserve_bytes` added to the read. Passed only by it, the rung goes
//! on as on any pass, its mark of its Start under way kept from the pass to its Start's return, so
//! no automatic start takes the commit its Stop frees, and `recovery_emulator_start_stop_credited`
//! says so (the read, the reserve, the credit); the short episode is neither opened nor ended by
//! that ask. Held with the credit too, or with its emulator read stopped or unknown, the rung is
//! held as before, with no credit; another automatic start holding the turn holds it as before.
//! Fix round 1 (H7): a read the credit lets through while the spacing has not passed, or another
//! rung's Start is under way, holds the rung as behind another start
//! (`recovery_emulator_start_behind_another`), not as short. A claim and the rung that asks after
//! its Stop count none.
//!
//! EMU-HANG H8 (0.12.140; the coordinator's rulings of 12-07: the rung counting its own Stop was
//! still held behind an automatic start that held the turn while it waited for the very commit the
//! hung emulator held, and neither ever moved). The gate remembers whether the claim that holds
//! the turn was held short at its latest ask (`StartGateMemory::holder_short`): set or cleared by
//! each of its asks under the turn's lock (a pass clears it there), cleared when where the emulator
//! host program runs holds it before the gate and when it leaves the turn. A rung whose own Stop
//! is counted (asked before its Stop, its emulator read running, a credit above 0) is not held
//! behind such a holder: it is decided as with no holder (another rung's Start under way, the
//! read, the credit, the spacing), and a pass marks its Start under way as any pass does, so the
//! holder it went ahead of is held by that mark until its Start returns and then by the spacing. A
//! pass only the credit allowed names that holder (`commit_stop_credit_overtaken_alias`); a read
//! enough by itself passes as any pass, telling nothing more. A holder not held short (passed and
//! about to start, held by where the host program runs) holds the rung as before. H8-6: a claim's
//! seat in the turn (`TurnSeat`) is left however the claim ends, a panic's unwinding included.
//!
//! EMU-HANG F6 (0.12.141; the coordinator's rulings of 12-07): the start turn knows a claim by its
//! instance, not by its place. The holder is an instance; the contenders are ordered by their
//! place in the configuration at their request and then by instance; a claim gives back (`leave`,
//! `withdraw`, its `TurnSeat`) its own instance's turn alone. Two claims of different instances
//! whose places came out the same (an instance removed while the Runtime runs moves every
//! candidate after it one place up, and a claim keeps the place it was requested at) never both
//! hold the turn, and only the one that holds it writes `StartGateMemory::holder_short`. The place
//! is not computed again: after several changes with one claim alive throughout, the order may
//! differ from the file's; the starts still go one at a time.
//!
//! #503 MEM-R (0.12.105; register §1.561): relief below the gate (`emulator_relief`) reads the
//! commit with the gate's own read (`read_commit`) and keeps its memory with the gate's
//! (`relief_memory`); the emulator it stops is started again only by an automatic start, which this
//! gate holds until the commit is back at the reserve.
//!
//! #503 MEM-5 (0.12.191; `contracts/emulator-control.md`, "Physical memory"; the coordinator's
//! rulings of 12-26, after two automatic starts on a host whose physical memory was nearly used up
//! filled it, its commit far from its limit): once the commit and the spacing let a claim go on, the
//! gate asks the host's available physical memory too (`actingcommand_host_metrics::
//! sample_physical_memory`, read beside the commit, at once and every 5 s): below
//! `emulator_control.start_memory_reserve_bytes` the claim is held as the gate holds one, with the
//! turn and its key, for at most `emulator_control.start_memory_wait_ms` from when the memory first
//! held it; then it goes on all the same, since short physical memory only slows the host and a
//! host that stays full would otherwise start nothing again. Told once per short episode of the
//! host (`emulator_autostart_memory_short`), then `emulator_autostart_memory_ready` or, waited out,
//! `emulator_autostart_memory_waited_out`; a read that fails holds nothing and is recorded with its
//! own code once per failing streak. The key `0` asks and reads nothing. The ladder's
//! emulator-restart rung is never held for it: it is not asked (it stops before it starts), and an
//! automatic start that holds the turn waiting for it holds no rung behind
//! (`StartGateMemory::holder_waits_memory`). A person's, an agent's or the Lab's control never asks.
//! A test build without the seam (`RuntimeHostConfig::with_physical_memory_for_test`) asks nothing.
//!
//! Workflow #511 HOSTDESK-2 (0.12.114; `contracts/emulator-control.md`, "Where the emulator host
//! runs"): before the gate, every automatic start (the claim that holds the turn, at every tick;
//! the ladder's rung, once) asks where the emulator host program runs (`host_placement_holds`,
//! `emulator_host.rs`): a danger state holds it until it is gone, a read that cannot tell or a
//! setting not met never does. The memory is kept with the gate's (`AutostartTurn::host`).
//! HOSTDESK-3 (since 0.12.115): a start the gate lets go on (the claim's, not a recognition's;
//! the rung's pass) places the host program on the setting's desktop first
//! (`place_emulator_host`), which never holds it.

use super::emulator_host::PlacementReads;
use super::emulator_name::EmulatorNameVerdict;
use super::emulator_watch::{SkippedStart, WatchKind, WatchSkipReason, start_skip_outcome};
use super::host_claims::{HostClaimWork, HostKey};
use super::lease::HostClaim;
use super::resource_close::RecognitionPreparation;
use super::*;
use crate::InstanceState;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::outcome::Code;
use actingcommand_host_metrics::{CommitSample, NetworkConnectivity, PhysicalMemorySample};
use actingcommand_runtime_config::{EmulatorStartGateConfig, IdleAction};
use std::sync::PoisonError;

/// How often a granted claim checks its hold (H-5: the wait ticks every 500 ms).
const AUTOSTART_TICK: Duration = Duration::from_millis(500);
/// How long the claim waits for the operating system to report internet access (P3).
const NETWORK_WAIT_MS: u64 = 600_000;
/// How often the operating system's connectivity status is read during that wait (P3).
const NETWORK_READ_INTERVAL_MS: u64 = 5_000;
/// #503 MEM: how often the claim that holds the start turn reads the host's commit while the start
/// gate holds it, as the network read. #503 MEM-5: and the host's physical memory.
const COMMIT_READ_INTERVAL_MS: u64 = 5_000;
/// The key's TTL at its grant and at every renewal while the claim waits (H-5, review M-4).
const AUTOSTART_HOLD_TTL_MS: u64 = 120_000;
/// A waiting claim renews its key whenever less than this is left (H-5, review M-4).
const AUTOSTART_RENEW_BELOW_MS: u64 = 30_000;

/// PAUSE-AUTO (0.12.34, Alice's ruling 117 A): what holds an automatic emulator start of an
/// instance now (`HostShared::automatic_start_hold`): why, recorded as the skip's `skip_reason`,
/// and the revision of what holds it, so a skip is recorded once per revision and start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AutomaticStartHold {
    pub(super) reason: WatchSkipReason,
    pub(super) revision: u64,
}

/// Workflow #369 S6c: the report lines of the configured emulator starts, as outcomes in the order
/// they happened. actingd takes them and writes each as a daemon line (Workflow #378 A6a); the
/// handle stays valid after the host closed, so the lines of a claim that a shutdown ended are
/// written too.
#[derive(Clone, Default)]
pub struct EmulatorAutostartReports {
    shared: Arc<ReportLines>,
}

#[derive(Default)]
struct ReportLines {
    lines: Mutex<Vec<Outcome>>,
    /// Signalled at every report, for a test that waits for one.
    reported: Condvar,
}

impl EmulatorAutostartReports {
    /// Takes every line reported since the last take.
    pub fn take(&self) -> RuntimeHostResult<Vec<Outcome>> {
        Ok(std::mem::take(&mut *lock(
            &self.shared.lines,
            HostLocation::EmulatorAutostartReports,
        )?))
    }

    fn push(&self, line: Outcome) -> RuntimeHostResult<()> {
        lock(&self.shared.lines, HostLocation::EmulatorAutostartReports)?.push(line);
        self.shared.reported.notify_all();
        Ok(())
    }

    /// Test only: waits at most `wait` until the lines not yet taken satisfy `done`, and returns
    /// them (nothing is taken); `None` when they did not in time.
    #[cfg(test)]
    pub(crate) fn await_lines_for_test(
        &self,
        done: impl Fn(&[Outcome]) -> bool,
        wait: Duration,
    ) -> Option<Vec<Outcome>> {
        let deadline = Instant::now() + wait;
        let mut lines = self.shared.lines.lock().ok()?;
        loop {
            if done(&lines) {
                return Some(lines.clone());
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            lines = self.shared.reported.wait_timeout(lines, left).ok()?.0;
        }
    }
}

/// H-5 Order (review M-4): the start turn of one daemon start's autostart claims. The claims that
/// hold their instance's key before their Start are its contenders; at most one holds the turn,
/// and it goes to the contender first in configuration order, so the Starts follow one another
/// in that order as #643's did. A claim that queues instead (behind a pause, an operator, a
/// takeover cooldown) is no contender until it is granted. The turn holds no key and no queue
/// position. EMU-HANG F6: the turn knows a claim by its instance; its place in the configuration
/// at its request only orders it (the same place, then by instance).
#[derive(Default)]
pub(super) struct AutostartTurn {
    holder: Option<InstanceId>,
    contenders: BTreeSet<(usize, InstanceId)>,
    /// #503 MEM: the start gate's memory, which the turn's holders share.
    gate: StartGateMemory,
    /// #503 MEM-R: the memory of the relief below the gate (`emulator_relief`), kept with the
    /// gate's.
    relief: super::emulator_relief::ReliefMemory,
    /// Workflow #511 HOSTDESK-2: the memory of what the start decisions found of where the
    /// emulator host program runs (`emulator_host`), kept with the gate's.
    pub(super) host: super::emulator_host::HostPlacementMemory,
    /// #503 MEM-3 fix round 1, tests: a hook the ladder's emulator-restart rung runs, once, just
    /// before it drives its emulator control of the named kind (`before_rung_control_for_test`).
    #[cfg(test)]
    rung_control_hook: Option<RungControlHook>,
}

/// #503 MEM-3 fix round 1, tests: the control a rung's hook waits for, and the hook.
#[cfg(test)]
type RungControlHook = (
    actingcommand_contract::EmulatorInstanceAction,
    Box<dyn FnOnce() + Send>,
);

/// #503 MEM (register §1.556): the start gate's memory, host-wide: when the latest emulator Start
/// of any kind returned (on the Runtime's monotonic clock), when the open short episode began, and
/// whether the commit reads are failing. #503 MEM-3 fix round 1 (register §1.573, ruling 1): and
/// the instance whose emulator-restart rung passed the gate while its Start has not returned (set
/// at the pass, cleared by that Start's return or by `RungStartMark`'s drop). #503 MEM-4: and,
/// for each emulator whose Start of any kind returned and that no Stop has returned stopped since,
/// when its latest Start returned (on the Runtime's monotonic clock). EMU-HANG H8: and the instance
/// of the claim that holds the turn while the gate held it short at its latest ask (`holder_short`:
/// set or cleared at each of its asks under the turn's lock, a pass clearing it there; cleared
/// when where the emulator host program runs holds it before the gate, and when it leaves the
/// turn). #503 MEM-5: and, of the physical memory, when the open short episode began, whether its
/// reads are failing, and whether the claim that holds the turn was held for it at its latest ask
/// (`holder_waits_memory`, set and cleared where `holder_short` is). Memory only.
#[derive(Default)]
struct StartGateMemory {
    last_start_returned_ms: Option<u64>,
    short_since_ms: Option<u64>,
    reads_failing: bool,
    rung_starting: Option<InstanceId>,
    ramping: BTreeMap<InstanceId, u64>,
    holder_short: Option<InstanceId>,
    memory_short_since_ms: Option<u64>,
    memory_reads_failing: bool,
    holder_waits_memory: bool,
}

/// #503 MEM-4: the share the gate adds to its reserve for the emulators just started: how many it
/// counted and the bytes (`emulator_control.start_ramp_reserve_bytes` for each). Never 0: no
/// emulator counted, or the share off, is no share.
#[derive(Clone, Copy, PartialEq, Eq)]
struct RampShare {
    count: usize,
    bytes: u64,
}

/// #503 MEM-4: `outcome` with the share the gate added to its reserve, when it added one
/// (`commit_ramp_reserve_bytes`, `commit_ramp_count`); as it is otherwise.
fn with_ramp_share(outcome: Outcome, ramp: Option<RampShare>) -> Outcome {
    match ramp {
        Some(share) => outcome
            .commit_ramp_reserve_bytes(share.bytes)
            .commit_ramp_count(share.count),
        None => outcome,
    }
}

/// #503 MEM: one read of the host's commit by the claim that holds the turn.
#[derive(Clone, Copy)]
enum CommitRead {
    Sample(CommitSample),
    Failed(Code),
}

/// #503 MEM: the commit reads of one claim while it holds the turn: when it reads next (`None`:
/// at once) and what it read last.
#[derive(Default)]
struct CommitReads {
    next_read_ms: Option<u64>,
    latest: Option<CommitRead>,
}

/// #503 MEM-5: one read of the host's physical memory by the claim that holds the turn.
#[derive(Clone, Copy)]
enum MemoryRead {
    Sample(PhysicalMemorySample),
    Failed(Code),
}

/// #503 MEM-5: the physical memory reads of one claim while it holds the turn, as its commit reads,
/// and when that memory first held it: its wait's bound counts from there.
#[derive(Default)]
struct MemoryReads {
    next_read_ms: Option<u64>,
    latest: Option<MemoryRead>,
    held_since_ms: Option<u64>,
}

/// #503 MEM-5: what one asker of the start gate read: the commit, and, a claim alone, the physical
/// memory.
#[derive(Default)]
struct GateReads {
    commit: CommitReads,
    memory: MemoryReads,
}

/// #503 MEM-3 (register §1.573): the start gate's verdict for one ask.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GateVerdict {
    /// The Start may go on.
    Open,
    /// The host's available commit is below the reserve: the read that held it and the reserve
    /// (#503 MEM-4: and the share of the emulators just started the gate added to it, if any).
    Short {
        sample: CommitSample,
        reserve_bytes: u64,
        ramp: Option<RampShare>,
    },
    /// The spacing since the latest emulator Start returned has not passed: what is left of it.
    Spacing { retry_after_ms: u64 },
    /// The ladder's rung only: an automatic start holds the start turn.
    Turn,
    /// #503 MEM-3 fix round 1 (ruling 1): a rung passed the gate and its Start has not returned
    /// (`StartGateMemory::rung_starting`). It holds an automatic start as the spacing holds one,
    /// and another rung as the turn holds it.
    RungStarting,
    /// EMU-HANG H3: the ladder's rung only, asking before its Stop with its emulator read running:
    /// the Start may go on because the read plus the commit its own Stop frees (`credit_bytes`,
    /// `emulator_control.start_ramp_reserve_bytes`) reaches the reserve (and the share), which the
    /// read alone does not; nothing else holds it. The read, the reserve and the share as `Short`
    /// carries them. EMU-HANG H8: `overtaken`, the instance of the claim that holds the turn, held
    /// short at its latest ask, which the rung went ahead of; none when no claim held the turn.
    Credited {
        sample: CommitSample,
        reserve_bytes: u64,
        ramp: Option<RampShare>,
        credit_bytes: u64,
        overtaken: Option<InstanceId>,
    },
    /// #503 MEM-5: an automatic start's claim only: the commit and the spacing let it go on, and the
    /// host's available physical memory is below `emulator_control.start_memory_reserve_bytes`,
    /// for less than `emulator_control.start_memory_wait_ms` so far.
    MemoryShort,
}

impl GateVerdict {
    /// Whether the Start may go on: open, or (EMU-HANG H3) open by the rung's own Stop.
    const fn passes(self) -> bool {
        matches!(self, Self::Open | Self::Credited { .. })
    }
}

/// #503 MEM-3: who asks the start gate, as its records name it: the instance and its alias, and
/// whether the asker is an idle wake's claim (its short record names `stop_emulator`). EMU-HANG
/// H3: and whether its own Stop frees an emulator's commit before its Start (`own_stop`: the
/// ladder's rung asking before its Stop with its emulator read running).
#[derive(Clone, Copy)]
struct GateAsker<'a> {
    instance_id: InstanceId,
    alias: &'a str,
    idle_wake: bool,
    own_stop: bool,
}

impl<'a> GateAsker<'a> {
    /// The automatic start `pending`'s claim.
    fn claim(pending: &'a PendingAutostart) -> Self {
        Self {
            instance_id: pending.instance_id,
            alias: pending.instance_alias.as_str(),
            idle_wake: pending.idle_wake,
            own_stop: false,
        }
    }
}

/// #503 MEM-3: how the asker stands to the start turn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GateTurn {
    /// An automatic start's claim, which holds the turn.
    Holder,
    /// The ladder's emulator-restart rung, which takes no turn: held while an automatic start
    /// holds it or (fix round 1) another rung's Start is under way, and its pass marks its own
    /// Start under way until that Start returns (`RungStartMark`).
    Rung,
}

/// #503 MEM-3 fix round 1 (register §1.573, ruling 1): the mark that the emulator-restart rung of
/// `instance_id` passed the start gate and its Start has not returned
/// (`StartGateMemory::rung_starting`). It is set under the turn's lock at the pass (`start_gate`),
/// and this guard is made right after, before anything else can fail. The rung's Start clears it
/// where it returns, under the same lock as it stamps the spacing (`note_emulator_start_returned`);
/// the guard's drop clears it on every other way out of the rung (a failure, a hold interruption,
/// an error, a panic's unwinding); dropped after that Start, the guard finds it cleared already,
/// or set by another rung since, which it leaves. No lock is held between the pass and the drop.
pub(super) struct RungStartMark<'a> {
    shared: &'a HostShared,
    instance_id: InstanceId,
}

impl Drop for RungStartMark<'_> {
    fn drop(&mut self) {
        // A poisoned turn is reported by every other caller of the turn's lock; the mark is
        // cleared all the same, so that no automatic start waits behind a rung that is gone.
        let mut turn = self
            .shared
            .emulator_autostart_turn
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if turn.gate.rung_starting == Some(self.instance_id) {
            turn.gate.rung_starting = None;
        }
    }
}

/// EMU-HANG H8-6 (the coordinator's rulings of 12-07): an autostart claim's seat in the start turn,
/// taken on its worker before it enters the turn (`run_autostart_claim`). Where the claim returns,
/// `leave` gives the turn back as before, its lock's failure answered. Should the claim unwind
/// instead (a panic, which its worker catches), the drop gives it back, so no turn stays with a
/// claim that is gone; before, it stayed until the instance's next autostart claim ran to its end,
/// and every other automatic start and every rung waited behind it. EMU-HANG F6: the seat is the
/// claim's instance's, so leaving it gives back that instance's turn alone.
struct TurnSeat<'a> {
    /// The host's start turn (`HostShared::emulator_autostart_turn`).
    turn: &'a Mutex<AutostartTurn>,
    /// The claim's instance, until it has left.
    instance_id: Option<InstanceId>,
}

impl TurnSeat<'_> {
    /// The claim ended: it gives the turn back (`AutostartTurn::leave`), as
    /// `HostShared::autostart_turn` does.
    fn leave(mut self) -> RuntimeHostResult<()> {
        if let Some(instance_id) = self.instance_id.take() {
            lock(self.turn, HostLocation::RunEmulatorAutostart)?.leave(instance_id);
        }
        Ok(())
    }
}

impl Drop for TurnSeat<'_> {
    fn drop(&mut self) {
        if let Some(instance_id) = self.instance_id.take() {
            // As `RungStartMark`'s drop: a poisoned turn is reported by every other caller of the
            // turn's lock, and the seat is left all the same.
            self.turn
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .leave(instance_id);
        }
    }
}

/// #503 MEM-3: the start gate's answer to the ladder's emulator-restart rung (`rung_start_gate`).
pub(super) enum RungGate<'a> {
    /// The Start may go on, with the mark of its Start under way (none in a test build without the
    /// commit seam, which consults no gate).
    Pass(Option<RungStartMark<'a>>),
    /// The gate held it: the outcome of what held it.
    Held(Outcome),
}

/// #503 MEM: what the start gate tells a person at one tick (at most one thing; #503 MEM-5: of the
/// commit, and at most one of the physical memory). #503 MEM-4: with the share of the emulators
/// just started the gate added to its reserve then, if any.
enum GateNote {
    /// The episode's first short read.
    Short {
        sample: CommitSample,
        ramp: Option<RampShare>,
    },
    /// The start that ends the episode passes the gate with this read, `elapsed_ms` after the
    /// episode began.
    Ready {
        elapsed_ms: u64,
        sample: CommitSample,
        ramp: Option<RampShare>,
    },
    /// The first failed read of a streak: its code.
    Unknown(Code),
    /// #503 MEM-5: the first read of the physical memory that held a start in this episode.
    MemoryShort { sample: PhysicalMemorySample },
    /// #503 MEM-5: the start that ends the episode goes on with this read, `elapsed_ms` after the
    /// episode began.
    MemoryReady {
        elapsed_ms: u64,
        sample: PhysicalMemorySample,
    },
    /// #503 MEM-5: the start goes on with this read all the same, `elapsed_ms` after the physical
    /// memory first held it.
    MemoryWaitedOut {
        elapsed_ms: u64,
        sample: PhysicalMemorySample,
    },
    /// #503 MEM-5: the first failed read of the physical memory of a streak: its code.
    MemoryUnread(Code),
}

impl StartGateMemory {
    /// The gate's decision at `now_ms` for the claim that holds the turn (#503 MEM-3: or for the
    /// ladder's rung), `Open` when its Start may go on, otherwise what held it (the headroom before
    /// the spacing), and what to tell a person. `read` is the asker's latest commit read (none while
    /// the reserve is 0), `fresh` whether it was taken at this tick. The headroom holds while the
    /// read is a sample below the reserve; a failed read holds nothing. The spacing holds until
    /// `spacing_ms` after the latest Start returned. #503 MEM-4: the reserve the headroom holds
    /// below is the reserve plus the share of the emulators just started at `now_ms`, of instances
    /// other than the asker's (`ramp_share`). EMU-HANG H3: `credit_bytes`, the commit the asker's
    /// own Stop frees before its Start (0 for every asker but the ladder's rung asking before its
    /// Stop with its emulator read running): a short read that the credit alone lets through, with
    /// no rung's Start under way and the spacing passed, is `Credited`; the short episode is left
    /// as it is (neither opened nor ended) and nothing is told here. Fix round 1 (H7): a read the
    /// credit lets through while a rung's Start is under way or the spacing has not passed is held
    /// as those hold (`RungStarting`, `Spacing`), not as short, the episode again left as it is.
    /// Otherwise the credit changes nothing.
    fn decide(
        &mut self,
        now_ms: u64,
        settings: EmulatorStartGateConfig,
        asker: InstanceId,
        read: Option<CommitRead>,
        fresh: bool,
        credit_bytes: u64,
    ) -> (GateVerdict, Option<GateNote>) {
        let mut note = None;
        if fresh {
            match read {
                Some(CommitRead::Failed(code)) if !self.reads_failing => {
                    self.reads_failing = true;
                    note = Some(GateNote::Unknown(code));
                }
                Some(CommitRead::Sample(_)) => self.reads_failing = false,
                Some(CommitRead::Failed(_)) | None => {}
            }
        }
        let ramp = self.ramp_share(now_ms, settings, asker);
        let required_bytes = settings
            .commit_reserve_bytes
            .saturating_add(ramp.map_or(0, |share| share.bytes));
        let short = match read {
            Some(CommitRead::Sample(sample)) if sample.available_bytes < required_bytes => {
                Some(sample)
            }
            _ => None,
        };
        // EMU-HANG H3: the rung's own Stop frees what its Start takes. Fix round 1 (H7): with it
        // the commit suffices, so what still holds the rung is another start, told as such.
        if let Some(sample) = short
            && credit_bytes > 0
            && sample.available_bytes.saturating_add(credit_bytes) >= required_bytes
        {
            if self.rung_starting.is_some() {
                return (GateVerdict::RungStarting, note);
            }
            if let Some(retry_after_ms) = self.spacing_left(now_ms, settings) {
                return (GateVerdict::Spacing { retry_after_ms }, note);
            }
            return (
                GateVerdict::Credited {
                    sample,
                    reserve_bytes: settings.commit_reserve_bytes,
                    ramp,
                    credit_bytes,
                    overtaken: None,
                },
                note,
            );
        }
        if let Some(sample) = short
            && self.short_since_ms.is_none()
        {
            self.short_since_ms = Some(now_ms);
            note = Some(GateNote::Short { sample, ramp });
        }
        if let Some(sample) = short {
            return (
                GateVerdict::Short {
                    sample,
                    reserve_bytes: settings.commit_reserve_bytes,
                    ramp,
                },
                note,
            );
        }
        // #503 MEM-3 fix round 1 (register §1.573, ruling 1): a rung's Start under way holds the
        // claim where the spacing would, and tells what the spacing tells: nothing.
        if self.rung_starting.is_some() {
            return (GateVerdict::RungStarting, note);
        }
        if let Some(retry_after_ms) = self.spacing_left(now_ms, settings) {
            return (GateVerdict::Spacing { retry_after_ms }, note);
        }
        // The start passes: the episode ends, told with the read that passed (a failed read or a
        // reserve turned to 0 ends it without one). #503 MEM-5: a claim's physical memory is asked
        // after this (`decide_memory`) and may still hold it.
        if let Some(since) = self.short_since_ms.take()
            && let Some(CommitRead::Sample(sample)) = read
        {
            note = Some(GateNote::Ready {
                elapsed_ms: now_ms.saturating_sub(since),
                sample,
                ramp,
            });
        }
        (GateVerdict::Open, note)
    }

    /// #503 MEM-5: whether the host's available physical memory lets the claim that holds the turn
    /// go on at `now_ms`, asked once `decide` lets it: `Open` or `MemoryShort`, and what to tell a
    /// person. `reads` are the claim's own: its latest read (none while
    /// `emulator_control.start_memory_reserve_bytes` is 0) and when the memory first held it. A read
    /// at or above the reserve goes on, ending the short episode; one below it holds the claim until
    /// `emulator_control.start_memory_wait_ms` after it first held it, and then goes on all the
    /// same, ending the episode too, so that the next start's wait is told again. A failed read, or
    /// none, holds nothing and ends the episode without a line of its end.
    fn decide_memory(
        &mut self,
        now_ms: u64,
        settings: EmulatorStartGateConfig,
        reads: &mut MemoryReads,
    ) -> (GateVerdict, Option<GateNote>) {
        let sample = match reads.latest {
            Some(MemoryRead::Sample(sample)) => sample,
            Some(MemoryRead::Failed(code)) => {
                self.memory_short_since_ms = None;
                let told = std::mem::replace(&mut self.memory_reads_failing, true);
                return (
                    GateVerdict::Open,
                    (!told).then_some(GateNote::MemoryUnread(code)),
                );
            }
            None => {
                self.memory_short_since_ms = None;
                return (GateVerdict::Open, None);
            }
        };
        self.memory_reads_failing = false;
        if sample.available_bytes >= settings.memory_reserve_bytes {
            let note = self
                .memory_short_since_ms
                .take()
                .map(|since| GateNote::MemoryReady {
                    elapsed_ms: now_ms.saturating_sub(since),
                    sample,
                });
            return (GateVerdict::Open, note);
        }
        let held_since_ms = *reads.held_since_ms.get_or_insert(now_ms);
        let elapsed_ms = now_ms.saturating_sub(held_since_ms);
        if elapsed_ms >= settings.memory_wait_ms {
            self.memory_short_since_ms = None;
            return (
                GateVerdict::Open,
                Some(GateNote::MemoryWaitedOut { elapsed_ms, sample }),
            );
        }
        let note = if self.memory_short_since_ms.is_none() {
            self.memory_short_since_ms = Some(now_ms);
            Some(GateNote::MemoryShort { sample })
        } else {
            None
        };
        (GateVerdict::MemoryShort, note)
    }

    /// #503 MEM: what is left at `now_ms` of `spacing_ms` since the latest emulator Start returned;
    /// none once it has passed, with no Start returned yet, or with the spacing 0.
    fn spacing_left(&self, now_ms: u64, settings: EmulatorStartGateConfig) -> Option<u64> {
        if settings.spacing_ms == 0 {
            return None;
        }
        let left_ms = self
            .last_start_returned_ms?
            .saturating_add(settings.spacing_ms)
            .saturating_sub(now_ms);
        (left_ms > 0).then_some(left_ms)
    }

    /// #503 MEM-4: the share the gate adds to its reserve at `now_ms`: `start_ramp_reserve_bytes`
    /// for each emulator whose latest Start returned less than `start_ramp_ms` before and that no
    /// Stop has returned stopped since (`ramping`), but the asker's own (the coordinator's ruling of
    /// 12-02: the asker asks because its emulator does not run now, so the share its last Start
    /// left has no process any more). None while the share is off
    /// (`EmulatorStartGateConfig::ramp_in_effect`) or no emulator counts.
    fn ramp_share(
        &self,
        now_ms: u64,
        settings: EmulatorStartGateConfig,
        asker: InstanceId,
    ) -> Option<RampShare> {
        let (ramp_ms, each_bytes) = settings.ramp_in_effect()?;
        let count = self
            .ramping
            .iter()
            .filter(|(instance_id, returned_ms)| {
                **instance_id != asker && now_ms < returned_ms.saturating_add(ramp_ms)
            })
            .count();
        if count == 0 {
            return None;
        }
        Some(RampShare {
            count,
            bytes: each_bytes.saturating_mul(u64::try_from(count).unwrap_or(u64::MAX)),
        })
    }

    /// #503 MEM-4: the emulator of `instance_id` started at `now_ms` (its latest Start returned): it
    /// counts from now, once however often it was started.
    fn start_returned(&mut self, instance_id: InstanceId, now_ms: u64) {
        self.last_start_returned_ms = Some(now_ms);
        self.ramping.insert(instance_id, now_ms);
    }

    /// #503 MEM-4: a Stop returned the emulator of `instance_id` stopped: it counts no more.
    fn stop_returned(&mut self, instance_id: InstanceId) {
        self.ramping.remove(&instance_id);
    }
}

impl AutostartTurn {
    /// The claim of `instance_id`, at `position` (its place in the configuration at its request),
    /// holds its key and contends for the turn.
    fn enter(&mut self, position: usize, instance_id: InstanceId) {
        self.contenders.insert((position, instance_id));
    }

    /// #503 MEM-3: what holds the ladder's rung behind another start under way: an automatic start
    /// that holds the turn, or (fix round 1) another rung's Start under way; none when neither.
    /// EMU-HANG H8 (the coordinator's rulings of 12-07): a rung whose own Stop is counted
    /// (`counts_own_stop`: it asks before its Stop, its emulator read running, with a credit above
    /// 0) is not held behind a holder the gate held short at its latest ask
    /// (`StartGateMemory::holder_short`): a restart stops before it starts, so it takes no commit
    /// a start held for want of commit is waiting for. Another rung's Start under way still holds
    /// it. #503 MEM-5 (the coordinator's rulings of 12-26, 4): no rung is held behind a holder that
    /// waits for physical memory (`StartGateMemory::holder_waits_memory`), which holds no rung.
    fn rung_behind(&self, counts_own_stop: bool) -> Option<GateVerdict> {
        let holder_waits =
            self.gate.holder_waits_memory || (counts_own_stop && self.gate.holder_short.is_some());
        if self.holder.is_some() && !holder_waits {
            Some(GateVerdict::Turn)
        } else if self.gate.rung_starting.is_some() {
            Some(GateVerdict::RungStarting)
        } else {
            None
        }
    }

    /// The claim of `instance_id` at `position`, which holds its key, asks for the turn; `true`
    /// once it holds it. EMU-HANG F6: the holder is an instance, so a claim of another instance at
    /// the same place waits behind it.
    fn take(&mut self, position: usize, instance_id: InstanceId) -> bool {
        if self.holder == Some(instance_id) {
            return true;
        }
        self.contenders.insert((position, instance_id));
        if self.holder.is_none()
            && self
                .contenders
                .first()
                .is_some_and(|(_, first)| *first == instance_id)
        {
            self.holder = Some(instance_id);
            return true;
        }
        false
    }

    /// The claim of `instance_id` released, handed off or yielded: it gives its turn back and
    /// contends no longer. EMU-HANG H8: whether the gate held it short goes with its turn.
    /// EMU-HANG F6: the turn of another instance, at whatever place, stays as it is. #503 MEM-5:
    /// whether it waited for physical memory goes with its turn too, and with no claim left that
    /// waits the short episode of that memory ends, so that a later start's wait is told.
    fn leave(&mut self, instance_id: InstanceId) {
        if self.holder == Some(instance_id) {
            self.holder = None;
            self.gate.holder_short = None;
            self.gate.holder_waits_memory = false;
        }
        self.contenders
            .retain(|(_, contender)| *contender != instance_id);
        if self.contenders.is_empty() {
            self.gate.memory_short_since_ms = None;
        }
    }

    /// The claim of `instance_id` was queued at its enqueue instead of granted: it contends no
    /// longer until its worker enters again once it is granted (a grant that came meanwhile
    /// keeps the turn it took).
    fn withdraw(&mut self, instance_id: InstanceId) {
        if self.holder != Some(instance_id) {
            self.contenders
                .retain(|(_, contender)| *contender != instance_id);
        }
    }
}

/// One configured instance's autostart claim: the payload its instance's worker runs once the
/// claim is granted.
#[derive(Clone)]
pub(super) struct PendingAutostart {
    pub(super) instance_id: InstanceId,
    pub(super) instance_alias: String,
    /// The instance's place in the configuration at the claim's request, which orders it in the
    /// start turn (EMU-HANG F6: the turn knows the claim by its instance).
    position: usize,
    /// emu-watch: the emulator watch requested the claim for an emulator it found stopped; the
    /// claim reads the emulator status just before its Start instead of asking whether the
    /// binding is pending.
    watch: bool,
    /// #405 O-2 (0.12.25, review M-1): an idle wake requested the claim (a `watch` claim): when it
    /// finds the emulator running, it still queues the instance's startup package.
    idle_wake: bool,
    /// EMU-BIND (0.12.28): the watch requested the claim (a `watch` claim) to recognize a running
    /// emulator whose endpoint the Runtime holds pending or bound to another port: it takes no
    /// network wait and no start turn (`position` is unused) and never launches or stops the
    /// emulator (`drive_recognition`).
    recognize: bool,
}

/// Binds the configured aliases to registered physical instances at startup, in configuration
/// order. An alias that is not registered fails the start with
/// `emulator_autostart_instance_unknown`, a fixture instance with
/// `emulator_autostart_requires_physical_instance`.
pub(super) fn resolve_emulator_autostart(
    configured: &[String],
    instances: &BTreeMap<InstanceId, RegisteredInstance>,
) -> RuntimeHostResult<Vec<(InstanceId, String)>> {
    configured
        .iter()
        .map(|alias| {
            let refused = |code: HostCode| {
                RuntimeHostError::fatal(
                    code,
                    HostLocation::StartRuntimeHost,
                    RuntimeErrorCode::RuntimeHalted,
                )
                .with_outcome_values(|outcome| outcome.alias(alias.as_str()))
            };
            let instance = instances
                .values()
                .find(|instance| instance.instance_alias == *alias)
                .ok_or_else(|| refused(HostCode::EmulatorAutostartInstanceUnknown))?;
            if instance.provenance() != ExecutionBackendProvenance::PhysicalDevice {
                return Err(refused(HostCode::EmulatorAutostartRequiresPhysicalInstance));
            }
            Ok((instance.instance_id(), alias.clone()))
        })
        .collect()
}

/// How a granted claim's hold ends before its Start.
enum HoldEnd {
    /// A drain or a shutdown.
    Interrupted,
    /// An operator emulator control waits on the instance.
    Superseded,
    /// The instance already runs.
    Running,
    /// PAUSE-AUTO (0.12.34): the daemon start's, an idle wake's or one of the watch's claims met a
    /// hold on its key (`automatic_start_hold`: the instance's own scheduling pause or, #480 PG-1,
    /// the global pause): it starts, binds and prepares nothing.
    Held(AutomaticStartHold),
    /// Workflow #429 R-3 (register §1.272): the daemon start's, an idle wake's or the watch's
    /// restart claim met the instance's `start_emulator` off in effect on its key: it starts
    /// nothing.
    StartOff,
    /// EMU-BIND fix 1 (0.12.28, review L2): the recognition claim's read on its key found no
    /// recognition needed any more (the instance bound to the reported port and prepared, or the
    /// emulator not running with Android and a port): the read.
    Unneeded(Box<InstanceState>),
    /// emu-watch: the watch's claim could not read the emulator status before its Start: the
    /// read's failure.
    Unread(Box<Outcome>),
    /// A renewal was refused (`lease_expired`, `lease_missing`).
    RenewalRefused(Box<RequestFailure>),
}

/// #480 PG-1 fix round 2 (the review's sequence 2, to its end): how an automatic start's drive on
/// its claim's key ended, short of a failure (`drive_configured_start`, `recognize_on_key`).
pub(super) enum KeyedStart {
    /// The Start was driven, or the recognition prepared: its report line follows.
    Driven,
    /// `automatic_start_hold`, asked once more with the instance's admission guard in hand (just
    /// before the provider's Start, or before the recognition's preparation reads the status and
    /// binds), held it: nothing was started, bound or recorded (fix round 3: a start's
    /// `command.received` comes only after that ask), and the claim ends as held
    /// (`HoldEnd::Held`) on its key, given back here.
    Held {
        key: Box<HostKey>,
        hold: AutomaticStartHold,
    },
}

/// emu-watch: what the watch claim's status read just before its Start found.
enum WatchRead {
    /// No read (a daemon start's claim), or the emulator is stopped: the Start goes on.
    Start,
    /// The hold ends before the Start.
    End(HoldEnd),
    /// EMU-BIND (0.12.28): the emulator runs with Android and an ADB port while the Runtime holds
    /// the endpoint pending or bound to another port: it is recognized instead of answered
    /// skipped (a watch claim's or an idle wake's).
    Recognize,
}

/// Since 0.12.200: what a claim's last status read says, and of whose emulator
/// (`read_claimed_emulator`).
enum ClaimedRead {
    /// The status of the instance's emulator.
    Its(InstanceState),
    /// Another emulator is under the instance's number, which holds the instance.
    Other,
    /// No status, or not whose it is: `emulator_state_read_failed`.
    Unread(Box<Outcome>),
}

/// The network wait (P3).
enum NetworkWait {
    /// The next read is due at this monotonic time.
    Reading { next_read_ms: u64 },
    /// Internet access, or an unknown status: the claim waits for its turn.
    Ready,
}

impl HostShared {
    /// Workflow #369 S6c (H-5): enqueues one autostart claim per configured instance whose
    /// endpoint is pending, in configuration order; it does not block. The configuration's
    /// count is reported first (`emulator_autostart_queued`); nothing is reported when no
    /// instance names `start_emulator`. A claim contends for the start turn from before its
    /// request, so a claim granted at once never lets a later one start first; one that waits
    /// queued contends once it is granted. A claim the queue refuses is recorded by the queue and
    /// reported; only a failure the Runtime does not survive is returned. PAUSE-AUTO (0.12.34):
    /// an instance an automatic start may not start now (`automatic_start_hold`: its own
    /// scheduling pause or, #480 PG-1, the global pause, a restored one included) gets no claim
    /// and is not counted; its skip is recorded after the count.
    /// Workflow #429 R-3 (register §1.272): a configured instance is one whose `start_emulator` is
    /// on in effect now (`emulator_starts_in_effect`), not the start-time list.
    pub(super) fn enqueue_emulator_autostart(&self) -> RuntimeHostResult<usize> {
        // Workflow #429 R-3: the instances whose `start_emulator` is on in effect at this start
        // (the file's, or an instruction's restored before it), each at its place in the turn.
        let configured = self.emulator_starts_in_effect(HostLocation::EnqueueEmulatorAutostart)?;
        if configured.is_empty() {
            return Ok(0);
        }
        // IDLE-1P (#405): an emulator the idle action holds stopped (restored at this start)
        // waits for its wake, which starts it through this same configured start. PAUSE-AUTO: the
        // hold of every other one.
        let mut held_stopped = BTreeSet::new();
        let mut held = BTreeMap::new();
        for (_, _, instance_alias) in &configured {
            if self.idle_holds_emulator_stopped(instance_alias)? {
                held_stopped.insert(instance_alias.clone());
            } else if let Some(hold) =
                self.automatic_start_hold(instance_alias, HostLocation::EnqueueEmulatorAutostart)?
            {
                held.insert(instance_alias.clone(), hold);
            }
        }
        let (pending, skipped) = {
            let registry = lock(
                &self.registered_instances,
                HostLocation::EnqueueEmulatorAutostart,
            )?;
            let mut pending = Vec::new();
            let mut skipped = Vec::new();
            for (position, instance_id, instance_alias) in configured {
                if !registry
                    .get(&instance_id)
                    .is_some_and(RegisteredInstance::endpoint_pending)
                    || held_stopped.contains(&instance_alias)
                {
                    continue;
                }
                if let Some(hold) = held.get(&instance_alias) {
                    skipped.push((instance_id, instance_alias, *hold));
                    continue;
                }
                pending.push(PendingAutostart {
                    instance_id,
                    instance_alias,
                    position,
                    watch: false,
                    idle_wake: false,
                    recognize: false,
                });
            }
            (pending, skipped)
        };
        self.report_emulator_autostart(
            Outcome::new(HostCode::EmulatorAutostartQueued).count(pending.len()),
        )?;
        for (instance_id, instance_alias, hold) in &skipped {
            match self.skip_start_for_hold(
                SkippedStart::DaemonStart,
                *instance_id,
                instance_alias,
                *hold,
            ) {
                Ok(()) => {}
                Err(error) if error.is_fatal() => return Err(error),
                // #419: a skip record that failed is this instance's failure, reported.
                Err(error) => self.report_emulator_autostart(
                    Outcome::new(HostCode::EmulatorAutostartFailed)
                        .alias(instance_alias.as_str())
                        .caused_by(error.outcome()),
                )?,
            }
        }
        for claim in &pending {
            self.autostart_turn(|turn| turn.enter(claim.position, claim.instance_id))?;
            match self.request_autostart_claim(claim) {
                Ok(true) => {}
                Ok(false) => self.autostart_turn(|turn| turn.withdraw(claim.instance_id))?,
                Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                    return Err(*failure.error);
                }
                Err(failure) => {
                    self.autostart_turn(|turn| turn.withdraw(claim.instance_id))?;
                    self.report_emulator_autostart(
                        Outcome::new(HostCode::EmulatorAutostartFailed)
                            .alias(claim.instance_alias.as_str())
                            .caused_by(failure.error.outcome()),
                    )?;
                }
            }
        }
        Ok(pending.len())
    }

    /// The report handle actingd takes the lines from.
    pub(super) fn emulator_autostart_reports(&self) -> EmulatorAutostartReports {
        self.emulator_autostart_reports.clone()
    }

    /// One report line (emu-watch: the watch's lines too).
    pub(super) fn report_emulator_autostart(&self, line: Outcome) -> RuntimeHostResult<()> {
        self.emulator_autostart_reports.push(line)
    }

    /// Workflow #429 R-3 (register §1.272): every instance an automatic emulator start may start,
    /// at its place in the start turn: the instances the host was configured with at its start
    /// (`with_emulator_autostart`), in configuration order, then every other registered physical
    /// instance bound by discovery (`emulator_start_candidate`), by alias, whose `start_emulator`
    /// an instruction may turn on. Read at each decision.
    fn emulator_start_candidates(
        &self,
        at: Location,
    ) -> RuntimeHostResult<Vec<(InstanceId, String)>> {
        let mut candidates = self.emulator_autostart()?;
        // By alias: the registry's aliases are unique.
        let others = lock(&self.registered_instances, at)?
            .values()
            .filter(|instance| {
                instance.emulator_start_candidate()
                    && !candidates
                        .iter()
                        .any(|(configured, _)| *configured == instance.instance_id())
            })
            .map(|instance| (instance.instance_alias.clone(), instance.instance_id()))
            .collect::<BTreeMap<_, _>>();
        candidates.extend(
            others
                .into_iter()
                .map(|(instance_alias, instance_id)| (instance_id, instance_alias)),
        );
        Ok(candidates)
    }

    /// Workflow #429 R-3: the candidates whose `start_emulator` is on in effect now
    /// (`start_emulator_in_effect`), each with its place in the start turn: the instances the
    /// daemon start starts, and the watch restarts, at this decision.
    pub(super) fn emulator_starts_in_effect(
        &self,
        at: impl Into<Location>,
    ) -> RuntimeHostResult<Vec<(usize, InstanceId, String)>> {
        let mut starts = Vec::new();
        for (position, (instance_id, instance_alias)) in self
            .emulator_start_candidates(at.into())?
            .into_iter()
            .enumerate()
        {
            if self.start_emulator_in_effect(instance_id)? {
                starts.push((position, instance_id, instance_alias));
            }
        }
        Ok(starts)
    }

    /// Workflow #429 R-3: the place in the start turn of `instance_id` while its `start_emulator`
    /// is on in effect; `None` while it is off. An instance turned on that is no candidate (not
    /// bound by discovery, which the configuration's check refuses) is
    /// `emulator_autostart_instance_unknown`, with its alias.
    pub(super) fn emulator_start_position(
        &self,
        instance_id: InstanceId,
        alias: &str,
        at: impl Into<Location>,
    ) -> RuntimeHostResult<Option<usize>> {
        let at = at.into();
        if !self.start_emulator_in_effect(instance_id)? {
            return Ok(None);
        }
        self.emulator_start_candidates(at)?
            .iter()
            .position(|(candidate, _)| *candidate == instance_id)
            .map(Some)
            .ok_or_else(|| {
                RuntimeHostError::request(
                    HostCode::EmulatorAutostartInstanceUnknown,
                    at,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| outcome.alias(alias))
            })
    }

    /// emu-watch (R3): one autostart claim, marked `watch`, for the configured instance at
    /// `position` whose emulator the watch found stopped; it does not block. It contends for the
    /// start turn from before its request, as a daemon start's claim does. A claim the queue
    /// refuses is recorded by the queue and reported (`emulator_autostart_failed`); only a failure
    /// the Runtime does not survive is returned. #405 O-2 (review M-1): `idle_wake`, an idle wake
    /// requests it (the claim then queues the startup package even when it finds the emulator
    /// running).
    pub(super) fn request_watch_autostart(
        &self,
        position: usize,
        instance_id: InstanceId,
        instance_alias: &str,
        idle_wake: bool,
    ) -> RuntimeHostResult<()> {
        let claim = PendingAutostart {
            instance_id,
            instance_alias: instance_alias.to_owned(),
            position,
            watch: true,
            idle_wake,
            recognize: false,
        };
        self.autostart_turn(|turn| turn.enter(claim.position, claim.instance_id))?;
        match self.request_autostart_claim(&claim) {
            Ok(true) => Ok(()),
            Ok(false) => self.autostart_turn(|turn| turn.withdraw(claim.instance_id)),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                Err(*failure.error)
            }
            Err(failure) => {
                self.autostart_turn(|turn| turn.withdraw(claim.instance_id))?;
                self.report_emulator_autostart(
                    Outcome::new(HostCode::EmulatorAutostartFailed)
                        .alias(instance_alias)
                        .caused_by(failure.error.outcome()),
                )
            }
        }
    }

    /// EMU-BIND (0.12.28): one autostart claim, marked `watch` and `recognize`, for the instance
    /// whose emulator the watch found running while the Runtime holds its endpoint pending or
    /// bound to another port; it does not block and takes no start turn. `position` is the
    /// instance's place in the configuration, if it names `start_emulator` (unused by the claim).
    /// A claim the queue refuses is recorded by the queue and reported
    /// (`emulator_autostart_failed`); only a failure the Runtime does not survive is returned.
    pub(super) fn request_watch_recognition(
        &self,
        position: Option<usize>,
        instance_id: InstanceId,
        instance_alias: &str,
    ) -> RuntimeHostResult<()> {
        let claim = PendingAutostart {
            instance_id,
            instance_alias: instance_alias.to_owned(),
            position: position.unwrap_or(usize::MAX),
            watch: true,
            idle_wake: false,
            recognize: true,
        };
        match self.request_autostart_claim(&claim) {
            Ok(_) => Ok(()),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                Err(*failure.error)
            }
            // EMU-BIND fix 1 (0.12.28, review L1): the refusal names the recognition.
            Err(failure) => self.report_emulator_autostart(
                Outcome::new(HostCode::EmulatorAutostartFailed)
                    .alias(instance_alias)
                    .watch_kind(WatchKind::Recognize)
                    .caused_by(failure.error.outcome()),
            ),
        }
    }

    pub(super) fn autostart_turn<T>(
        &self,
        change: impl FnOnce(&mut AutostartTurn) -> T,
    ) -> RuntimeHostResult<T> {
        let mut turn = lock(
            &self.emulator_autostart_turn,
            HostLocation::RunEmulatorAutostart,
        )?;
        Ok(change(&mut turn))
    }

    /// #503 MEM-R: the relief's memory, changed under the turn's lock (taken alone).
    pub(super) fn relief_memory<T>(
        &self,
        change: impl FnOnce(&mut super::emulator_relief::ReliefMemory) -> T,
    ) -> RuntimeHostResult<T> {
        self.autostart_turn(|turn| change(&mut turn.relief))
    }

    /// One autostart claim (routine, no deadline, never preempting) with the hold's TTL, under a
    /// fresh request, correlation and holder and the host's synthesized connection; its payload
    /// is registered before the claim can be granted (Q-6). `true` when it holds the key now.
    fn request_autostart_claim(&self, pending: &PendingAutostart) -> Result<bool, RequestFailure> {
        let resolved = self.resolve_instance(&pending.instance_alias)?;
        let connection_id =
            ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE).map_err(|error| {
                RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                    HostLocation::EnqueueEmulatorAutostart,
                    &error,
                ))
            })?;
        let issuer = self.events.issuer();
        let identifier = || RequestFailure::poison_without_terminal(runtime_identifier_error());
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| identifier())?
            .transport();
        let (actor, source) = scheduled_request_transport_origin(resolved.provenance());
        let request = RuntimeRequest::new(
            issuer.mint_request_id().map_err(|_| identifier())?,
            issuer.mint_correlation_id().map_err(|_| identifier())?,
            None,
            actor,
            source,
            unix_ms_now().map_err(RequestFailure::poison_without_terminal)?,
            RuntimeOperation::AcquireLease {
                instance_alias: pending.instance_alias.clone(),
                holder_id,
            },
        )
        .map_err(|_| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                HostLocation::EnqueueEmulatorAutostart,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })?;
        // #480 PG-1 fix round 1, tests: just before the claim is requested.
        #[cfg(test)]
        self.before_autostart_claim_request_for_test()
            .map_err(RequestFailure::poison_without_terminal)?;
        self.request_host_claim_work(
            HostClaim {
                request: &request,
                instance_alias: &pending.instance_alias,
                holder_id,
                connection_id,
                kind: ClaimKind::Autostart,
                priority: actingcommand_contract::LeasePriority::Normal,
                lease_ttl_ms: AUTOSTART_HOLD_TTL_MS,
            },
            HostClaimWork::Autostart(pending.clone()),
        )?;
        Ok(
            lock(&self.scheduler, HostLocation::EnqueueEmulatorAutostart)?
                .active_lease(pending.instance_id)
                .is_some_and(|lease| lease.token().holder_id() == holder_id),
        )
    }

    /// W-2: a granted autostart claim on its instance's worker. It contends for the start turn
    /// while it holds its key, and leaves it however it ends (EMU-HANG H8-6: its `TurnSeat`, a
    /// panic's unwinding included). Only a failure the Runtime does not survive is returned.
    pub(super) fn run_autostart_claim(
        &self,
        pending: &PendingAutostart,
        key: HostKey,
    ) -> RuntimeHostResult<()> {
        // #480 PG-1 fix round 2, tests: the claim was granted and holds its key, before its first
        // check.
        #[cfg(test)]
        self.autostart_claim_granted_for_test()?;
        // EMU-BIND: a recognition launches nothing, so it takes no start turn.
        if pending.recognize {
            return self.hold_recognition_claim(pending, key);
        }
        let seat = TurnSeat {
            turn: &self.emulator_autostart_turn,
            instance_id: Some(pending.instance_id),
        };
        let held = self
            .autostart_turn(|turn| turn.enter(pending.position, pending.instance_id))
            .and_then(|()| self.hold_autostart_claim(pending, key));
        let turn = seat.leave();
        held.and(turn)
    }

    /// H-5: the hold from the grant to the Start, or to the end before it.
    fn hold_autostart_claim(
        &self,
        pending: &PendingAutostart,
        mut key: HostKey,
    ) -> RuntimeHostResult<()> {
        let granted_ms = self.monotonic_ms()?;
        let mut network = NetworkWait::Reading {
            next_read_ms: granted_ms,
        };
        // #503 MEM: the start gate's commit reads of this claim once it holds the turn; #503 MEM-5:
        // and its reads of the physical memory.
        let mut gate_reads = GateReads::default();
        // Workflow #511 HOSTDESK-2: its reads of where the emulator host program runs, likewise.
        let mut placement_reads = PlacementReads::default();
        loop {
            if let Some(end) = self.autostart_hold_ends(pending, &mut key)? {
                return self.end_autostart_hold(pending, &key, end);
            }
            if let NetworkWait::Reading { next_read_ms } = network {
                let now = self.monotonic_ms()?;
                if now >= next_read_ms {
                    let waited_ms = now.saturating_sub(granted_ms);
                    network = match self.read_network_connectivity() {
                        NetworkConnectivity::Internet => {
                            self.report_emulator_autostart(
                                Outcome::new(HostCode::EmulatorAutostartNetworkReady)
                                    .alias(pending.instance_alias.as_str())
                                    .elapsed_ms(waited_ms),
                            )?;
                            NetworkWait::Ready
                        }
                        NetworkConnectivity::Unknown { reason, os_error } => {
                            let line =
                                Outcome::new(HostCode::EmulatorAutostartNetworkStatusUnknown)
                                    .alias(pending.instance_alias.as_str())
                                    .connectivity_reason(reason);
                            self.report_emulator_autostart(match os_error {
                                Some(os_error) => line.os_error(os_error),
                                None => line,
                            })?;
                            NetworkWait::Ready
                        }
                        NetworkConnectivity::NoInternet if waited_ms >= NETWORK_WAIT_MS => {
                            return self.refuse_autostart_network(pending, &key, waited_ms);
                        }
                        NetworkConnectivity::NoInternet => NetworkWait::Reading {
                            next_read_ms: now.saturating_add(NETWORK_READ_INTERVAL_MS),
                        },
                    };
                }
            }
            // Workflow #386 SR-4a3: a claim granted before a blackout that now covers its
            // instance does not start the emulator inside it, and leaves the turn to the others:
            // it holds on, renewing its key, until the blackout's end. #503 MEM: with the turn,
            // the start gate; held, the claim keeps the turn and its key and ticks on.
            if matches!(network, NetworkWait::Ready)
                && self
                    .blackout_covering(pending.instance_id, &pending.instance_alias)?
                    .is_none()
                && self.autostart_turn(|turn| turn.take(pending.position, pending.instance_id))?
                && self.start_gate_open(pending, &mut gate_reads, &mut placement_reads)?
            {
                // The final checks just before the Start; emu-watch: the watch's claim reads the
                // emulator status once more.
                if let Some(end) = self.autostart_hold_ends(pending, &mut key)? {
                    return self.end_autostart_hold(pending, &key, end);
                }
                let recognize = match self.watch_start_unneeded(pending)? {
                    WatchRead::Start => false,
                    WatchRead::Recognize => true,
                    WatchRead::End(end) => return self.end_autostart_hold(pending, &key, end),
                };
                // #480 PG-1 fix round 1 (review sequence 2): a pause pressed while that read ran
                // stops this Start or recognition too.
                if let Some(end) = self.held_after_last_read(pending)? {
                    return self.end_autostart_hold(pending, &key, end);
                }
                return if recognize {
                    self.drive_recognition(pending, key)
                } else {
                    self.drive_autostart(pending, key)
                };
            }
            thread::sleep(AUTOSTART_TICK);
        }
    }

    /// EMU-BIND (0.12.28): the hold of the watch's recognition claim, from the grant to the
    /// recognition: the checks of every tick (a drain or a shutdown, the renewal, an operator
    /// emulator control waiting on the instance), and inside a blackout of the instance it holds
    /// on, renewing its key, until the blackout's end (Workflow #386 SR-4a3). No network wait and
    /// no start turn: it launches nothing. PAUSE-AUTO (0.12.34, the coordinator's ruling of 10-31
    /// on ruling 112): the instance's own scheduling pause ends it at any tick, without a
    /// recognition (`autostart_hold_ends`); since #480 PG-1 the global pause does too. EMU-BIND
    /// fix 1 (0.12.28, review L2): just before the recognition, the check that one is still needed
    /// (`recognition_unneeded`).
    fn hold_recognition_claim(
        &self,
        pending: &PendingAutostart,
        mut key: HostKey,
    ) -> RuntimeHostResult<()> {
        loop {
            if let Some(end) = self.autostart_hold_ends(pending, &mut key)? {
                return self.end_autostart_hold(pending, &key, end);
            }
            if self
                .blackout_covering(pending.instance_id, &pending.instance_alias)?
                .is_none()
            {
                if let Some(end) = self.recognition_unneeded(pending)? {
                    return self.end_autostart_hold(pending, &key, end);
                }
                // #480 PG-1 fix round 1 (review sequence 2): a pause pressed while that read ran
                // stops this recognition too.
                return match self.held_after_last_read(pending)? {
                    None => self.drive_recognition(pending, key),
                    Some(end) => self.end_autostart_hold(pending, &key, end),
                };
            }
            thread::sleep(AUTOSTART_TICK);
        }
    }

    /// #480 PG-1 fix round 1 (review sequence 2): after the claim's last status read, just before
    /// its Start or its recognition, `automatic_start_hold` asked once more, so that a pause pressed
    /// while the read ran (it is bounded, not instant) stops this Start: `Held` with what holds it.
    fn held_after_last_read(
        &self,
        pending: &PendingAutostart,
    ) -> RuntimeHostResult<Option<HoldEnd>> {
        #[cfg(test)]
        self.after_autostart_last_read_for_test()?;
        Ok(self
            .automatic_start_hold(&pending.instance_alias, HostLocation::RunEmulatorAutostart)?
            .map(HoldEnd::Held))
    }

    /// #480 PG-1 fix round 1, test builds: runs, once, the hook a test set for an automatic
    /// start's claim after its last status read, just before it asks the hold once more.
    #[cfg(test)]
    fn after_autostart_last_read_for_test(&self) -> RuntimeHostResult<()> {
        let hook = lock(
            &self.autostart_last_read_hook_for_test,
            HostLocation::RunEmulatorAutostart,
        )?
        .take();
        if let Some(hook) = hook {
            hook();
        }
        Ok(())
    }

    /// #480 PG-1 fix round 2, test builds: runs, once, the hook a test set for an autostart claim
    /// that was granted and holds its key, before its first check.
    #[cfg(test)]
    fn autostart_claim_granted_for_test(&self) -> RuntimeHostResult<()> {
        let hook = lock(
            &self.autostart_claim_granted_hook_for_test,
            HostLocation::RunEmulatorAutostart,
        )?
        .take();
        if let Some(hook) = hook {
            hook();
        }
        Ok(())
    }

    /// #480 PG-1 fix round 1, test builds: runs, once, the hook a test set for an autostart claim
    /// just before it is requested.
    #[cfg(test)]
    fn before_autostart_claim_request_for_test(&self) -> RuntimeHostResult<()> {
        let hook = lock(
            &self.autostart_claim_request_hook_for_test,
            HostLocation::EnqueueEmulatorAutostart,
        )?
        .take();
        if let Some(hook) = hook {
            hook();
        }
        Ok(())
    }

    /// EMU-BIND fix 1 (0.12.28, review L2: something may have bound and prepared the instance
    /// between the poll and the grant, or during a blackout's hold, such as a person's start or
    /// self-check): on the recognition claim's key, the emulator status read once more
    /// (`MuMuManager info`, bounded; it starts nothing). `None` while a recognition is still
    /// needed (`recognition_still_needed`); `Unneeded` with the read when it no longer is, so the
    /// claim ends without closing the instance's session, preparing it or queueing a second
    /// startup package; `Unread` with the read's failure.
    fn recognition_unneeded(
        &self,
        pending: &PendingAutostart,
    ) -> RuntimeHostResult<Option<HoldEnd>> {
        match self.read_claimed_emulator(pending)? {
            ClaimedRead::Its(state)
                if self.recognition_still_needed(
                    pending.instance_id,
                    &pending.instance_alias,
                    &state,
                )? =>
            {
                Ok(None)
            }
            ClaimedRead::Its(state) => Ok(Some(HoldEnd::Unneeded(Box::new(state)))),
            // Held since that read: `held_after_last_read` ends the claim.
            ClaimedRead::Other => Ok(None),
            ClaimedRead::Unread(unread) => Ok(Some(HoldEnd::Unread(unread))),
        }
    }

    /// The last status read of a claim (`recognition_unneeded`, `watch_start_unneeded`), on its key.
    /// Since 0.12.200 (`emulator_name.rs`) with whose status it is: another emulator under the
    /// instance's number holds the instance, which the claim's next question
    /// (`automatic_start_hold`) answers. No name, even in an otherwise successful status read,
    /// cannot authorize a watch start or recognition.
    fn read_claimed_emulator(&self, pending: &PendingAutostart) -> RuntimeHostResult<ClaimedRead> {
        let detail = match self
            .execution()?
            .read_emulator_instance_state(&pending.instance_alias)
        {
            Ok(mut state) => match self.judge_emulator_state(
                pending.instance_id,
                &pending.instance_alias,
                &mut state,
            )? {
                // Since 0.12.205 (`emulator_status.rs`): its own, and then whether it is on.
                EmulatorNameVerdict::Its => {
                    self.settle_emulator_status(
                        pending.instance_id,
                        &pending.instance_alias,
                        &mut state,
                    )?;
                    return Ok(ClaimedRead::Its(state));
                }
                EmulatorNameVerdict::Other(_) => return Ok(ClaimedRead::Other),
                EmulatorNameVerdict::Unread(detail) | EmulatorNameVerdict::Unsettled(detail) => {
                    detail
                }
            },
            Err(error) => error.to_string(),
        };
        Ok(ClaimedRead::Unread(Box::new(
            self.emulator_watch_read_failure(
                &pending.instance_alias,
                HostLocation::RunEmulatorAutostart,
                detail,
            ),
        )))
    }

    /// The checks of every tick, in order: a drain or a shutdown; the renewal; an operator
    /// emulator control waiting on the instance; an instance that already runs (a daemon start's
    /// claim: its binding is no longer pending); PAUSE-AUTO (0.12.34, Alice's ruling 117 A and
    /// ruling 112): for every claim (a daemon start's, an idle wake's, the watch's restart and
    /// recognition), what holds an automatic start now (`automatic_start_hold`: the instance's own
    /// scheduling pause or, #480 PG-1, the global pause), so a claim queued before the pause began
    /// never passes it; Workflow #429
    /// R-3 (register §1.272): for every claim that would start the emulator (not a recognition),
    /// the instance's `start_emulator` in effect, so a claim requested while it was on starts
    /// nothing once it is off. The last of these checks runs just before the claim's last status
    /// read; #480 PG-1 fix round 1: after that read, `held_after_last_read` asks the hold once
    /// more, just before the Start or the recognition.
    fn autostart_hold_ends(
        &self,
        pending: &PendingAutostart,
        key: &mut HostKey,
    ) -> RuntimeHostResult<Option<HoldEnd>> {
        if self.fatal.is_shutdown_requested() || self.lifecycle_draining()? {
            return Ok(Some(HoldEnd::Interrupted));
        }
        let left_ms = key
            .token
            .expires_at_monotonic_ms()
            .saturating_sub(self.monotonic_ms()?);
        if left_ms < AUTOSTART_RENEW_BELOW_MS
            && let Err(refused) = self.renew_host_key(key, AUTOSTART_HOLD_TTL_MS)
        {
            if refused.poison_runtime || refused.error.is_fatal() {
                return Err(*refused.error);
            }
            return Ok(Some(HoldEnd::RenewalRefused(Box::new(refused))));
        }
        let superseded = !lock(&self.scheduler, HostLocation::RunEmulatorAutostart)?
            .queued_of_kind(pending.instance_id, ClaimKind::EmulatorControl)
            .is_empty();
        if superseded {
            return Ok(Some(HoldEnd::Superseded));
        }
        if !pending.watch {
            let running = lock(
                &self.registered_instances,
                HostLocation::RunEmulatorAutostart,
            )?
            .get(&pending.instance_id)
            .is_some_and(|instance| !instance.endpoint_pending());
            if running {
                return Ok(Some(HoldEnd::Running));
            }
        }
        if let Some(hold) =
            self.automatic_start_hold(&pending.instance_alias, HostLocation::RunEmulatorAutostart)?
        {
            return Ok(Some(HoldEnd::Held(hold)));
        }
        // Workflow #429 R-3: a claim that would start the emulator reads the instance's
        // `start_emulator` in effect once more; a recognition starts nothing and reads it not.
        if !pending.recognize && !self.start_emulator_in_effect(pending.instance_id)? {
            return Ok(Some(HoldEnd::StartOff));
        }
        Ok(None)
    }

    /// PAUSE-AUTO (0.12.34, Alice's ruling 117 A; WATCH-P's ruling 112): the one place where an
    /// automatic emulator start asks whether it may start the emulator of the instance `alias`
    /// now; `None`: it may. Every automatic start asks it: the configured start at daemon start
    /// before it requests its claim (`enqueue_emulator_autostart`) and on the claim's key up to
    /// just before the Start (`autostart_hold_ends`); IDLE-1's wake after `stop_emulator` before it
    /// queues its claim (`IdleView::start_held`) and on that claim's key; the emulator watch before
    /// it requests a restart or a recognition (`watch_emulator`) and on either claim's key.
    /// Two things hold it: the instance's own scheduling pause, in any stage (`draining`,
    /// `paused`, `released`, a restored one included), as `skip_reason` `instance_paused` at the
    /// pause's revision; and (#480 PG-1, 0.12.72, the owner's requirement on board #480: after
    /// "pause all" the Runtime starts no emulator by itself) the global pause, a restored one
    /// included, as `skip_reason` `global_paused` at the global pause's revision. Where both hold,
    /// the instance's own pause answers (one stable word). #429 R-7b extends this place with the
    /// player hold. An explicit emulator control (a person, an agent, Lab) never asks it. `at`
    /// names the caller's operation for a poisoned lock.
    ///
    /// #480 PG-2c fix round 2 (`contracts/scheduling-pause.md`, "Two modes"; the commit mark of
    /// the slice's ruling 7 is withdrawn): the last question, with the instance's admission guard
    /// in hand just before the provider's Start (`drive_configured_control`) or the recognition's
    /// bind (`prepare_recognized_instance`), is asked here as before PG-2c. A pause recorded after
    /// it finds the automatic start's claim lease and lists `automatic_start` in its way
    /// (`release_obstacles`, `lease_obstacle`), because that lease is there until the drive ends.
    /// This rests on three lines: `drive_configured_control` takes the admission guard (`let
    /// admission = lock(&instance_guard, ..)`) before its last question and keeps it to its end;
    /// `prepare_recognized_instance` takes it (`let admission = self.lock_admission(..)`) before
    /// its last question and drops it only after the preparation; and the lease sweep collects an
    /// expired lease only when the guard is free (`cleanup_expired_if_guard_free`: `let
    /// Some(admission) = self.try_lock_admission(..) else { return Ok(false) }`). Whoever changes
    /// one of the three changes what a pause lists in its way.
    ///
    /// #479 PERSON fix round 1 (`contracts/emulator-control.md`, "A page for a person"): a third
    /// thing holds it, after the two pauses: a person's wait of the instance or of another member
    /// of its device, as `skip_reason` `person_required` at the wait's observation (its first
    /// time), so no automatic start, an idle wake's after relief's stop included, starts the
    /// emulator of a waiting instance; its startup package waits at the routine gate in any case.
    ///
    /// Since 0.12.200 (`emulator_name.rs`), after the two pauses and before a person's wait: another
    /// emulator than the instance's own is under its number, as `skip_reason`
    /// `emulator_name_mismatch` at the time the hold began. Its endpoint is pending, and the daemon
    /// start starts what is pending: without this it would start somebody else's emulator.
    pub(super) fn automatic_start_hold(
        &self,
        alias: &str,
        at: impl Into<Location>,
    ) -> RuntimeHostResult<Option<AutomaticStartHold>> {
        self.automatic_start_hold_as(alias, at, true)
    }

    /// [`Self::automatic_start_hold`], a person's wait read into it with `person` (#479 PERSON fix
    /// round 1); without, the pauses alone: what relief's choice reads (`relief_pick`), since
    /// relief may still stop a waiting instance's emulator, whose wake the hold then keeps owed
    /// until a person's word ends the wait.
    pub(super) fn automatic_start_hold_as(
        &self,
        alias: &str,
        at: impl Into<Location>,
        person: bool,
    ) -> RuntimeHostResult<Option<AutomaticStartHold>> {
        {
            let pauses = lock(&self.scheduling_pause, at)?;
            if let Some(pause) = pauses.instance_state(alias) {
                return Ok(Some(AutomaticStartHold {
                    reason: WatchSkipReason::InstancePaused,
                    revision: pause.revision,
                }));
            }
            if let Some(pause) = pauses.global_state() {
                return Ok(Some(AutomaticStartHold {
                    reason: WatchSkipReason::GlobalPaused,
                    revision: pause.revision,
                }));
            }
        }
        if let Some(since_unix_ms) = self.other_emulator_holding_alias(alias)? {
            return Ok(Some(AutomaticStartHold {
                reason: WatchSkipReason::EmulatorNameMismatch,
                revision: since_unix_ms,
            }));
        }
        if !person {
            return Ok(None);
        }
        Ok(self
            .person_wait_holding_alias(alias)?
            .map(|since_unix_ms| AutomaticStartHold {
                reason: WatchSkipReason::PersonRequired,
                revision: since_unix_ms,
            }))
    }

    /// #480 PG-1 fix round 1 (item 3): whether a queued autostart claim of `instance_id` ends at
    /// its grant without a Start, starting, binding and preparing nothing: an automatic start of
    /// the instance is held now (`automatic_start_hold`), so the claim's first check on its key
    /// ends it (`autostart_hold_ends`). `at` names the caller's operation for a poisoned lock.
    pub(super) fn autostart_ends_at_grant(
        &self,
        instance_id: InstanceId,
        at: impl Into<Location>,
    ) -> RuntimeHostResult<bool> {
        let at = at.into();
        let alias = lock(&self.registered_instances, at)?
            .get(&instance_id)
            .map(|instance| instance.instance_alias.clone());
        match alias {
            Some(alias) => Ok(self.automatic_start_hold(&alias, at)?.is_some()),
            None => Ok(false),
        }
    }

    /// Ends a hold before its Start: the key is released, and one report line says why. A
    /// refused renewal is the start's refusal pair (EMU-BIND: a recognition's, which drives no
    /// Start, is one connection-preparation `runtime.failed` record). #405 O-2 (review M-1): an
    /// idle wake's claim that found the emulator running first queues the instance's startup
    /// package (`queue_idle_wake_startup_package`); a failure to queue it is the line's cause.
    /// EMU-BIND fix 1 (0.12.28, review L1): every line that ends a recognition carries
    /// `watch_kind` `recognize`; review L2: a recognition found unneeded on its key is
    /// `emulator_autostart_skipped` with the read's values, also a `device_state_observed` record
    /// under the instance (`record_emulator_watch`), and prepares and queues nothing. PAUSE-AUTO
    /// (0.12.34): a claim its hold met on its key is `emulator_autostart_skipped` with
    /// `skip_reason` (an idle wake's also `idle_action` `stop_emulator`, its wake owed again,
    /// `withhold_idle_wake`; a watch claim's `watch_kind`, its request given back to the watch's
    /// bound, `refund_watch_request`), recorded as well the first time of the hold's revision and
    /// start.
    fn end_autostart_hold(
        &self,
        pending: &PendingAutostart,
        key: &HostKey,
        end: HoldEnd,
    ) -> RuntimeHostResult<()> {
        let alias = pending.instance_alias.as_str();
        let kind = |line: Outcome| {
            if pending.recognize {
                line.watch_kind(WatchKind::Recognize)
            } else {
                line
            }
        };
        let mut recorded = false;
        let line = match end {
            HoldEnd::Interrupted => {
                kind(Outcome::new(HostCode::EmulatorAutostartInterrupted).alias(alias))
            }
            HoldEnd::Superseded => {
                kind(Outcome::new(HostCode::EmulatorAutostartSuperseded).alias(alias))
            }
            HoldEnd::Unneeded(state) => {
                recorded = true;
                Outcome::new(HostCode::EmulatorAutostartSkipped)
                    .alias(alias)
                    .watch_kind(WatchKind::Recognize)
                    .process_started(state.process_started)
                    .android_started(state.android_started)
                    .adb_port_present(state.adb_port.is_some())
            }
            HoldEnd::Running if pending.idle_wake => {
                match self.queue_idle_wake_startup_package(pending, key) {
                    Ok(()) => Outcome::new(HostCode::EmulatorAutostartSkipped).alias(alias),
                    Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                        return Err(*failure.error);
                    }
                    Err(failure) => Outcome::new(HostCode::EmulatorAutostartFailed)
                        .alias(alias)
                        .caused_by(failure.error.outcome()),
                }
            }
            HoldEnd::Running => Outcome::new(HostCode::EmulatorAutostartSkipped).alias(alias),
            HoldEnd::Held(hold) => {
                let start = if pending.idle_wake {
                    // The wake was not carried out: the instance owes it again, before the key
                    // is free for the next idle check.
                    self.withhold_idle_wake(pending.instance_id, alias)?;
                    SkippedStart::IdleWake
                } else if pending.watch {
                    // The watch's restart (R3) or recognition (EMU-BIND): the same memory as its
                    // skip before a request, and the request it counted is given back to its
                    // bound, since nothing was started or recognized.
                    let watch_kind = if pending.recognize {
                        WatchKind::Recognize
                    } else {
                        WatchKind::Restart
                    };
                    self.refund_watch_request(watch_kind, pending.instance_id)?;
                    SkippedStart::Watch(watch_kind)
                } else {
                    SkippedStart::DaemonStart
                };
                recorded = self.first_start_skip(start, pending.instance_id, hold)?;
                start_skip_outcome(start, alias, hold.reason)
            }
            // Workflow #429 R-3 (register §1.272): the start the value in effect no longer asks
            // for. An idle wake's is spent, not owed again (the woken instance is active again
            // once it is free, its emulator left as it is); the watch's restart gives its place in
            // the bound back. Recorded each time: the claim ends here once.
            HoldEnd::StartOff => {
                let start = if pending.idle_wake {
                    SkippedStart::IdleWake
                } else if pending.watch {
                    self.refund_watch_request(WatchKind::Restart, pending.instance_id)?;
                    SkippedStart::Watch(WatchKind::Restart)
                } else {
                    SkippedStart::DaemonStart
                };
                recorded = true;
                start_skip_outcome(start, alias, WatchSkipReason::StartEmulatorOff)
            }
            HoldEnd::Unread(cause) => kind(
                Outcome::new(HostCode::EmulatorAutostartFailed)
                    .alias(alias)
                    .caused_by(*cause),
            ),
            HoldEnd::RenewalRefused(refused) => {
                let code = refused.error.projection().code;
                let mut error =
                    RuntimeHostError::request(code, HostLocation::RunEmulatorAutostart, code);
                error.lifecycle.instance_id = Some(pending.instance_id);
                // EMU-BIND: a recognition drives no Start, so it records no start intent.
                let cause = if pending.recognize {
                    self.append_lifecycle_failure(
                        RuntimeLifecycleFailureStage::ConnectionPreparation,
                        RuntimeLifecycleFailure::Host(&error),
                        self.autostart_links(pending, key)?,
                        None,
                    )?;
                    error.outcome()
                } else {
                    self.refuse_autostart(pending, key, error)?.error.outcome()
                };
                kind(
                    Outcome::new(HostCode::EmulatorAutostartFailed)
                        .alias(alias)
                        .caused_by(cause),
                )
            }
        };
        self.release_host_key(key)?;
        if recorded {
            return self.record_emulator_watch(pending.instance_id, line);
        }
        self.report_emulator_autostart(line)
    }

    /// #405 O-2 (0.12.25, review M-1): an idle wake's claim that found the emulator already
    /// running (a restart came while the woken instance's startup package waited in memory, or a
    /// person started the emulator meanwhile) queues the instance's startup package once, through
    /// the path a wake's own startup package takes: its scheduling intent under the claim's links
    /// (`prepare_startup_package`), then its claim (`schedule_startup_package`, which cancels a
    /// still-queued one), queued while this claim still holds the key, so the instance stays held
    /// until the package has run; behind a pause or an install hold it waits queued as every
    /// startup claim does. An instance without a startup package queues nothing.
    fn queue_idle_wake_startup_package(
        &self,
        pending: &PendingAutostart,
        key: &HostKey,
    ) -> Result<(), RequestFailure> {
        let resolved = self.resolve_instance(&pending.instance_alias)?;
        let links = self.autostart_links(pending, key)?;
        let package = self.prepare_startup_package(&resolved, links, key.request.request_id())?;
        self.schedule_startup_package(package).map(|_| ())
    }

    /// P3: no internet access was reported in time. The start is refused with the existing
    /// failure pair (`emulator_autostart_network_unready`, with the wait), the key is released,
    /// and the refusal is the report line.
    fn refuse_autostart_network(
        &self,
        pending: &PendingAutostart,
        key: &HostKey,
        waited_ms: u64,
    ) -> RuntimeHostResult<()> {
        let alias = pending.instance_alias.as_str();
        let mut error = RuntimeHostError::request(
            HostCode::EmulatorAutostartNetworkUnready,
            HostLocation::RunEmulatorAutostart,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| outcome.alias(alias).elapsed_ms(waited_ms));
        error.lifecycle.instance_id = Some(pending.instance_id);
        let failure = self.refuse_autostart(pending, key, error)?;
        self.release_host_key(key)?;
        self.report_emulator_autostart(failure.error.outcome())
    }

    /// The start's intent and the existing refusal pair under the claim's links; returns the
    /// recorded failure. Only a failure the Runtime does not survive is the error.
    fn refuse_autostart(
        &self,
        pending: &PendingAutostart,
        key: &HostKey,
        error: RuntimeHostError,
    ) -> RuntimeHostResult<RequestFailure> {
        let links = self.autostart_links(pending, key)?;
        let failure = self.refuse_configured_start(links, error);
        if failure.poison_runtime || failure.error.is_fatal() {
            return Err(*failure.error);
        }
        Ok(failure)
    }

    /// The claim's request links on its instance.
    fn autostart_links(
        &self,
        pending: &PendingAutostart,
        key: &HostKey,
    ) -> RuntimeHostResult<EventLinksDraft> {
        let validated = key.request.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                HostLocation::RunEmulatorAutostart,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        Ok(self
            .events
            .request_links(&validated, Some(pending.instance_id), None, None))
    }

    /// H-5 Start path: H-4's start on the claim's own key (`drive_configured_start`), then one
    /// report line: started when the backend self-check after the start passes, the preparation
    /// failure when it does not (the ladder it admitted holds the key), or the failure that ended
    /// the start. #480 PG-1 fix round 2: a start the hold held just before its provider Start ends
    /// as a hold on its key does (`end_autostart_hold`, `HoldEnd::Held`).
    fn drive_autostart(&self, pending: &PendingAutostart, key: HostKey) -> RuntimeHostResult<()> {
        let alias = pending.instance_alias.as_str();
        let claim = key.request.clone();
        let validated = claim.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                HostLocation::RunEmulatorAutostart,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let links = self
            .events
            .request_links(&validated, Some(pending.instance_id), None, None);
        let resolved = match self.resolve_instance(alias) {
            Ok(resolved) => resolved,
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                return Err(*failure.error);
            }
            Err(failure) => {
                self.release_host_key(&key)?;
                return self.report_emulator_autostart(
                    Outcome::new(HostCode::EmulatorAutostartFailed)
                        .alias(alias)
                        .caused_by(failure.error.outcome()),
                );
            }
        };
        let started = self.drive_configured_start(&validated, &resolved, links, key, pending.watch);
        // #486 ASLEEP-1 (register §1.497, ruling 6): an idle wake's start drove the emulator's
        // Start, so the wake is one the idle check must see answered by a scheduled run admitted
        // on the instance before it stops that emulator again.
        if pending.idle_wake && matches!(started, Ok(KeyedStart::Driven)) {
            lock(&self.idle, HostLocation::RunEmulatorAutostart)?.wake_started_emulator(alias);
        }
        let line = match started {
            Ok(KeyedStart::Held { key, hold }) => {
                return self.end_autostart_hold(pending, &key, HoldEnd::Held(hold));
            }
            Ok(KeyedStart::Driven) if self.backend_selfcheck_passed(pending.instance_id)? => {
                Outcome::new(HostCode::EmulatorAutostartStarted).alias(alias)
            }
            Ok(KeyedStart::Driven) => {
                Outcome::new(HostCode::EmulatorAutostartPreparationFailed).alias(alias)
            }
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                return Err(*failure.error);
            }
            Err(failure) => Outcome::new(HostCode::EmulatorAutostartFailed)
                .alias(alias)
                .caused_by(failure.error.outcome()),
        };
        self.report_emulator_autostart(line)
    }

    /// emu-watch: before the Start of the watch's claim, the emulator status read once
    /// (`MuMuManager info`, bounded; it never starts anything): `Running` when the emulator
    /// process runs (a person or an operator control started it meanwhile), `Unread` when the
    /// read fails, `Start` when the emulator is stopped. A daemon start's claim reads nothing
    /// here. EMU-BIND (0.12.28): `Recognize` instead of `Running` when the emulator runs with
    /// Android and an ADB port while the Runtime holds the endpoint pending or bound to another
    /// port (the gap a skipped watch or idle-wake claim left open).
    fn watch_start_unneeded(&self, pending: &PendingAutostart) -> RuntimeHostResult<WatchRead> {
        if !pending.watch {
            return Ok(WatchRead::Start);
        }
        match self.read_claimed_emulator(pending)? {
            ClaimedRead::Its(state) if self.needs_recognition(pending.instance_id, &state)? => {
                Ok(WatchRead::Recognize)
            }
            ClaimedRead::Its(state) if state.process_started => {
                Ok(WatchRead::End(HoldEnd::Running))
            }
            // Held since that read: `held_after_last_read` ends the claim before its Start.
            ClaimedRead::Its(_) | ClaimedRead::Other => Ok(WatchRead::Start),
            ClaimedRead::Unread(unread) => Ok(WatchRead::End(HoldEnd::Unread(unread))),
        }
    }

    /// EMU-BIND (0.12.28): the recognition of a running emulator on the claim's own `key`, which
    /// never launches or stops it: the key renewed to the hold's TTL (a refusal ends the hold as
    /// a recognition's), then `recognize_on_key`, then one report line:
    /// `emulator_autostart_recognized` (`watch_kind` `recognize`; EMU-HANG H4, since 0.12.139,
    /// `emulator_autostart_skipped` before) when the self-check passed,
    /// `emulator_autostart_preparation_failed` (`watch_kind` `recognize`) when it did not (the
    /// preparation recorded the failing step on this instance; a ladder it admitted holds the
    /// key), or `emulator_autostart_failed` (`watch_kind` `recognize`, since 0.12.28) with the
    /// failure that ended it. Only a failure the Runtime does not survive is returned. #480 PG-1
    /// fix round 2: a recognition the hold held once it had the instance's admission guard ends
    /// as a hold on the key of the claim it was requested as does (`end_autostart_hold`,
    /// `HoldEnd::Held`: a routed watch restart's request given back to the restart bound).
    fn drive_recognition(
        &self,
        pending: &PendingAutostart,
        mut key: HostKey,
    ) -> RuntimeHostResult<()> {
        let requested = pending;
        // EMU-BIND fix 1 (0.12.28, review L1): a recognition routed from a watch claim or an idle
        // wake's ends as one too (its lines carry `watch_kind` `recognize`, and a refused renewal
        // records no start intent: it drives no Start).
        let routed;
        let pending = if pending.recognize {
            pending
        } else {
            routed = PendingAutostart {
                recognize: true,
                ..pending.clone()
            };
            &routed
        };
        let alias = pending.instance_alias.as_str();
        if let Err(refused) = self.renew_host_key(&mut key, AUTOSTART_HOLD_TTL_MS) {
            if refused.poison_runtime || refused.error.is_fatal() {
                return Err(*refused.error);
            }
            return self.end_autostart_hold(
                pending,
                &key,
                HoldEnd::RenewalRefused(Box::new(refused)),
            );
        }
        let line = match self.recognize_on_key(pending, key) {
            Ok(KeyedStart::Held { key, hold }) => {
                return self.end_autostart_hold(requested, &key, HoldEnd::Held(hold));
            }
            // EMU-HANG H4: a recognition that ran and passed has a code of its own.
            Ok(KeyedStart::Driven) if self.backend_selfcheck_passed(pending.instance_id)? => {
                Outcome::new(HostCode::EmulatorAutostartRecognized)
                    .alias(alias)
                    .watch_kind(WatchKind::Recognize)
            }
            Ok(KeyedStart::Driven) => Outcome::new(HostCode::EmulatorAutostartPreparationFailed)
                .alias(alias)
                .watch_kind(WatchKind::Recognize),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                return Err(*failure.error);
            }
            Err(failure) => Outcome::new(HostCode::EmulatorAutostartFailed)
                .alias(alias)
                .watch_kind(WatchKind::Recognize)
                .caused_by(failure.error.outcome()),
        };
        self.report_emulator_autostart(line)
    }

    /// EMU-BIND: on the claim's `key`, the preparation of a self-check (#411 A48,
    /// `prepare_recognized_instance`: the emulator status read, the reported port bound with
    /// `runtime.instance_bound`, the ADB baseline, `device.connected`, the opens), then the hold's
    /// end as after a start (`end_emulator_control_hold`): once the endpoint is bound, the
    /// instance's startup package is queued and takes the key through the gate, or waits behind
    /// the ladder a failed preparation admitted; an endpoint still pending queues none and the key
    /// goes to that ladder or is released. The error is a failure that ended the key. #480 PG-1
    /// fix round 2: a preparation the hold held once it had the instance's admission guard
    /// (`RecognitionPreparation::Held`) did nothing; the key comes back (`KeyedStart::Held`).
    fn recognize_on_key(
        &self,
        pending: &PendingAutostart,
        key: HostKey,
    ) -> Result<KeyedStart, RequestFailure> {
        let claim = key.request.clone();
        let validated = claim.validate().map_err(|_| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                HostLocation::RunEmulatorAutostart,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })?;
        let links = self
            .events
            .request_links(&validated, Some(pending.instance_id), None, None);
        let ladder = match self.prepare_recognized_instance(
            &pending.instance_alias,
            pending.instance_id,
            links.clone(),
            &key,
        ) {
            Ok(RecognitionPreparation::Held(hold)) => {
                return Ok(KeyedStart::Held {
                    key: Box::new(key),
                    hold,
                });
            }
            Ok(RecognitionPreparation::Ran(ladder)) => Ok(ladder.map(|ladder| *ladder)),
            Err(failure) => Err(failure),
        };
        let prepared = ladder.and_then(|ladder| {
            let resolved = self.resolve_instance(&pending.instance_alias)?;
            let startup_package = if resolved.endpoint_pending() {
                None
            } else {
                self.prepare_startup_package(&resolved, links, key.request.request_id())?
            };
            Ok((startup_package, ladder))
        });
        let ended = prepared.and_then(|(startup_package, ladder)| {
            self.end_emulator_control_hold(&validated, &key, startup_package, ladder)
        });
        match ended {
            Ok(_) => Ok(KeyedStart::Driven),
            Err(failure) => {
                Err(self.cleanup_composite_failure(key.token, key.connection_id, failure))
            }
        }
    }

    /// P3: the operating system's connectivity status, read once (a test build may script it).
    fn read_network_connectivity(&self) -> NetworkConnectivity {
        #[cfg(test)]
        if let Some(read) = &self.network_connectivity_for_test {
            return read();
        }
        actingcommand_host_metrics::network_connectivity()
    }

    /// #503 MEM (register §1.556): the start gate, asked at every tick by the claim that holds the
    /// start turn, before the last checks and the Start; `true` when the Start may go on. #503
    /// MEM-3: a caller of the one gate function (`start_gate`), which changes nothing it reads,
    /// records or orders. Held, the claim keeps the turn and its key and the caller ticks on.
    /// Workflow #511 HOSTDESK-2: first, where the emulator host program runs
    /// (`host_placement_holds`, with the claim's `placement` reads): a danger state holds the claim
    /// as the gate does, before the gate is asked. HOSTDESK-3: once both let the claim go on, the
    /// host program is placed on the setting's desktop (`place_emulator_host`), which holds
    /// nothing; a recognition starts nothing and places nothing. EMU-HANG H8: held there, the claim
    /// is no longer one the gate holds short (`StartGateMemory::holder_short` cleared), so a rung
    /// stays behind it; #503 MEM-5: nor one that waits for physical memory.
    fn start_gate_open(
        &self,
        pending: &PendingAutostart,
        reads: &mut GateReads,
        placement: &mut PlacementReads,
    ) -> RuntimeHostResult<bool> {
        if self
            .host_placement_holds(pending.instance_id, &pending.instance_alias, placement)?
            .is_some()
        {
            self.autostart_turn(|turn| {
                turn.gate.holder_short = None;
                turn.gate.holder_waits_memory = false;
            })?;
            return Ok(false);
        }
        let open = self
            .start_gate(GateAsker::claim(pending), GateTurn::Holder, reads)?
            .0
            == GateVerdict::Open;
        if open && !pending.recognize {
            self.place_emulator_host(pending.instance_id, &pending.instance_alias, true)?;
        }
        Ok(open)
    }

    /// #503 MEM (register §1.556) and #503 MEM-3 (register §1.573, ruling 1): the start gate, the
    /// one function every asker calls. It reads `emulator_control.start_commit_reserve_bytes` and
    /// `.start_spacing_ms` in effect where they are declared, and the host's commit when `reads`
    /// says a read is due (at once and then every 5 s for a claim; none while the reserve is 0); a
    /// failed read holds nothing. What the gate tells a person is recorded here, under the asker.
    /// A claim is held, after the headroom and before the spacing, while a rung's Start is under
    /// way (fix round 1). For the ladder's rung (`GateTurn::Rung`), first and again under the
    /// turn's lock: held while an automatic start holds the turn or another rung's Start is under
    /// way (nothing read, nothing recorded); a pass sets the mark that its Start is under way under
    /// that lock and answers it with its guard (`RungStartMark`), made before anything else can
    /// fail; the pass stamps nothing (the rung's Start stamps the spacing where it returns, as every
    /// Start does). The mark is the second member, for a rung's pass only. A test build without the
    /// commit seam consults no gate. EMU-HANG H3: an asker whose own Stop frees an emulator's commit
    /// (`GateAsker::own_stop`) is decided with `emulator_control.start_ramp_reserve_bytes` in
    /// effect as its credit (`StartGateMemory::decide`), and a pass by it (`Credited`) marks its
    /// Start under way as any rung's pass does. EMU-HANG H8: the keys are read first, so that such
    /// a rung with a credit above 0 is not held behind a holder of the turn the gate held short at
    /// its latest ask (`AutostartTurn::rung_behind`), in either look; its pass only by the credit
    /// then names that holder (`GateVerdict::Credited`'s `overtaken`). The holder's own ask sets or
    /// clears `StartGateMemory::holder_short` by its verdict under the same lock as the verdict,
    /// so a holder that passes is behind no rung's look from that moment. #503 MEM-5: a claim the
    /// commit and the spacing let go on is then asked for the host's physical memory
    /// (`StartGateMemory::decide_memory`, under the same lock, with the claim's own reads), and
    /// `StartGateMemory::holder_waits_memory` is set or cleared by that verdict, so no rung is held
    /// behind a claim that waits for it; a rung is not asked for it.
    fn start_gate(
        &self,
        asker: GateAsker<'_>,
        turn: GateTurn,
        reads: &mut GateReads,
    ) -> RuntimeHostResult<(GateVerdict, Option<RungStartMark<'_>>)> {
        #[cfg(test)]
        if self.commit_sample_for_test.is_none() {
            return Ok((GateVerdict::Open, None));
        }
        let rung = turn == GateTurn::Rung;
        let settings = self.emulator_start_gate_settings()?;
        let credit_bytes = if asker.own_stop {
            settings.ramp_reserve_bytes
        } else {
            0
        };
        let counts_own_stop = credit_bytes > 0;
        if rung
            && let Some(behind) = self.autostart_turn(|held| held.rung_behind(counts_own_stop))?
        {
            return Ok((behind, None));
        }
        let now_ms = self.monotonic_ms()?;
        let mut fresh = false;
        let commit = &mut reads.commit;
        if settings.commit_reserve_bytes == 0 {
            *commit = CommitReads::default();
        } else if commit.next_read_ms.is_none_or(|next| now_ms >= next) {
            commit.next_read_ms = Some(now_ms.saturating_add(COMMIT_READ_INTERVAL_MS));
            commit.latest = Some(match self.read_commit() {
                Ok(sample) => CommitRead::Sample(sample),
                Err(code) => CommitRead::Failed(code),
            });
            fresh = true;
        }
        let latest = commit.latest;
        // #503 MEM-5: a claim's alone; the ladder's rung is not asked for physical memory.
        let memory = &mut reads.memory;
        if !rung {
            self.read_gate_memory(now_ms, settings, memory);
        }
        let (verdict, note, memory_note) = self.autostart_turn(|held| {
            if rung && let Some(behind) = held.rung_behind(counts_own_stop) {
                return (behind, None, None);
            }
            let (mut verdict, note) = held.gate.decide(
                now_ms,
                settings,
                asker.instance_id,
                latest,
                fresh,
                credit_bytes,
            );
            let mut memory_note = None;
            if rung {
                if verdict.passes() {
                    held.gate.rung_starting = Some(asker.instance_id);
                }
                // EMU-HANG H8: past `rung_behind`, a holder of the turn is one held short, or
                // (#503 MEM-5) one that waits for physical memory.
                if let GateVerdict::Credited { overtaken, .. } = &mut verdict {
                    *overtaken = held.holder;
                }
            } else {
                if verdict == GateVerdict::Open {
                    (verdict, memory_note) = held.gate.decide_memory(now_ms, settings, memory);
                }
                // EMU-HANG H8: the holder's verdict, under the verdict's own lock.
                held.gate.holder_short =
                    matches!(verdict, GateVerdict::Short { .. }).then_some(asker.instance_id);
                held.gate.holder_waits_memory = verdict == GateVerdict::MemoryShort;
            }
            (verdict, note, memory_note)
        })?;
        // #503 MEM-3 fix round 1: the mark set at the pass has its guard at once, so every way out
        // from here on clears it.
        let mark = if rung && verdict.passes() {
            Some(RungStartMark {
                shared: self,
                instance_id: asker.instance_id,
            })
        } else {
            None
        };
        for note in [note, memory_note].into_iter().flatten() {
            self.record_start_gate(asker, settings, note)?;
        }
        Ok((verdict, mark))
    }

    /// #503 MEM-5: the claim's read of the host's physical memory, when `reads` says one is due (at
    /// once and then every 5 s, as the commit's); none, and what was read forgotten, while
    /// `emulator_control.start_memory_reserve_bytes` is 0. A test build without its seam reads
    /// none.
    fn read_gate_memory(
        &self,
        now_ms: u64,
        settings: EmulatorStartGateConfig,
        reads: &mut MemoryReads,
    ) {
        #[cfg(test)]
        if self.physical_memory_for_test.is_none() {
            return;
        }
        if settings.memory_reserve_bytes == 0 {
            *reads = MemoryReads::default();
        } else if reads.next_read_ms.is_none_or(|next| now_ms >= next) {
            reads.next_read_ms = Some(now_ms.saturating_add(COMMIT_READ_INTERVAL_MS));
            reads.latest = Some(match self.read_physical_memory() {
                Ok(sample) => MemoryRead::Sample(sample),
                Err(code) => MemoryRead::Failed(code),
            });
        }
    }

    /// #503 MEM-3 (register §1.573, rulings 1, 2 and 4): the ladder's emulator-restart rung asks
    /// the start gate once for the Start of `alias` (`instance_id`), through the one gate function
    /// (`start_gate`, `GateTurn::Rung`), with a read of its own. `Pass` when the Start may go on,
    /// with the mark of its Start under way (fix round 1: the rung keeps it until its Start has
    /// returned; nothing is stamped at the pass); otherwise `Held` with the outcome of what held
    /// it: `recovery_emulator_start_commit_short` (the read and the reserve) when the available
    /// commit is below the reserve, `recovery_emulator_start_behind_another` when an automatic
    /// start holds the turn or another rung's Start is under way (no `retry_after_ms`), or the
    /// spacing has not passed (`retry_after_ms`). Workflow #511 HOSTDESK-2: first, where the
    /// emulator host program runs (`host_placement_holds`, a read of its own): a danger state holds
    /// the rung with its outcome (`emulator_autostart_host_split` or `_misplaced`), before the gate
    /// is asked. EMU-HANG H3 (the coordinator's rulings of 12-06): `own_stop`, the rung asks before
    /// its Stop with its emulator read running, so its Stop frees what its Start takes; a pass only
    /// that credit allowed (`Credited`) is a `Pass` all the same and records
    /// `recovery_emulator_start_stop_credited` (`record_rung_start_credited`). Held, the outcome is
    /// what it is without the credit. EMU-HANG H8 (the coordinator's rulings of 12-07): with a
    /// credit above 0 the rung is not held behind a holder of the turn the gate held short at its
    /// latest ask (`start_gate`); a pass only the credit allowed then names it on that record
    /// (`commit_stop_credit_overtaken_alias`), a pass the read allowed by itself tells nothing
    /// more, and a rung held there is held by what holds it (the read, the spacing, another
    /// rung's Start under way).
    pub(super) fn rung_start_gate(
        &self,
        instance_id: InstanceId,
        alias: &str,
        own_stop: bool,
    ) -> RuntimeHostResult<RungGate<'_>> {
        if let Some(held) =
            self.host_placement_holds(instance_id, alias, &mut PlacementReads::default())?
        {
            return Ok(RungGate::Held(held));
        }
        let asker = GateAsker {
            instance_id,
            alias,
            idle_wake: false,
            own_stop,
        };
        let (verdict, mark) = self.start_gate(asker, GateTurn::Rung, &mut GateReads::default())?;
        let held = match verdict {
            GateVerdict::Open => {
                // Workflow #511 HOSTDESK-3: the pass places the host program on the setting's
                // desktop, which holds nothing (an emulator still running leaves it untouched).
                self.place_emulator_host(instance_id, alias, true)?;
                return Ok(RungGate::Pass(mark));
            }
            GateVerdict::Credited {
                sample,
                reserve_bytes,
                ramp,
                credit_bytes,
                overtaken,
            } => {
                let mut outcome = with_ramp_share(
                    Outcome::new(HostCode::RecoveryEmulatorStartStopCredited)
                        .alias(alias)
                        .commit_available_bytes(sample.available_bytes)
                        .commit_limit_bytes(sample.limit_bytes)
                        .commit_reserve_bytes(reserve_bytes)
                        .commit_stop_credit_bytes(credit_bytes),
                    ramp,
                );
                if let Some(holder) = overtaken {
                    // EMU-HANG H8: the holder of the turn this pass went ahead of, by its alias.
                    let holder_alias =
                        lock(&self.registered_instances, HostLocation::RunRecoveryLadder)?
                            .get(&holder)
                            .map(|instance| instance.instance_alias.clone());
                    if let Some(holder_alias) = holder_alias {
                        outcome = outcome.commit_stop_credit_overtaken_alias(holder_alias);
                    }
                }
                self.record_rung_start_credited(instance_id, outcome)?;
                self.place_emulator_host(instance_id, alias, true)?;
                return Ok(RungGate::Pass(mark));
            }
            GateVerdict::Short {
                sample,
                reserve_bytes,
                ramp,
            } => with_ramp_share(
                Outcome::new(HostCode::RecoveryEmulatorStartCommitShort)
                    .commit_available_bytes(sample.available_bytes)
                    .commit_limit_bytes(sample.limit_bytes)
                    .commit_reserve_bytes(reserve_bytes),
                ramp,
            ),
            GateVerdict::Spacing { retry_after_ms } => {
                Outcome::new(HostCode::RecoveryEmulatorStartBehindAnother)
                    .retry_after_ms(retry_after_ms)
            }
            // #503 MEM-5: `MemoryShort` holds an automatic start's claim alone; no rung is asked.
            GateVerdict::Turn | GateVerdict::RungStarting | GateVerdict::MemoryShort => {
                Outcome::new(HostCode::RecoveryEmulatorStartBehindAnother)
            }
        };
        Ok(RungGate::Held(held))
    }

    /// EMU-HANG H3: `recovery_emulator_start_stop_credited` (`outcome`), the rung's pass that only
    /// the commit its own Stop frees allowed: a `runtime.failed` record at info under the instance
    /// (fresh system links, as the gate's own records: no record of the ladder's request) and the
    /// same report line.
    fn record_rung_start_credited(
        &self,
        instance_id: InstanceId,
        outcome: Outcome,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::RunRecoveryLadder;
        let links = self
            .events
            .system_links()?
            .with_instance_id(self.events.issuer().issue_registered_instance(instance_id));
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new("recovery_ladder", at, "runtime_host", at.as_str()),
                AuditInput::new(),
            ),
        )?;
        self.report_emulator_autostart(outcome)
    }

    /// EMU-HANG H3: whether the emulator of `instance_id` reads running as the Runtime's registry
    /// holds its latest reading (`on`); `false` when it reads stopped or unknown, or the instance is
    /// not registered. Nothing is asked of the vendor.
    pub(super) fn emulator_reads_running(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<bool> {
        Ok(
            lock(&self.registered_instances, HostLocation::RunRecoveryLadder)?
                .get(&instance_id)
                .is_some_and(|record| {
                    matches!(
                        record.emulator_state,
                        actingcommand_contract::EmulatorRunningState::On { .. }
                    )
                }),
        )
    }

    /// #503 MEM: what the start gate tells a person, as a `runtime.failed` record under the
    /// instance's links (fresh system links, not the claim's request: the gate's record is no
    /// record of the start, so a start a pause then holds still records none of its own; its
    /// severity the code's category) and the same report line. #503 MEM-3: under the asker, a
    /// claim's instance or the ladder rung's.
    fn record_start_gate(
        &self,
        asker: GateAsker<'_>,
        settings: EmulatorStartGateConfig,
        note: GateNote,
    ) -> RuntimeHostResult<()> {
        let alias = asker.alias;
        let reserve_bytes = settings.commit_reserve_bytes;
        let (severity, outcome) = match note {
            GateNote::Short { sample, ramp } => {
                let outcome = with_ramp_share(
                    Outcome::new(HostCode::EmulatorAutostartCommitShort)
                        .alias(alias)
                        .commit_available_bytes(sample.available_bytes)
                        .commit_limit_bytes(sample.limit_bytes)
                        .commit_reserve_bytes(reserve_bytes),
                    ramp,
                );
                let outcome = if asker.idle_wake {
                    outcome.idle_action(IdleAction::StopEmulator.as_str())
                } else {
                    outcome
                };
                (EventSeverity::Warning, outcome)
            }
            GateNote::Ready {
                elapsed_ms,
                sample,
                ramp,
            } => (
                EventSeverity::Info,
                with_ramp_share(
                    Outcome::new(HostCode::EmulatorAutostartCommitReady)
                        .alias(alias)
                        .elapsed_ms(elapsed_ms)
                        .commit_available_bytes(sample.available_bytes)
                        .commit_limit_bytes(sample.limit_bytes)
                        .commit_reserve_bytes(reserve_bytes),
                    ramp,
                ),
            ),
            GateNote::Unknown(code) => (
                EventSeverity::Warning,
                Outcome::new(HostCode::EmulatorAutostartCommitUnknown)
                    .alias(alias)
                    .failure_code(code)
                    .commit_reserve_bytes(reserve_bytes),
            ),
            GateNote::MemoryShort { sample } => {
                let outcome = Outcome::new(HostCode::EmulatorAutostartMemoryShort)
                    .alias(alias)
                    .memory_available_bytes(sample.available_bytes)
                    .memory_total_bytes(sample.total_bytes)
                    .memory_reserve_bytes(settings.memory_reserve_bytes);
                let outcome = if asker.idle_wake {
                    outcome.idle_action(IdleAction::StopEmulator.as_str())
                } else {
                    outcome
                };
                (EventSeverity::Warning, outcome)
            }
            GateNote::MemoryReady { elapsed_ms, sample } => (
                EventSeverity::Info,
                Outcome::new(HostCode::EmulatorAutostartMemoryReady)
                    .alias(alias)
                    .elapsed_ms(elapsed_ms)
                    .memory_available_bytes(sample.available_bytes)
                    .memory_total_bytes(sample.total_bytes)
                    .memory_reserve_bytes(settings.memory_reserve_bytes),
            ),
            GateNote::MemoryWaitedOut { elapsed_ms, sample } => (
                EventSeverity::Warning,
                Outcome::new(HostCode::EmulatorAutostartMemoryWaitedOut)
                    .alias(alias)
                    .elapsed_ms(elapsed_ms)
                    .memory_available_bytes(sample.available_bytes)
                    .memory_total_bytes(sample.total_bytes)
                    .memory_reserve_bytes(settings.memory_reserve_bytes),
            ),
            // #503 MEM-5: the read's own code says it; no gate code stands for it.
            GateNote::MemoryUnread(code) => (EventSeverity::Error, Outcome::new(code)),
        };
        let at = HostLocation::RunEmulatorAutostart;
        let links = self.events.system_links()?.with_instance_id(
            self.events
                .issuer()
                .issue_registered_instance(asker.instance_id),
        );
        self.append_event_raw(
            severity,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new("emulator_autostart", at, "runtime_host", at.as_str()),
                AuditInput::new(),
            ),
        )?;
        self.report_emulator_autostart(outcome)
    }

    /// #503 MEM: the host's commit, read once (a test build reads its seam). #503 MEM-R: relief
    /// reads it with this one function too.
    pub(super) fn read_commit(&self) -> Result<CommitSample, Code> {
        #[cfg(test)]
        if let Some(read) = &self.commit_sample_for_test {
            return read();
        }
        actingcommand_host_metrics::sample_commit()
    }

    /// #503 MEM-5: the host's physical memory, read once by the sample the capture frame stores
    /// budget from (a test build reads its seam).
    fn read_physical_memory(&self) -> Result<PhysicalMemorySample, Code> {
        #[cfg(test)]
        if let Some(read) = &self.physical_memory_for_test {
            return read();
        }
        actingcommand_host_metrics::sample_physical_memory()
    }

    /// #503 MEM: an emulator Start of any kind (an automatic start's, a person's, an agent's or the
    /// Lab's, a restart's Start phase, the ladder's restart rung) returned from the provider now:
    /// the automatic starts' spacing counts from here. Called where every Start meets the provider
    /// (`perform_control_phase`), whatever the Start's result. #503 MEM-3 fix round 1 (register
    /// §1.573, ruling 1): a Start of `instance_id` whose emulator-restart rung holds the mark of its
    /// Start under way clears that mark here, under the same lock as the stamp, so that from this
    /// moment the spacing holds what the mark held. While the mark is set the rung holds the
    /// instance's admission guard, so no other Start of the instance can return meanwhile. A test
    /// build without the commit seam stamps nothing (and sets no mark). #503 MEM-4: the emulator
    /// of `instance_id` counts among those just started from here (`StartGateMemory::ramping`),
    /// whatever the Start's result, as the spacing counts from it.
    pub(super) fn note_emulator_start_returned(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        #[cfg(test)]
        if self.commit_sample_for_test.is_none() {
            return Ok(());
        }
        let now_ms = self.monotonic_ms()?;
        self.autostart_turn(|turn| {
            turn.gate.start_returned(instance_id, now_ms);
            if turn.gate.rung_starting == Some(instance_id) {
                turn.gate.rung_starting = None;
            }
        })
    }

    /// #503 MEM-4: an emulator Stop of any kind of `instance_id` (a person's, an agent's or the
    /// Lab's, a restart's Stop phase, the ladder's restart rung's, an idle action's or relief's)
    /// returned the emulator stopped now: it counts no more among those just started. Called where
    /// every Stop returns from the provider (`perform_control_phase`), for a Stop that returned the
    /// emulator stopped only (the coordinator's ruling of 12-02: a failed Stop leaves its emulator
    /// counted to the window's end). A test build without the commit seam notes nothing.
    pub(super) fn note_emulator_stop_returned(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        #[cfg(test)]
        if self.commit_sample_for_test.is_none() {
            return Ok(());
        }
        self.autostart_turn(|turn| turn.gate.stop_returned(instance_id))
    }

    /// #503 MEM, test builds: when the latest emulator Start returned, as the spacing reads it.
    #[cfg(test)]
    pub(super) fn emulator_start_returned_ms(&self) -> RuntimeHostResult<Option<u64>> {
        self.autostart_turn(|turn| turn.gate.last_start_returned_ms)
    }

    /// #503 MEM-3 fix round 1, test builds: runs, once, the hook a test set for the ladder's
    /// emulator-restart rung's next control `action`, just before the rung drives it (on the
    /// ladder's worker, which holds the instance's key and admission guard, and the mark of its
    /// Start under way when it passed the gate). The turn's lock is not held while it runs.
    #[cfg(test)]
    pub(super) fn before_rung_control_for_test(
        &self,
        action: actingcommand_contract::EmulatorInstanceAction,
    ) -> RuntimeHostResult<()> {
        let hook = self.autostart_turn(|turn| {
            turn.rung_control_hook
                .take_if(|(awaited, _)| *awaited == action)
        })?;
        if let Some((_, hook)) = hook {
            hook();
        }
        Ok(())
    }
}

#[cfg(test)]
impl RuntimeHost {
    /// #503 MEM-3, tests: the ladder's emulator-restart rung's ask of the start gate for `alias`
    /// (`rung_start_gate`), as the rung makes it: `None` when its Start may go on (fix round 1:
    /// the mark of a pass is dropped here at once, as by a rung that ended right after it).
    pub(crate) fn rung_start_held_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<Outcome>> {
        let shared = self.shared_ref(HostLocation::RunRecoveryLadder)?;
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        Ok(match shared.rung_start_gate(instance_id, alias, false)? {
            RungGate::Pass(_) => None,
            RungGate::Held(held) => Some(held),
        })
    }

    /// #503 MEM-3 fix round 1, tests: `hook` runs once on the ladder's worker, just before the
    /// emulator-restart rung of any instance next drives its control `action`
    /// (`before_rung_control_for_test`).
    pub(crate) fn run_before_rung_control_for_test(
        &self,
        action: actingcommand_contract::EmulatorInstanceAction,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::RunRecoveryLadder)?;
        shared.autostart_turn(|turn| turn.rung_control_hook = Some((action, hook)))
    }
}

#[cfg(test)]
mod tests {
    // EMU-HANG F6 (the coordinator's rulings of 12-07): the start turn on its own. Two claims of
    // different instances at the same place, as after an instance was removed while the Runtime
    // ran (the claim requested before keeps its place; the next instance's new claim computes the
    // same one), are two contenders: one holds the turn, the other waits behind it, and each gives
    // back its own instance's turn alone.

    use super::*;
    use actingcommand_contract::IdentifierIssuer;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    /// Two instances, the lower first (the turn orders one place by instance).
    fn two_instances() -> (InstanceId, InstanceId) {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let mint = || *issuer.mint_instance_id().expect("instance id").transport();
        let (one, two) = (mint(), mint());
        if one < two { (one, two) } else { (two, one) }
    }

    /// The claim of `instance_id` at place 2 enters the turn and asks for it, as its worker does.
    fn ask(turn: &Mutex<AutostartTurn>, instance_id: InstanceId) -> bool {
        let mut held = turn.lock().expect("the turn");
        held.enter(2, instance_id);
        held.take(2, instance_id)
    }

    /// A claim's worker unwinding (a panic, which the worker catches).
    fn unwind_claim() {
        panic!("an autostart claim unwinds");
    }

    // 1: the claim that took the turn alone at place 2 holds it; the next instance's new claim at
    // the same place, lower or higher by instance, is answered no at every ask while it is held,
    // and takes the turn once the holder has left. Both contending before either asks, the same
    // place goes to the lower instance; a lower place goes first whatever the instances, as
    // before.
    #[test]
    fn f6_1_two_claims_at_the_same_place_never_both_hold_the_turn() {
        let (low, high) = two_instances();
        for (old, new) in [(low, high), (high, low)] {
            let mut turn = AutostartTurn::default();
            turn.enter(2, old);
            assert!(turn.take(2, old), "the old claim takes the turn alone");
            turn.enter(2, new);
            for _ in 0..3 {
                assert!(!turn.take(2, new), "the new claim waits behind the holder");
                assert!(turn.take(2, old), "the holder holds the turn still");
            }
            assert_eq!(turn.holder, Some(old));
            turn.leave(old);
            assert!(
                turn.take(2, new),
                "the new claim takes the turn once the old one left"
            );
            assert_eq!(turn.holder, Some(new));
        }

        let mut turn = AutostartTurn::default();
        turn.enter(2, high);
        turn.enter(2, low);
        assert!(
            !turn.take(2, high),
            "the same place goes to the lower instance"
        );
        assert!(turn.take(2, low));

        let mut turn = AutostartTurn::default();
        turn.enter(3, low);
        turn.enter(1, high);
        assert!(!turn.take(3, low), "a lower place goes first");
        assert!(turn.take(1, high));
    }

    // 2: the claim at the same place that does not hold the turn withdraws, or leaves: the holder
    // keeps the turn and the gate's note that it was held short. The holder leaves: the turn and
    // the note are given back, and the other claim stays the one contender and takes the turn.
    #[test]
    fn f6_2_a_claim_giving_back_gives_back_its_own_turn_alone() {
        let (low, high) = two_instances();
        for (holder, other) in [(low, high), (high, low)] {
            let mut turn = AutostartTurn::default();
            turn.enter(2, holder);
            assert!(turn.take(2, holder));
            turn.gate.holder_short = Some(holder);

            turn.enter(2, other);
            turn.withdraw(other);
            assert_eq!(
                turn.holder,
                Some(holder),
                "a withdrawal leaves the holder's turn"
            );
            assert_eq!(turn.gate.holder_short, Some(holder));
            assert_eq!(turn.contenders, BTreeSet::from([(2, holder)]));

            turn.enter(2, other);
            assert!(!turn.take(2, other));
            turn.leave(other);
            assert_eq!(
                turn.holder,
                Some(holder),
                "a leaving leaves the holder's turn"
            );
            assert_eq!(turn.gate.holder_short, Some(holder));
            assert_eq!(turn.contenders, BTreeSet::from([(2, holder)]));
            assert!(turn.take(2, holder), "the holder holds the turn still");

            turn.enter(2, other);
            turn.leave(holder);
            assert_eq!(turn.holder, None);
            assert_eq!(turn.gate.holder_short, None);
            assert_eq!(turn.contenders, BTreeSet::from([(2, other)]));
            assert!(turn.take(2, other), "the other claim takes the turn");
        }
    }

    // 3: the seat of a claim whose worker unwinds is left by its drop for its own instance alone.
    // The claim waiting at the same place unwinds: the holder keeps the turn and the gate's note
    // that it was held short. The holder unwinds: the turn and the note are given back, and the
    // claim waiting at the same place takes the turn next.
    #[test]
    fn f6_3_a_seat_left_by_unwinding_gives_back_its_own_turn_alone() {
        let (low, high) = two_instances();
        for (holder, other) in [(low, high), (high, low)] {
            let turn = Mutex::new(AutostartTurn::default());
            assert!(ask(&turn, holder));
            assert!(!ask(&turn, other));
            turn.lock().expect("the turn").gate.holder_short = Some(holder);
            let unwound = catch_unwind(AssertUnwindSafe(|| {
                let _seat = TurnSeat {
                    turn: &turn,
                    instance_id: Some(other),
                };
                unwind_claim();
            }));
            assert!(unwound.is_err(), "the waiting claim unwound");
            {
                let held = turn.lock().expect("the turn");
                assert_eq!(held.holder, Some(holder), "the holder keeps the turn");
                assert_eq!(held.gate.holder_short, Some(holder));
                assert_eq!(held.contenders, BTreeSet::from([(2, holder)]));
            }

            let turn = Mutex::new(AutostartTurn::default());
            assert!(ask(&turn, holder));
            assert!(!ask(&turn, other));
            turn.lock().expect("the turn").gate.holder_short = Some(holder);
            let unwound = catch_unwind(AssertUnwindSafe(|| {
                let _seat = TurnSeat {
                    turn: &turn,
                    instance_id: Some(holder),
                };
                unwind_claim();
            }));
            assert!(unwound.is_err(), "the holding claim unwound");
            {
                let held = turn.lock().expect("the turn");
                assert_eq!(held.holder, None, "the holder's turn is given back");
                assert_eq!(held.gate.holder_short, None);
                assert_eq!(held.contenders, BTreeSet::from([(2, other)]));
            }
            assert!(ask(&turn, other), "the waiting claim takes the turn next");
        }
    }
}
