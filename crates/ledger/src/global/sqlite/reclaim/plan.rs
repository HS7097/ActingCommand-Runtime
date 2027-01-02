// SPDX-License-Identifier: AGPL-3.0-only

//! What a reclaim plan says, and its three files: `plan.json` for a program, `plan.md` for the
//! owner, and `plan.bits`, one bit for every sequence. Nothing in them names a path or the time the
//! plan was made, so the same ledger and the same request give the same bytes.

use super::{BUILD, LedgerReclaimCutoffs, LedgerReclaimHold, WRITE};
use crate::codes::LedgerCode;
use crate::global::retention::{DAY_MS, local_date};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use crate::local_time::machine_local_offset_ms;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::retention_class::RetentionClass;
use actingcommand_contract::{EventType, LedgerHeld};
use actingcommand_runtime_database::digest;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::Path;

/// The schema of `plan.json`.
pub const LEDGER_RECLAIM_PLAN_SCHEMA: &str = "actingcommand.ledger-reclaim-plan.v1";
/// The rules the plan was judged by: another number when a rule is added, dropped or read otherwise.
/// 2: the place a look-back ends at steps back behind a stretch of a clock that was reset, and the
/// holds are the ones the Runtime keeps. 3: of a fact's key the latest publication stays and the latest
/// invalidation, not the later of the two alone. 4: what a start looks at beside the latest record of a
/// fact stays ([`LedgerReclaimRule::LookedAtByStart`]). 5: what the open of a start reads before the start
/// line to tell the owners stays ([`LedgerReclaimRule::ReadBackByStart`]).
pub(super) const RULE_VERSION: u32 = 5;
/// The longest `plan.json` that is read: its parts are the event types, the rules and the holds.
const MAX_PLAN_BYTES: u64 = 16 * 1024 * 1024;
const PLAN_FILE: &str = "plan.json";
const PAGE_FILE: &str = "plan.md";
const BITS_FILE: &str = "plan.bits";

/// How many records, and the bytes of their canonical records: without their other columns and
/// without their part of the indexes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerReclaimAmount {
    pub records: u64,
    pub bytes: u64,
}

impl LedgerReclaimAmount {
    pub(super) fn add(&mut self, other: Self) {
        self.records = self.records.saturating_add(other.records);
        self.bytes = self.bytes.saturating_add(other.bytes);
    }

    fn sum(amounts: impl Iterator<Item = Self>) -> Self {
        amounts.fold(Self::default(), |mut sum, amount| {
            sum.add(amount);
            sum
        })
    }
}

/// What an event type is to the reclaim. It goes by the class of the type alone, never by the
/// severity: a failed task's record is a summary at Warning and above too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerReclaimClass {
    /// Single frames, repeated observations and performance samples.
    Observations,
    /// How a task went, step by step.
    Steps,
    /// No record of it is ever let go.
    NeverReclaimed,
    /// This build knows no such event type: nothing of it is let go.
    Unknown,
}

impl LedgerReclaimClass {
    pub(super) fn of(event_type: Option<EventType>) -> Self {
        match event_type.map(|event_type| RetentionClass::of(event_type, false)) {
            Some(RetentionClass::Observations) => Self::Observations,
            Some(RetentionClass::Steps) => Self::Steps,
            Some(_) => Self::NeverReclaimed,
            None => Self::Unknown,
        }
    }

    pub(super) const fn may_go(self) -> bool {
        matches!(self, Self::Observations | Self::Steps)
    }
}

/// Why a record of a class that may go stays. A record counts once, under the first of these that
/// holds, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerReclaimRule {
    /// Its look-back has not passed, or has not begun: its run is not settled.
    WithinLookBack,
    /// By the time it names its look-back has passed, but a record of a later time stands before it, or
    /// before the end of its run, than its look-back or any record before that look-back has: a clock
    /// was set back in between, or had been ahead.
    TimeOutOfOrder,
    /// It is at or after the start line.
    AfterStartLine,
    /// The index table names it.
    NamedByIndex,
    /// The State projection names it.
    NamedByProjection,
    /// Its run did not finish what it began.
    UnfinishedRun,
    /// A frame of its run is in the live store, or it names such a frame that belongs to no run.
    LiveFrame,
    /// A frame of its run was kept: its steps, its warnings and what names the frame stay.
    KeptFrame,
    /// The Lab wrote it.
    Lab,
    /// The first record of a start that names its owner, or the last frame of a run that did not
    /// succeed.
    LastNamed,
    /// It is the latest publication or the latest invalidation of its key as of the watermark, is after
    /// the watermark, or names a stored file.
    Fact,
    /// The next start looks at it: a fact's latest record is the invalidation a trigger led to, and this
    /// is the publication in which the start looks for a newer reading of that fact. One for each such
    /// fact at most, and mostly a replaced one of another key.
    LookedAtByStart,
    /// The open of the next start reads it on its way back to where the owner epochs it needs begin: that
    /// read goes in chunks that double, past the start line by about as much as the longest of those
    /// epochs, and every record of a type that can name an owner is read there. What it says is not
    /// used. Of the types that may go this is `perf.summary` alone.
    ReadBackByStart,
    /// A hold covers it or a record of its run.
    Held,
    /// The only trace of a run that was cut before it was admitted.
    FirstEntry,
}

impl LedgerReclaimRule {
    /// The words of the owner's page.
    const fn words(self) -> &'static str {
        match self {
            Self::WithinLookBack => "还没到期",
            Self::TimeOutOfOrder => "时间和先后对不上",
            Self::AfterStartLine => "起点线以后",
            Self::NamedByIndex => "索引点名",
            Self::NamedByProjection => "业务状态点名",
            Self::UnfinishedRun => "没收尾",
            Self::LiveFrame => "图还在",
            Self::KeptFrame => "留存的图",
            Self::Lab => "Lab 来源",
            Self::LastNamed => "失败时最后一帧和每次启动的第一条",
            Self::Fact => "每个键最后一次发布、最后一次作废和点名文件的",
            Self::LookedAtByStart => "启动时会看一眼的发布",
            Self::ReadBackByStart => "启动时往回找会读到的性能记录",
            Self::Held => "特意标的",
            Self::FirstEntry => "没准入就断的任务",
        }
    }
}

/// Why a run did not finish what it began. It counts once, under the first of these that holds, in
/// this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerReclaimUnfinished {
    /// A press of a step without an end: no later record completes the effect of its step or
    /// finishes the step.
    OpenEffect,
    /// A dispatch was admitted and not completed.
    OpenDispatch,
    /// The index table still holds an intent of it open.
    OpenIntent,
    /// It had begun a step when its Runtime ended: it has no terminal, or the one a start writes.
    Cut,
    /// A press of a step without an end, as the first, but of each such press the run recorded the
    /// input it made, before its next press: a list scrolled to its end without the thing looked for,
    /// say, which ends the run and not the step. No effect is in doubt; they are counted apart, so that
    /// it is seen how much is kept for them.
    MadeEffect,
}

impl LedgerReclaimUnfinished {
    /// The words of the owner's page.
    const fn words(self) -> &'static str {
        match self {
            Self::OpenEffect => "点了没等到结果",
            Self::OpenDispatch => "派发没记完",
            Self::OpenIntent => "意图还开着",
            Self::Cut => "做到一半被切断",
            Self::MadeEffect => "都点到了、那一步没做完",
        }
    }
}

/// Why it could not be judged whether a record may go. It stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerReclaimUndecided {
    TypeUnknown,
    SeverityUnknown,
    /// It has no link row, so that its run is not known.
    LinkRowMissing,
    /// Its link row names a run the run's index does not.
    RunUnknown,
    /// Its payload has to be read and does not decode.
    RecordUnreadable,
}

/// The records of an event type on one side of Warning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerReclaimKind {
    pub event_type: String,
    pub class: LedgerReclaimClass,
    /// At Warning or above.
    pub warning: bool,
    pub total: LedgerReclaimAmount,
    pub remove: LedgerReclaimAmount,
}

/// What one rule keeps of one class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerReclaimKept {
    pub class: LedgerReclaimClass,
    pub rule: LedgerReclaimRule,
    pub kept: LedgerReclaimAmount,
}

/// The runs [`LedgerReclaimRule::UnfinishedRun`] keeps records of for one cause, and those records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerReclaimUnfinishedRuns {
    pub cause: LedgerReclaimUnfinished,
    pub runs: u64,
    pub kept: LedgerReclaimAmount,
}

/// What stays of one class because it could not be judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerReclaimUnjudged {
    pub class: LedgerReclaimClass,
    pub cause: LedgerReclaimUndecided,
    pub kept: LedgerReclaimAmount,
}

/// The cutoffs by the ledger's order: of each, the sequence after the record of the latest time before
/// it, of those that stand before the first record of that time or a later one; that first one itself
/// where none stands before it, and one past the head where there is none of that time. From it on
/// nothing has outlived that look-back, whatever time it names. In a ledger whose clock was never set
/// back these are the cutoffs themselves; a record of a clock that ran ahead pulls them towards the
/// ledger's beginning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerReclaimLines {
    pub observations_before_sequence: u64,
    pub steps_before_sequence: u64,
    pub evidence_before_sequence: u64,
}

/// The start line: every record from `sequence` on stays, because the next start still reads back to
/// it. `sequence` is the least of the four; it is 1, and nothing goes, where one of them is not known,
/// the frame index does not cover every record or a dump waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerReclaimStartLine {
    pub sequence: u64,
    /// The first record of the owner epochs a start still settles.
    pub owner_epochs: Option<u64>,
    /// The start that last settled the direct runs of earlier starts.
    pub contained_settlement: Option<u64>,
    /// How far the planning signals are in the State.
    pub planning_checkpoint: Option<u64>,
    /// The first part of the newest complete image of the Runtime's facts.
    pub fact_snapshot: Option<u64>,
    /// Whether the frame index tells every record that names a frame.
    pub frame_index_whole: bool,
    /// Whether a dump of records the ledger never took waits for the next start, which alone tells
    /// whose they are and how far back it reads for them.
    pub dump_waits: bool,
}

/// The names the plan was given of the stored files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerReclaimFileCounts {
    /// All of them, whatever they name.
    pub listed: u64,
    pub live_frames: u64,
    pub live_documents: u64,
    pub kept_frames: u64,
    /// Names in their folders that are no object's.
    pub unrecognized: u64,
}

/// `plan.bits`: the bit of sequence `n` is bit `(n - 1) % 8`, the lowest first, of byte
/// `(n - 1) / 8`; it is set where the record would go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerReclaimBits {
    pub sequences: u64,
    pub byte_count: u64,
    pub sha256: String,
}

/// The plan. Its records are judged at one head; nothing was changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimPlan {
    pub rule_version: u32,
    pub head_sequence: u64,
    pub head_sha256: Option<String>,
    /// The time of the newest record.
    pub head_unix_ms: Option<u64>,
    pub cutoffs: LedgerReclaimCutoffs,
    pub cutoff_lines: LedgerReclaimLines,
    pub start_line: LedgerReclaimStartLine,
    /// The last record before the steps' cutoff, as the ledger's order has it: no later fact goes.
    pub fact_watermark: u64,
    pub holds: Vec<LedgerReclaimHold>,
    pub stored_files: LedgerReclaimFileCounts,
    pub total: LedgerReclaimAmount,
    pub remove: LedgerReclaimAmount,
    pub undecided: LedgerReclaimAmount,
    pub kinds: Vec<LedgerReclaimKind>,
    pub kept: Vec<LedgerReclaimKept>,
    pub unfinished: Vec<LedgerReclaimUnfinishedRuns>,
    pub unjudged: Vec<LedgerReclaimUnjudged>,
    pub bits: LedgerReclaimBits,
    #[serde(skip)]
    pub(super) removed: Vec<u8>,
}

/// `plan.json`: the plan with the digest of its own compact JSON, which names it.
#[derive(Serialize)]
struct PlanFile<'a> {
    schema: &'static str,
    plan_sha256: &'a str,
    plan: &'a LedgerReclaimPlan,
}

/// The same file, read back.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredPlanFile {
    schema: String,
    plan_sha256: String,
    plan: LedgerReclaimPlan,
}

impl LedgerReclaimPlan {
    /// The plan in the folder it was written to, with the digest that names it. Every part of it is
    /// checked against that digest, and the bits against the plan; `ledger_reclaim_plan_mismatch` names
    /// the member that is not as it was written, or `/plan/rule_version`: this build judges by other
    /// rules.
    pub fn read(folder: &Path) -> GlobalLedgerResult<(String, Self)> {
        const SCHEMA: &str = "/schema";
        const SHA256: &str = "/plan_sha256";
        const BITS: &str = "/plan/bits";
        let bytes = read_whole(&folder.join(PLAN_FILE), MAX_PLAN_BYTES, SCHEMA)?;
        let stored: StoredPlanFile = serde_json::from_slice(&bytes)
            .map_err(|error| mismatch(SCHEMA).with_detail(error.to_string()))?;
        if stored.schema != LEDGER_RECLAIM_PLAN_SCHEMA {
            return Err(mismatch(SCHEMA));
        }
        let mut plan = stored.plan;
        let compact = serde_json::to_vec(&plan)
            .map_err(|error| mismatch(SHA256).with_detail(error.to_string()))?;
        if digest(&compact) != stored.plan_sha256 {
            return Err(mismatch(SHA256));
        }
        if plan.rule_version != RULE_VERSION {
            return Err(mismatch("/plan/rule_version"));
        }
        let whole = plan.head_sequence.div_ceil(8);
        if (plan.bits.sequences, plan.bits.byte_count) != (plan.head_sequence, whole) {
            return Err(mismatch(BITS));
        }
        let bits = read_whole(&folder.join(BITS_FILE), whole, BITS)?;
        let set = bits
            .iter()
            .map(|byte| u64::from(byte.count_ones()))
            .sum::<u64>();
        if bits.len() as u64 != whole
            || digest(&bits) != plan.bits.sha256
            || set != plan.remove.records
        {
            return Err(mismatch(BITS));
        }
        plan.removed = bits;
        Ok((stored.plan_sha256, plan))
    }

    /// Whether the record at `sequence` would go.
    pub fn removes(&self, sequence: u64) -> bool {
        sequence
            .checked_sub(1)
            .and_then(|at| {
                let byte = self.removed.get(usize::try_from(at / 8).ok()?)?;
                Some(byte & (1 << (at % 8)) != 0)
            })
            .unwrap_or(false)
    }

    /// Writes the three files into `out_dir`, an empty folder, `plan.json` last: without it there is
    /// no plan. Returns the plan's digest.
    pub fn write(&self, out_dir: &Path) -> GlobalLedgerResult<String> {
        let encoded = |error: serde_json::Error| {
            GlobalLedgerError::json(
                LedgerCode::EventSerializationFailed.code(),
                WRITE.location(),
                &error,
            )
        };
        let plan_sha256 = digest(&serde_json::to_vec(self).map_err(encoded)?);
        let mut file = serde_json::to_vec_pretty(&PlanFile {
            schema: LEDGER_RECLAIM_PLAN_SCHEMA,
            plan_sha256: &plan_sha256,
            plan: self,
        })
        .map_err(encoded)?;
        file.push(b'\n');
        write_new(&out_dir.join(BITS_FILE), &self.removed)?;
        write_new(
            &out_dir.join(PAGE_FILE),
            self.owner_page(&plan_sha256).as_bytes(),
        )?;
        write_new(&out_dir.join(PLAN_FILE), &file)?;
        Ok(plan_sha256)
    }

    /// The owner's page.
    fn owner_page(&self, plan_sha256: &str) -> String {
        let mut page = String::new();
        // Writing into a String does not fail.
        let _ = write!(
            page,
            "# 账本回收清单\n\n\
             只是清单，什么都没删。数的是每条记录的正文，不含它占的索引。\n\n\
             账本最新一条记录的时间：{}。按档位出的清单，期限从它往回算；它要是比今天还晚，就是时钟走错过，先别点头。\n\n\
             截止：{} 以前的逐帧资料，{} 以前的逐步经过；没成功的任务的逐步经过和警告以上的，{} 以前。\n\n\
             | 资料 | 一共 | 这次清掉 | 留下 | 留下的原因 |\n|---|---|---|---|---|\n",
            self.head_unix_ms
                .map_or_else(|| "一条都没有".to_owned(), local_time),
            local_time(self.cutoffs.observations_before_unix_ms),
            local_time(self.cutoffs.steps_before_unix_ms),
            local_time(self.cutoffs.evidence_before_unix_ms),
        );
        for (class, name) in [
            (LedgerReclaimClass::Observations, "逐帧识别和采样"),
            (LedgerReclaimClass::Steps, "逐步经过"),
        ] {
            let (total, remove) = self.of_class(class);
            let mut reasons = self
                .kept
                .iter()
                .filter(|kept| kept.class == class)
                .map(|kept| format!("{} {}", kept.rule.words(), grouped(kept.kept.records)))
                .collect::<Vec<_>>();
            let unjudged = self
                .unjudged
                .iter()
                .filter(|unjudged| unjudged.class == class)
                .fold(0_u64, |sum, unjudged| {
                    sum.saturating_add(unjudged.kept.records)
                });
            if unjudged > 0 {
                reasons.push(format!("判不了 {}", grouped(unjudged)));
            }
            let _ = writeln!(
                page,
                "| {name} | {} | {} | {} 条 | {} |",
                amount(total),
                amount(remove),
                grouped(total.records.saturating_sub(remove.records)),
                reasons.join("；"),
            );
        }
        let (other, _) = self.of_class(LedgerReclaimClass::NeverReclaimed);
        let _ = write!(
            page,
            "| 任务结果、花费、派发、暂停、去重 | {} | **0** | 全部 | 不清 |\n\
             | 其中判不了的 | {} | 0 | 全部 | 宁可留 |\n\n",
            amount(other),
            amount(self.undecided),
        );
        if !self.unfinished.is_empty() {
            let causes = self
                .unfinished
                .iter()
                .map(|of_cause| {
                    format!(
                        "{} {} 次（{} 条）",
                        of_cause.cause.words(),
                        grouped(of_cause.runs),
                        grouped(of_cause.kept.records)
                    )
                })
                .collect::<Vec<_>>();
            let _ = write!(page, "没收尾的任务整次留着：{}。\n\n", causes.join("；"));
        }
        if self.holds.is_empty() {
            page.push_str("特意标了留的：没有。\n");
        } else {
            let _ = writeln!(page, "特意标了留的：{} 处。", self.holds.len());
            for hold in &self.holds {
                let name = hold.name.as_deref().unwrap_or("读不全的一处，按能读出的留");
                let _ = match &hold.held {
                    LedgerHeld::Run { .. } => writeln!(page, "- {name}：一次任务"),
                    LedgerHeld::Range {
                        instance_id,
                        from_sequence,
                        to_sequence,
                        from_unix_ms,
                        to_unix_ms,
                    } => writeln!(
                        page,
                        "- {name}：{}从 {} 到 {}，第 {} 条到第 {} 条",
                        if instance_id.is_some() {
                            "一个应用，"
                        } else {
                            ""
                        },
                        local_time(*from_unix_ms),
                        local_time(*to_unix_ms),
                        grouped(*from_sequence),
                        grouped(*to_sequence),
                    ),
                };
            }
        }
        let _ = write!(
            page,
            "\n名单里一共 {} 个文件。还在的图：{} 张，留存的图：{} 张，别的文件：{} 个，认不出名字的：{} 个。\n\n",
            grouped(self.stored_files.listed),
            grouped(self.stored_files.live_frames),
            grouped(self.stored_files.kept_frames),
            grouped(self.stored_files.live_documents),
            grouped(self.stored_files.unrecognized),
        );
        if self.start_line.sequence <= 1 {
            page.push_str(
                "**这次一条都不清**：下次启动要从哪一条读起，没有全取到，或者还有没并进账本的转储（`plan.json` 的 `start_line`）。\n\n",
            );
        } else {
            let _ = write!(
                page,
                "第 {} 条以后的全留：下次启动还要读它们。\n\n",
                grouped(self.start_line.sequence),
            );
        }
        let _ = write!(
            page,
            "诊断文件不在这张清单里。要不要也给它们设一个期限（`frame_retention_diagnostic_max_age_days`），\
             请一起定；一设上，以前标过「看过了」的会马上清掉，不等到期。\n\n\
             点头的是这一份：`{plan_sha256}`\n",
        );
        page
    }

    /// What there is of a class and what would go of it.
    fn of_class(&self, class: LedgerReclaimClass) -> (LedgerReclaimAmount, LedgerReclaimAmount) {
        let kinds = || self.kinds.iter().filter(move |kind| kind.class == class);
        (
            LedgerReclaimAmount::sum(kinds().map(|kind| kind.total)),
            LedgerReclaimAmount::sum(kinds().map(|kind| kind.remove)),
        )
    }
}

/// `ledger_reclaim_plan_mismatch`: the member of `plan.json` at the pointer `member` is not as it was
/// written, or not what the ledger has.
pub(super) fn mismatch(member: &'static str) -> GlobalLedgerError {
    GlobalLedgerError::request(
        LedgerCode::LedgerReclaimPlanMismatch.code(),
        BUILD.location(),
    )
    .with_outcome(
        Outcome::new(LedgerCode::LedgerReclaimPlanMismatch)
            .operation(BUILD)
            .field(member),
    )
}

/// A whole file of at most `limit` bytes; a longer one is a [`mismatch`] of `member`.
fn read_whole(path: &Path, limit: u64, member: &'static str) -> GlobalLedgerResult<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit.saturating_add(1)).read_to_end(&mut bytes))
        .map_err(|error| {
            GlobalLedgerError::io(LedgerCode::LedgerIo.code(), BUILD.location(), &error)
        })?;
    if bytes.len() as u64 > limit {
        return Err(mismatch(member));
    }
    Ok(bytes)
}

/// A file that is not there yet, whole on the disk.
fn write_new(path: &Path, bytes: &[u8]) -> GlobalLedgerResult<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .map_err(|error| {
            GlobalLedgerError::io(LedgerCode::LedgerIo.code(), WRITE.location(), &error)
        })
}

/// A time as the machine's clock on the wall shows it.
fn local_time(unix_ms: u64) -> String {
    let shown = local_date(unix_ms, machine_local_offset_ms).and_then(|date| {
        let local = i64::try_from(unix_ms)
            .ok()?
            .checked_add(machine_local_offset_ms(unix_ms)?)?;
        let minutes = local.rem_euclid(i64::try_from(DAY_MS).ok()?) / 60_000;
        Some(format!("{date} {:02}:{:02}", minutes / 60, minutes % 60))
    });
    shown.unwrap_or_else(|| format!("{unix_ms} ms"))
}

/// `1234567` as `1,234,567`.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// An amount as the page shows it: the records, and the bytes in the largest unit that leaves one
/// digit before the point, cut to one behind it.
fn amount(amount: LedgerReclaimAmount) -> String {
    let (unit, name) = [(1_u64 << 30, "GiB"), (1 << 20, "MiB"), (1 << 10, "KiB")]
        .into_iter()
        .find(|(unit, _)| amount.bytes >= *unit)
        .unwrap_or((1, "B"));
    let tenths = u128::from(amount.bytes) * 10 / u128::from(unit);
    format!(
        "{} 条，{}.{} {name}",
        grouped(amount.records),
        tenths / 10,
        tenths % 10
    )
}
