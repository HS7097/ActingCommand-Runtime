// SPDX-License-Identifier: AGPL-3.0-only

//! The `ledger_observer` section (Workflow #383 AO-1; `contracts/ledger-observer.md` §15,
//! `contracts/v012-register.md` §5). Every key is parsed, checked and defaulted from v0.12.0 on,
//! the keys only 0.12.x slices read included (order-v012 R4): the write path's retries, stall
//! limit, probe period and dump limit take effect with AO-1; the capture queue's budget, tiers,
//! batches and request ring with AO-2; the tag lists with AO-2 and AO-5; the probes' periods,
//! sample size, lag threshold and gap window with AO-8. P0-LO (`actingd-config` revision 10) adds
//! the deadline of the start's ledger open and the share of it above which the open writes the
//! warning `ledger_open_slow`; both are read when the ledger opens. LN-5 (#422, LEAN-L,
//! `actingd-config` revision 12, v0.12.13) adds the rows of one page of a history read, read when
//! the ledger opens. LN-TUNE (#422, `actingd-config` revision 12) adds how long a caller waits for
//! one reply of the ledger writer, read when the ledger opens. LN-8 (#422, `actingd-config`
//! revision 13) adds how many of the newest records the start's ledger open authenticates, read
//! when the ledger opens. LN-9 (#422, `actingd-config` revision 13) adds the pace and the limits
//! of the ledger's background scrub: its rows per second (settable, read after each chunk), the
//! rows of one chunk and the least time between two passes (both read when the ledger opens).
//! LN-WS (#422, `actingd-config` revision 14) adds how often a read that serves a Runtime request
//! looks at its budget inside a SQLite statement and how many sequences one history statement of
//! a view page spans (both read when the ledger opens). LN-7c Q (#422, `actingd-config` revision
//! 16) adds the pace and the chunk of the frame cleaner's ledger queries: their SQLite steps per
//! second (settable, read after each chunk) and the live frames of one statement (read at start).
//! `actingd-config` revision 69 (0.12.193, the production stop of 2026-12-27) adds the interval of
//! the scrub's whole-file check, how often the write-ahead log is copied back in the background,
//! its limit, and how long it may stay over it (all read when the ledger opens). `actingd-config`
//! revision 78 (0.12.200) adds the limit that log has while the whole-file check reads a table (read
//! when the ledger opens). `actingd-config` revision 80 (0.12.205) adds how often at most the whole
//! store of the Runtime's facts is written into the ledger (settable, read at every performance tick).
//! `actingd-config` revision 81 (0.12.205) adds how fast that check reads a table and when low memory
//! makes it yield, which were fixed until then, whether it estimates before each table if the log
//! holds out for it, and how often in a row a table is put off before that is said (all read when the
//! ledger opens). `actingd-config` revision 87 (0.12.206) adds where the Runtime writes which ledger
//! records it read, for the rehearsal of a reclaim; it has no default (read before the ledger opens).
//!
//! The section is read whole and checked whole (M387 §5.3): the tiers rise strictly within
//! `(0, 1]`, the hysteresis lies within `(0, 1)` so each release line is below its activation
//! line, the gap between tiers 2 and 3 holds at least one spill batch, and the waits list one
//! wait per write attempt. A broken rule is `config_value_invalid` (`section_check`) for the key
//! it concerns, at start, in `check-config` and through an instruction alike. Every default lives
//! in the defaults file.

use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::{
    DefaultSource, FilePath, KeyName, KeyRange, KeyRow, NotSettable, Settable, ValueType,
};
use actingcommand_contract::FactScalar;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// The section's name: the first segment of its keys.
pub const SECTION: &str = "ledger_observer";
/// The capture queue's memory segment byte limit (§7; AO-2).
pub const BUFFER_BYTES: &str = "ledger_observer.buffer_bytes";
/// The capture queue's memory segment record limit (§7; AO-2).
pub const BUFFER_RECORDS: &str = "ledger_observer.buffer_records";
/// Tier 1 of the capture queue (§7; AO-2).
pub const BUFFER_TIER1_RATIO: &str = "ledger_observer.buffer.tier1_ratio";
/// Tier 2: spilling starts (§7; AO-2).
pub const BUFFER_TIER2_RATIO: &str = "ledger_observer.buffer.tier2_ratio";
/// Tier 3: alarm, everything spills (§7; AO-2).
pub const BUFFER_TIER3_RATIO: &str = "ledger_observer.buffer.tier3_ratio";
/// Release line = tier × (1 − hysteresis) (§7; AO-2).
pub const BUFFER_HYSTERESIS_RATIO: &str = "ledger_observer.buffer.hysteresis_ratio";
/// Bytes per spill (§7; AO-2).
pub const SPILL_BATCH_BYTES: &str = "ledger_observer.spill_batch_bytes";
/// The dump file's limit (§9.2; AO-1).
pub const DUMP_MAX_BYTES: &str = "ledger_observer.dump_max_bytes";
/// Records per flush batch below tier 1 (§8; AO-2).
pub const FLUSH_BATCH_RECORDS: &str = "ledger_observer.flush_batch_records";
/// Records per flush batch at tier 1 and above (§8; AO-2).
pub const FLUSH_BATCH_RECORDS_BUSY: &str = "ledger_observer.flush_batch_records_busy";
/// Attempts of one write, the first included (§9.1; AO-1).
pub const WRITE_ATTEMPTS: &str = "ledger_observer.write_attempts";
/// The wait before each attempt, in milliseconds (§9.1; AO-1).
pub const WRITE_RETRY_BACKOFF_MS: &str = "ledger_observer.write_retry_backoff_ms";
/// One attempt's stall limit (§9.1, T8; AO-1).
pub const FLUSH_ATTEMPT_STALL_MS: &str = "ledger_observer.flush_attempt_stall_ms";
/// The flush lag threshold of probe T4 (§14; AO-8).
pub const FLUSH_LAG_WARN_MS: &str = "ledger_observer.flush_lag_warn_ms";
/// The period of probes T3, T4, T5 and T8 (§14; T8 with AO-1).
pub const HEALTH_PROBE_INTERVAL_MS: &str = "ledger_observer.health_probe_interval_ms";
/// The period of probes T1, T2 and T7 (§14; AO-8).
pub const PROBE_INTERVAL_MS: &str = "ledger_observer.probe_interval_ms";
/// Keys per T1 sample (§14; AO-8).
pub const PROBE_SAMPLE_KEYS: &str = "ledger_observer.probe_sample_keys";
/// The ring size of the index table's request rows (§11.1; AO-2, AO-6).
pub const REQUEST_INDEX_RECORDS: &str = "ledger_observer.request_index_records";
/// The window of "recent gaps" in status (§10; AO-8).
pub const STATUS_GAP_WINDOW_MS: &str = "ledger_observer.status_gap_window_ms";
/// The tagged workbench keys (§11.2; AO-2, AO-5).
pub const TAG_WORKBENCH_PATTERNS: &str = "ledger_observer.tag.workbench_patterns";
/// The workbench keys known to be untagged and re-observed (§11.2; AO-5).
pub const TAG_REOBSERVE_PREFIXES: &str = "ledger_observer.tag.reobserve_prefixes";
/// #411 A51: the work budget of one read on the ledger writer's thread, in milliseconds.
pub const READ_BUDGET_MS: &str = "ledger_observer.read_budget_ms";
/// #411 A51: how long the Runtime's close waits for the ledger writer, in milliseconds.
pub const CLOSE_TIMEOUT_MS: &str = "ledger_observer.close_timeout_ms";
/// P0-LO: the deadline of the ledger open at start, in milliseconds.
pub const OPEN_TIMEOUT_MS: &str = "ledger_observer.open_timeout_ms";
/// P0-LO: the share of `open_timeout_ms`, in thousandths, above which the open's measured time
/// writes the warning `ledger_open_slow`.
pub const OPEN_WARN_RATIO_MILLI: &str = "ledger_observer.open_warn_ratio_milli";
/// LN-5 (#422, LEAN-L §3.7): the rows of one page of a history read; the ledger reads its
/// history from the store a page at a time.
pub const HISTORY_PAGE_ROWS: &str = "ledger_observer.history_page_rows";
/// #422 LN-TUNE: how long a caller waits for one reply of the ledger writer, in milliseconds
/// (10 000 by default; until LN-TUNE the ledger's constant). A read's budget stays below it, so
/// a read stops before its caller stops waiting for it.
pub const WRITER_REPLY_TIMEOUT_MS: &str = "ledger_observer.writer_reply_timeout_ms";
/// LN-8 (#422, LEAN-L §3.2 step 2, §3.7): how many of the newest records the start's ledger open
/// and `ledger-maintenance verify` without flags read and authenticate; older records are
/// authenticated when they are read, and by `ledger-maintenance verify --full`.
pub const OPEN_VERIFY_TAIL_RECORDS: &str = "ledger_observer.open_verify_tail_records";
/// #422 LN-9 (LEAN-L §3.7, §6; Alice's ruling 57): the rows per second the ledger's background
/// scrub reads and authenticates (625 by default: about 40 minutes a pass at 1.5 million records).
/// Settable: the scrub reads the rate in effect before each chunk.
pub const SCRUB_ROWS_PER_SECOND: &str = "ledger_observer.scrub_rows_per_second";
/// #422 LN-9: the rows of one scrub chunk, each chunk in a read transaction of its own.
pub const SCRUB_CHUNK_ROWS: &str = "ledger_observer.scrub_chunk_rows";
/// #422 LN-9: the least time from the start of one scrub pass to the start of the next, in
/// milliseconds; the first pass starts when the ledger opens.
pub const SCRUB_PASS_INTERVAL_MS: &str = "ledger_observer.scrub_pass_interval_ms";
/// Since 0.12.193: the least time between the starts of two of the scrub's whole-file checks, and
/// from the ledger's open to the first, in milliseconds. A due check runs at the end of a pass.
pub const SCRUB_WHOLE_FILE_CHECK_INTERVAL_MS: &str =
    "ledger_observer.scrub_whole_file_check_interval_ms";
/// Since 0.12.200: the length of the write-ahead log, in bytes, above which the scrub's whole-file
/// check gives the read snapshot of the table it reads back; while it reads one, the log is reported
/// for passing this limit and not `wal_limit_bytes`. Never below `wal_limit_bytes`.
pub const SCRUB_WHOLE_FILE_CHECK_WAL_LIMIT_BYTES: &str =
    "ledger_observer.scrub_whole_file_check_wal_limit_bytes";
/// Since 0.12.196: how often at most the background scrub records how far its pass is, in
/// milliseconds: what the next open of the ledger may read twice.
pub const SCRUB_PROGRESS_INTERVAL_MS: &str = "ledger_observer.scrub_progress_interval_ms";
/// Since 0.12.196: after how many days without a round of the background scrub, a pass over every
/// record and the whole-file check at its end, `ledger_check_overdue` says so, once a day.
pub const SCRUB_OVERDUE_DAYS: &str = "ledger_observer.scrub_overdue_days";
/// Since 0.12.193: the time from one background copy of the database's write-ahead log into the
/// database file to the next, in milliseconds; no commit of the ledger copies it.
pub const WAL_CHECKPOINT_INTERVAL_MS: &str = "ledger_observer.wal_checkpoint_interval_ms";
/// Since 0.12.193: the length of the write-ahead log, in bytes, which the log may pass for
/// `wal_over_limit_ms` at most before it is reported. Since 0.12.200 the scrub's whole-file check has
/// a limit of its own (`scrub_whole_file_check_wal_limit_bytes`).
pub const WAL_LIMIT_BYTES: &str = "ledger_observer.wal_limit_bytes";
/// Since 0.12.193: how long the log may stay longer than `wal_limit_bytes`, in milliseconds,
/// before `ledger_wal_over_limit` says so.
pub const WAL_OVER_LIMIT_MS: &str = "ledger_observer.wal_over_limit_ms";
/// Since 0.12.205: how many bytes a second the scrub's check of a table reads, by its estimate (until
/// then 32 MiB, fixed).
pub const SCRUB_TABLE_CHECK_BYTES_PER_SECOND: &str =
    "ledger_observer.scrub_table_check_bytes_per_second";
/// Since 0.12.205: how many bytes that check may read at once before it waits (until then 4 MiB,
/// fixed).
pub const SCRUB_TABLE_CHECK_BURST_BYTES: &str = "ledger_observer.scrub_table_check_burst_bytes";
/// Since 0.12.205: the share of the machine's physical memory, in thousandths, at or below which
/// available memory makes that check yield (until then an eighth, fixed).
pub const SCRUB_TABLE_CHECK_MEMORY_YIELD_MILLI: &str =
    "ledger_observer.scrub_table_check_memory_yield_milli";
/// Since 0.12.205: the least that line may be, in bytes, whatever the share (until then 512 MiB,
/// fixed).
pub const SCRUB_TABLE_CHECK_MEMORY_YIELD_MIN_BYTES: &str =
    "ledger_observer.scrub_table_check_memory_yield_min_bytes";
/// Since 0.12.205: the greatest that line may be, in bytes, whatever the share (until then 8 GiB,
/// fixed). Never below the least.
pub const SCRUB_TABLE_CHECK_MEMORY_YIELD_MAX_BYTES: &str =
    "ledger_observer.scrub_table_check_memory_yield_max_bytes";
/// Since 0.12.205: the share of that line, in thousandths, which available memory must reach before a
/// check that yielded begins again (until then five quarters, fixed).
pub const SCRUB_TABLE_CHECK_MEMORY_RESUME_MILLI: &str =
    "ledger_observer.scrub_table_check_memory_resume_milli";
/// Since 0.12.205: over how long, in milliseconds, the growth of the write-ahead log is measured, from
/// which the scrub estimates before each table whether the log holds out for its check; a table for
/// which it does not is not begun. 0, the default: nothing is measured or estimated.
pub const SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_MS: &str =
    "ledger_observer.scrub_table_check_estimate_window_ms";
/// Since 0.12.205: after how many deferrals of one table in a row `ledger_check_table_deferred` says
/// so, and then after each as many more; also after how many turns in a row in which its estimate kept
/// a table from being begun it is begun all the same.
pub const SCRUB_TABLE_CHECK_DEFERRALS_WARN: &str =
    "ledger_observer.scrub_table_check_deferrals_warn";
/// #422 LN-WS (R1; the stop of 2026-10-26 19:12:43): the SQLite virtual-machine steps between
/// two looks at the clock of a read that serves a Runtime request (a view page, a subscription's
/// replay); its budget then holds inside a statement too.
pub const READ_CHECK_VM_STEPS: &str = "ledger_observer.read_check_vm_steps";
/// #422 LN-WS (R2): the sequences one history statement of a view page spans at most, so a page
/// that its budget stops has always gone on.
pub const HISTORY_SCAN_ROWS: &str = "ledger_observer.history_scan_rows";
/// #422 LN-7c Q (final-query §1.5): the SQLite virtual-machine steps per second of the frame
/// cleaner's ledger queries (500 000 by default, about 5% of one core while a pass runs). A chunk
/// starts no earlier than the one before plus its steps at this rate. Settable: the cleaner reads
/// the rate after each chunk.
pub const FRAME_QUERY_STEPS_PER_SECOND: &str = "ledger_observer.frame_query_steps_per_second";
/// #422 LN-7c Q (final-query §1.2): the live frames of one statement L of the frame cleaner, read
/// when the Runtime starts.
pub const FRAME_QUERY_CHUNK_FRAMES: &str = "ledger_observer.frame_query_chunk_frames";
/// Since 0.12.205: the least time between two writes of the Runtime's whole fact store into the
/// ledger (`runtime.fact_snapshot`), in milliseconds (600 000 by default; until then a constant
/// 60 000). Each change is a record of its own the moment it is made; the whole store only shortens
/// what a start replays, so a longer time writes less and leaves a start more single records to read.
/// Settable: the host reads it at every performance tick.
pub const FACT_SNAPSHOT_INTERVAL_MS: &str = "ledger_observer.fact_snapshot_interval_ms";

/// Since 0.12.206 (Workflow #285 R4): the file in which the Runtime says which ledger records it read,
/// one bit for each sequence, at the end of its start and again at the end of its close: for the
/// rehearsal of a reclaim alone, which has to show that no start reads what is to go. An absolute path;
/// no default, and without one nothing is kept and nothing written.
pub const START_READ_LOG_PATH: &str = "ledger_observer.start_read_log_path";

/// Since 0.12.205: the whole fact store is written at most once a minute, as often as before the key,
/// and at least once an hour while it changes, which bounds what a start replays.
const FACT_SNAPSHOT_INTERVAL_RANGE: KeyRange = KeyRange::Integer {
    min: 60_000,
    max: 3_600_000,
};

/// #422 LN-7c Q: the frame queries' pace lies within 1 000 and 100 000 000 steps a second.
const FRAME_QUERY_STEPS_PER_SECOND_RANGE: KeyRange = KeyRange::Integer {
    min: 1_000,
    max: 100_000_000,
};

/// #422 LN-7c Q: a statement L asks about one frame at least and 4 096 at most.
const FRAME_QUERY_CHUNK_FRAMES_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 4_096 };

/// #422 LN-WS: a read looks at its clock every 100 steps at the most often, every million at the
/// least.
const READ_CHECK_VM_STEPS_RANGE: KeyRange = KeyRange::Integer {
    min: 100,
    max: 1_000_000,
};

/// #422 LN-WS: a history statement spans 1 024 sequences at least and 1 048 576 at most.
const HISTORY_SCAN_ROWS_RANGE: KeyRange = KeyRange::Integer {
    min: 1_024,
    max: 1_048_576,
};

/// #422 LN-9 (LEAN-L §3.7): the scrub's rate lies within 1 and 100 000 rows a second.
const SCRUB_ROWS_PER_SECOND_RANGE: KeyRange = KeyRange::Integer {
    min: 1,
    max: 100_000,
};

/// #422 LN-9: a scrub chunk holds one row at least and 4 096 at most, as a history page does.
const SCRUB_CHUNK_ROWS_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 4_096 };

/// #422 LN-9: a pass starts at most once a minute and at least once a day.
const SCRUB_PASS_INTERVAL_RANGE: KeyRange = KeyRange::Integer {
    min: 60_000,
    max: 86_400_000,
};

/// Since 0.12.193: whole-file checks lie at least an hour and at most 30 days apart.
const SCRUB_WHOLE_FILE_CHECK_INTERVAL_RANGE: KeyRange = KeyRange::Integer {
    min: 3_600_000,
    max: 2_592_000_000,
};

/// Since 0.12.200: the log's limit while the whole-file check reads a table lies within 16 MiB and
/// 64 GiB.
const SCRUB_WHOLE_FILE_CHECK_WAL_LIMIT_BYTES_RANGE: KeyRange = KeyRange::Integer {
    min: 16_777_216,
    max: 68_719_476_736,
};

/// Since 0.12.196: the scrub records its progress at most once a minute and at least once a day.
const SCRUB_PROGRESS_INTERVAL_RANGE: KeyRange = KeyRange::Integer {
    min: 60_000,
    max: 86_400_000,
};

/// Since 0.12.196: a missing round is said after a day at the earliest and a year at the latest.
const SCRUB_OVERDUE_DAYS_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 365 };

/// Since 0.12.205: a table's check reads 1 MiB a second at least and 1 GiB at most.
const SCRUB_TABLE_CHECK_BYTES_PER_SECOND_RANGE: KeyRange = KeyRange::Integer {
    min: 1_048_576,
    max: 1_073_741_824,
};

/// Since 0.12.205: it may read 64 KiB at once, the largest page of a database, at least and 256 MiB
/// at most.
const SCRUB_TABLE_CHECK_BURST_BYTES_RANGE: KeyRange = KeyRange::Integer {
    min: 65_536,
    max: 268_435_456,
};

/// Since 0.12.205: it yields at a hundredth of the physical memory at the lowest and at half of it at
/// the highest.
const SCRUB_TABLE_CHECK_MEMORY_YIELD_MILLI_RANGE: KeyRange =
    KeyRange::Integer { min: 10, max: 500 };

/// Since 0.12.205: and nowhere below 64 MiB or above 64 GiB, both for the least and for the greatest
/// that line may be.
const SCRUB_TABLE_CHECK_MEMORY_YIELD_BYTES_RANGE: KeyRange = KeyRange::Integer {
    min: 67_108_864,
    max: 68_719_476_736,
};

/// Since 0.12.205: a check that yielded begins again at that line at the earliest and at twice it at
/// the latest, so never above the physical memory for the share alone.
const SCRUB_TABLE_CHECK_MEMORY_RESUME_MILLI_RANGE: KeyRange = KeyRange::Integer {
    min: 1_000,
    max: 2_000,
};

/// Since 0.12.205: the log's growth is measured over a day at most, or (0) not at all; the section
/// check keeps any other window at [`MIN_ESTIMATE_WINDOW_MS`] at least.
const SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 86_400_000,
};

/// Since 0.12.205: the least window of the log's growth, as long as the longest time between two
/// copies of the log, at which it is measured.
const MIN_ESTIMATE_WINDOW_MS: u64 = 60_000;

/// Since 0.12.205: a table put off twice in a row is said at the earliest, one put off a hundred times
/// at the latest: never each time and never not at all.
const SCRUB_TABLE_CHECK_DEFERRALS_WARN_RANGE: KeyRange = KeyRange::Integer { min: 2, max: 100 };

/// Since 0.12.193: the write-ahead log is copied ten times a second at most and once a minute at
/// least.
const WAL_CHECKPOINT_INTERVAL_RANGE: KeyRange = KeyRange::Integer {
    min: 100,
    max: 60_000,
};

/// Since 0.12.193: the log's limit lies within 16 MiB and 16 GiB.
const WAL_LIMIT_BYTES_RANGE: KeyRange = KeyRange::Integer {
    min: 16_777_216,
    max: 17_179_869_184,
};

/// Since 0.12.193: a log over its limit is reported after a second at the earliest and a day at
/// the latest.
const WAL_OVER_LIMIT_RANGE: KeyRange = KeyRange::Integer {
    min: 1_000,
    max: 86_400_000,
};

/// #422 LN-TUNE: the writer's reply limit lies within 1 s and the 600 s the maintenance limits
/// accept.
const WRITER_REPLY_TIMEOUT_RANGE: KeyRange = KeyRange::Integer {
    min: 1_000,
    max: 600_000,
};

/// #411 A51: `read_budget_ms` lies below the writer's default reply limit; the section check
/// keeps it below the reply limit in effect too (`writer_reply_timeout_ms`, #422 LN-TUNE).
const READ_BUDGET_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 9_999 };

/// P0-LO: the open's deadline lies within 10 s and the 600 s the maintenance limits accept.
const OPEN_TIMEOUT_RANGE: KeyRange = KeyRange::Integer {
    min: 10_000,
    max: 600_000,
};

/// P0-LO: the warning line lies within a tenth of the deadline and the deadline itself.
const OPEN_WARN_RATIO_RANGE: KeyRange = KeyRange::Integer {
    min: 100,
    max: 1_000,
};

/// LN-5: a history page holds one row at least and 4096 at most.
const HISTORY_PAGE_ROWS_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 4_096 };

/// LN-8 (LEAN-L §3.7): the open authenticates one record at least and a million at most.
const OPEN_VERIFY_TAIL_RECORDS_RANGE: KeyRange = KeyRange::Integer {
    min: 1,
    max: 1_000_000,
};

/// The largest attempt count a configuration may name: the write path counts in `u32`.
const MAX_ATTEMPTS: i64 = u32::MAX as i64;

/// The section as the configuration file and the defaults file write it: every member may be
/// left out and none is unknown (M387 §5.3). Each value keeps its JSON here; the key table
/// checks its type and range, the whole-section check its rules.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerObserverFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    buffer_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    buffer_records: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    buffer: Option<BufferFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spill_batch_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dump_max_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    flush_batch_records: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    flush_batch_records_busy: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    write_attempts: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    write_retry_backoff_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    flush_attempt_stall_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    flush_lag_warn_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    health_probe_interval_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    probe_interval_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    probe_sample_keys: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    request_index_records: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status_gap_window_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tag: Option<TagFile>,
    // #411 A51 (`actingd-config` revision 8): a Runtime before A51 refuses a file that names
    // either, because the section denies unknown members.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    read_budget_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    close_timeout_ms: Option<Value>,
    // Interface anchor `actingd-config` revision 10 (contracts/component-interfaces.md): a Runtime
    // before P0-LO refuses a file that names either, because the section denies unknown members;
    // a file that names neither keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open_timeout_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open_warn_ratio_milli: Option<Value>,
    // Interface anchor `actingd-config` revision 12 (contracts/component-interfaces.md): a Runtime
    // before LN-5 refuses a file that names it, because the section denies unknown members; a
    // file that does not name it keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history_page_rows: Option<Value>,
    // Interface anchor `actingd-config` revision 12 (contracts/component-interfaces.md): a Runtime
    // before LN-TUNE refuses a file that names it, because the section denies unknown members; a
    // file that does not name it keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    writer_reply_timeout_ms: Option<Value>,
    // Interface anchor `actingd-config` revision 13 (contracts/component-interfaces.md): a Runtime
    // before LN-8 refuses a file that names it, because the section denies unknown members; a
    // file that does not name it keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open_verify_tail_records: Option<Value>,
    // LN-9 joins revision 13: a Runtime before LN-9 refuses a file that names one, because the
    // section denies unknown members; a file that names none keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_rows_per_second: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_chunk_rows: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_pass_interval_ms: Option<Value>,
    // Interface anchor `actingd-config` revision 14 (contracts/component-interfaces.md): a Runtime
    // before LN-WS refuses a file that names one, because the section denies unknown members; a
    // file that names none keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    read_check_vm_steps: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history_scan_rows: Option<Value>,
    // Interface anchor `actingd-config` revision 16 (contracts/component-interfaces.md): a Runtime
    // before LN-7c Q refuses a file that names one, because the section denies unknown members; a
    // file that names none keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame_query_steps_per_second: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame_query_chunk_frames: Option<Value>,
    // Interface anchor `actingd-config` revision 69 (contracts/component-interfaces.md): a Runtime
    // before 0.12.193 refuses a file that names one, because the section denies unknown members; a
    // file that names none keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_whole_file_check_interval_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wal_checkpoint_interval_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wal_limit_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wal_over_limit_ms: Option<Value>,
    // Interface anchor `actingd-config` revision 73 (contracts/component-interfaces.md): a Runtime
    // before 0.12.196 refuses a file that names one, because the section denies unknown members; a
    // file that names none keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_progress_interval_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_overdue_days: Option<Value>,
    // Interface anchor `actingd-config` revision 78 (contracts/component-interfaces.md): a Runtime
    // before 0.12.200 refuses a file that names it, because the section denies unknown members; a
    // file that does not name it keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_whole_file_check_wal_limit_bytes: Option<Value>,
    // Interface anchor `actingd-config` revision 80 (contracts/component-interfaces.md): a Runtime
    // before 0.12.205 refuses a file that names it, because the section denies unknown members; a
    // file that does not name it keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fact_snapshot_interval_ms: Option<Value>,
    // Interface anchor `actingd-config` revision 81 (contracts/component-interfaces.md): a Runtime
    // before 0.12.205 refuses a file that names one, because the section denies unknown members; a
    // file that names none keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_table_check_bytes_per_second: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_table_check_burst_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_table_check_memory_yield_milli: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_table_check_memory_yield_min_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_table_check_memory_yield_max_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_table_check_memory_resume_milli: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_table_check_estimate_window_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scrub_table_check_deferrals_warn: Option<Value>,
    // Interface anchor `actingd-config` revision 87 (contracts/component-interfaces.md): a Runtime
    // before 0.12.206 refuses a file that names it, because the section denies unknown members; a
    // file that does not name it keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_read_log_path: Option<Value>,
}

/// The `buffer` member: the capture queue's tiers.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BufferFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tier1_ratio: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tier2_ratio: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tier3_ratio: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hysteresis_ratio: Option<Value>,
}

/// The `tag` member: which workbench keys are tagged.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TagFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workbench_patterns: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reobserve_prefixes: Option<Value>,
}

/// Read when the ledger opens: the capture queue, the writer and its probe exist before any
/// instruction value is restored (§15: "the queue exists before the ledger opens").
const AT_OPEN: Settable = Settable::No(NotSettable::BeforeLedgerOpen);
/// Read where it is used, by a probe or a status read (§15: "probe periods true").
const WHEN_USED: Settable = Settable::Yes;
/// At least one, in the key's unit.
const POSITIVE: KeyRange = KeyRange::Integer {
    min: 1,
    max: i64::MAX,
};

const fn row(
    name: &'static str,
    value_type: ValueType,
    range: KeyRange,
    settable: Settable,
    reader: &'static str,
) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::File,
        settable,
        reader,
        since: "0.12.0",
    }
}

/// One row per key of the section, in the order of `contracts/ledger-observer.md` §15.
pub(crate) static ROWS: &[KeyRow] = &[
    row(BUFFER_BYTES, ValueType::Integer, POSITIVE, AT_OPEN, "AO-2"),
    row(
        BUFFER_RECORDS,
        ValueType::Integer,
        POSITIVE,
        AT_OPEN,
        "AO-2",
    ),
    row(
        BUFFER_TIER1_RATIO,
        ValueType::Decimal,
        KeyRange::Any,
        AT_OPEN,
        "AO-2",
    ),
    row(
        BUFFER_TIER2_RATIO,
        ValueType::Decimal,
        KeyRange::Any,
        AT_OPEN,
        "AO-2",
    ),
    row(
        BUFFER_TIER3_RATIO,
        ValueType::Decimal,
        KeyRange::Any,
        AT_OPEN,
        "AO-2",
    ),
    row(
        BUFFER_HYSTERESIS_RATIO,
        ValueType::Decimal,
        KeyRange::Any,
        AT_OPEN,
        "AO-2",
    ),
    row(
        SPILL_BATCH_BYTES,
        ValueType::Integer,
        POSITIVE,
        AT_OPEN,
        "AO-2",
    ),
    row(
        DUMP_MAX_BYTES,
        ValueType::Integer,
        POSITIVE,
        AT_OPEN,
        "AO-1",
    ),
    row(
        FLUSH_BATCH_RECORDS,
        ValueType::Integer,
        POSITIVE,
        AT_OPEN,
        "AO-2",
    ),
    row(
        FLUSH_BATCH_RECORDS_BUSY,
        ValueType::Integer,
        POSITIVE,
        AT_OPEN,
        "AO-2",
    ),
    row(
        WRITE_ATTEMPTS,
        ValueType::Integer,
        KeyRange::Integer {
            min: 1,
            max: MAX_ATTEMPTS,
        },
        AT_OPEN,
        "AO-1",
    ),
    row(
        WRITE_RETRY_BACKOFF_MS,
        ValueType::List,
        KeyRange::Any,
        AT_OPEN,
        "AO-1",
    ),
    row(
        FLUSH_ATTEMPT_STALL_MS,
        ValueType::DurationMs,
        POSITIVE,
        AT_OPEN,
        "AO-1",
    ),
    row(
        FLUSH_LAG_WARN_MS,
        ValueType::DurationMs,
        POSITIVE,
        WHEN_USED,
        "AO-8",
    ),
    row(
        HEALTH_PROBE_INTERVAL_MS,
        ValueType::DurationMs,
        POSITIVE,
        AT_OPEN,
        "AO-1",
    ),
    row(
        PROBE_INTERVAL_MS,
        ValueType::DurationMs,
        POSITIVE,
        WHEN_USED,
        "AO-8",
    ),
    row(
        PROBE_SAMPLE_KEYS,
        ValueType::Integer,
        POSITIVE,
        WHEN_USED,
        "AO-8",
    ),
    row(
        REQUEST_INDEX_RECORDS,
        ValueType::Integer,
        POSITIVE,
        AT_OPEN,
        "AO-2",
    ),
    row(
        STATUS_GAP_WINDOW_MS,
        ValueType::DurationMs,
        POSITIVE,
        WHEN_USED,
        "AO-8",
    ),
    row(
        TAG_WORKBENCH_PATTERNS,
        ValueType::List,
        KeyRange::Any,
        AT_OPEN,
        "AO-2",
    ),
    row(
        TAG_REOBSERVE_PREFIXES,
        ValueType::List,
        KeyRange::Any,
        AT_OPEN,
        "AO-5",
    ),
    // #411 A51: read when the ledger opens, as the writer's other limits are.
    row_since(READ_BUDGET_MS, READ_BUDGET_RANGE, "A51", "0.12.9"),
    row_since(CLOSE_TIMEOUT_MS, POSITIVE, "A51", "0.12.9"),
    // P0-LO: the start's ledger open reads both before any instruction value is restored.
    row_since(OPEN_TIMEOUT_MS, OPEN_TIMEOUT_RANGE, "P0-LO", "0.12.11"),
    KeyRow {
        name: KeyName::Exact(OPEN_WARN_RATIO_MILLI),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: OPEN_WARN_RATIO_RANGE,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader: "P0-LO",
        since: "0.12.11",
    },
    // LN-5: read when the ledger opens, as the writer's other limits are.
    KeyRow {
        name: KeyName::Exact(HISTORY_PAGE_ROWS),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: HISTORY_PAGE_ROWS_RANGE,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader: "LN-5",
        since: "0.12.13",
    },
    // #422 LN-TUNE: read when the ledger opens, as the writer's other limits are.
    row_since(
        WRITER_REPLY_TIMEOUT_MS,
        WRITER_REPLY_TIMEOUT_RANGE,
        "LN-TUNE",
        "0.12.13",
    ),
    // #422 LN-8: read when the ledger opens; it bounds that open.
    KeyRow {
        name: KeyName::Exact(OPEN_VERIFY_TAIL_RECORDS),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: OPEN_VERIFY_TAIL_RECORDS_RANGE,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader: "LN-8",
        since: "0.12.14",
    },
    // #422 LN-9: the rate is read before each chunk (settable); the chunk's rows and the pass
    // interval when the ledger opens, as the writer's other limits are.
    KeyRow {
        name: KeyName::Exact(SCRUB_ROWS_PER_SECOND),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: SCRUB_ROWS_PER_SECOND_RANGE,
        default: DefaultSource::File,
        settable: WHEN_USED,
        reader: "LN-9",
        since: "0.12.14",
    },
    KeyRow {
        name: KeyName::Exact(SCRUB_CHUNK_ROWS),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: SCRUB_CHUNK_ROWS_RANGE,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader: "LN-9",
        since: "0.12.14",
    },
    row_since(
        SCRUB_PASS_INTERVAL_MS,
        SCRUB_PASS_INTERVAL_RANGE,
        "LN-9",
        "0.12.14",
    ),
    // #422 LN-WS: read when the ledger opens, as the writer's other limits are.
    KeyRow {
        name: KeyName::Exact(READ_CHECK_VM_STEPS),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: READ_CHECK_VM_STEPS_RANGE,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader: "LN-WS",
        since: "0.12.15",
    },
    KeyRow {
        name: KeyName::Exact(HISTORY_SCAN_ROWS),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: HISTORY_SCAN_ROWS_RANGE,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader: "LN-WS",
        since: "0.12.15",
    },
    // #422 LN-7c Q: the frame cleaner reads its pace after each chunk (settable) and its chunk
    // when the Runtime starts.
    KeyRow {
        name: KeyName::Exact(FRAME_QUERY_STEPS_PER_SECOND),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: FRAME_QUERY_STEPS_PER_SECOND_RANGE,
        default: DefaultSource::File,
        settable: WHEN_USED,
        reader: "LN-7c Q",
        since: "0.12.17",
    },
    KeyRow {
        name: KeyName::Exact(FRAME_QUERY_CHUNK_FRAMES),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: FRAME_QUERY_CHUNK_FRAMES_RANGE,
        default: DefaultSource::File,
        settable: Settable::No(NotSettable::ReadAtAssembly),
        reader: "LN-7c Q",
        since: "0.12.17",
    },
    // Since 0.12.193: read when the ledger opens, as the scrub's other limits are.
    row_since(
        SCRUB_WHOLE_FILE_CHECK_INTERVAL_MS,
        SCRUB_WHOLE_FILE_CHECK_INTERVAL_RANGE,
        "WAL-1227",
        "0.12.193",
    ),
    row_since(
        WAL_CHECKPOINT_INTERVAL_MS,
        WAL_CHECKPOINT_INTERVAL_RANGE,
        "WAL-1227",
        "0.12.193",
    ),
    KeyRow {
        name: KeyName::Exact(WAL_LIMIT_BYTES),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: WAL_LIMIT_BYTES_RANGE,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader: "WAL-1227",
        since: "0.12.193",
    },
    row_since(
        WAL_OVER_LIMIT_MS,
        WAL_OVER_LIMIT_RANGE,
        "WAL-1227",
        "0.12.193",
    ),
    // Since 0.12.196: read when the ledger opens, as the scrub's other limits are.
    row_since(
        SCRUB_PROGRESS_INTERVAL_MS,
        SCRUB_PROGRESS_INTERVAL_RANGE,
        "SCRUB-1227",
        "0.12.196",
    ),
    KeyRow {
        name: KeyName::Exact(SCRUB_OVERDUE_DAYS),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: SCRUB_OVERDUE_DAYS_RANGE,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader: "SCRUB-1227",
        since: "0.12.196",
    },
    // Since 0.12.200: read when the ledger opens, as the log's other limit is.
    KeyRow {
        name: KeyName::Exact(SCRUB_WHOLE_FILE_CHECK_WAL_LIMIT_BYTES),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: SCRUB_WHOLE_FILE_CHECK_WAL_LIMIT_BYTES_RANGE,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader: "SCRUB-1228",
        since: "0.12.200",
    },
    // Since 0.12.205: read at every performance tick, where the host decides whether the store of its
    // facts is due.
    KeyRow {
        name: KeyName::Exact(FACT_SNAPSHOT_INTERVAL_MS),
        file_path: FilePath::Key,
        value_type: ValueType::DurationMs,
        range: FACT_SNAPSHOT_INTERVAL_RANGE,
        default: DefaultSource::File,
        settable: WHEN_USED,
        reader: "#285 S1",
        since: "0.12.205",
    },
    // Since 0.12.205: read when the ledger opens, as the scrub's other limits are.
    table_check_row(
        SCRUB_TABLE_CHECK_BYTES_PER_SECOND,
        ValueType::Integer,
        SCRUB_TABLE_CHECK_BYTES_PER_SECOND_RANGE,
    ),
    table_check_row(
        SCRUB_TABLE_CHECK_BURST_BYTES,
        ValueType::Integer,
        SCRUB_TABLE_CHECK_BURST_BYTES_RANGE,
    ),
    table_check_row(
        SCRUB_TABLE_CHECK_MEMORY_YIELD_MILLI,
        ValueType::Integer,
        SCRUB_TABLE_CHECK_MEMORY_YIELD_MILLI_RANGE,
    ),
    table_check_row(
        SCRUB_TABLE_CHECK_MEMORY_YIELD_MIN_BYTES,
        ValueType::Integer,
        SCRUB_TABLE_CHECK_MEMORY_YIELD_BYTES_RANGE,
    ),
    table_check_row(
        SCRUB_TABLE_CHECK_MEMORY_YIELD_MAX_BYTES,
        ValueType::Integer,
        SCRUB_TABLE_CHECK_MEMORY_YIELD_BYTES_RANGE,
    ),
    table_check_row(
        SCRUB_TABLE_CHECK_MEMORY_RESUME_MILLI,
        ValueType::Integer,
        SCRUB_TABLE_CHECK_MEMORY_RESUME_MILLI_RANGE,
    ),
    table_check_row(
        SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_MS,
        ValueType::DurationMs,
        SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_RANGE,
    ),
    table_check_row(
        SCRUB_TABLE_CHECK_DEFERRALS_WARN,
        ValueType::Integer,
        SCRUB_TABLE_CHECK_DEFERRALS_WARN_RANGE,
    ),
    // Since 0.12.206: read before the ledger opens, whose own reads it is about. No default: a file
    // that does not name it renders no row.
    KeyRow {
        name: KeyName::Exact(START_READ_LOG_PATH),
        file_path: FilePath::Key,
        value_type: ValueType::String,
        range: KeyRange::Any,
        default: DefaultSource::None,
        settable: AT_OPEN,
        reader: "#285 R4",
        since: "0.12.206",
    },
];

/// A key of the scrub's check of a table (since 0.12.205), read when the ledger opens.
const fn table_check_row(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader: "SCRUB-0102",
        since: "0.12.205",
    }
}

/// A milliseconds key read when the ledger opens, with the release that added its row.
const fn row_since(
    name: &'static str,
    range: KeyRange,
    reader: &'static str,
    since: &'static str,
) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type: ValueType::DurationMs,
        range,
        default: DefaultSource::File,
        settable: AT_OPEN,
        reader,
        since,
    }
}

/// The capture queue's tiers (§7).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaptureTiers {
    pub tier1_ratio: f64,
    pub tier2_ratio: f64,
    pub tier3_ratio: f64,
    pub hysteresis_ratio: f64,
}

/// The `ledger_observer` section in effect, read and checked whole.
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerObserverConfig {
    pub buffer_bytes: u64,
    pub buffer_records: u64,
    pub tiers: CaptureTiers,
    pub spill_batch_bytes: u64,
    pub dump_max_bytes: u64,
    pub flush_batch_records: u64,
    pub flush_batch_records_busy: u64,
    pub write_attempts: u32,
    pub write_retry_backoff_ms: Vec<u64>,
    pub flush_attempt_stall_ms: u64,
    pub flush_lag_warn_ms: u64,
    pub health_probe_interval_ms: u64,
    pub probe_interval_ms: u64,
    pub probe_sample_keys: u64,
    pub request_index_records: u64,
    pub status_gap_window_ms: u64,
    pub tag_workbench_patterns: Vec<String>,
    pub tag_reobserve_prefixes: Vec<String>,
    /// #411 A51.
    pub read_budget_ms: u64,
    pub close_timeout_ms: u64,
    /// P0-LO: the deadline of the start's ledger open.
    pub open_timeout_ms: u64,
    /// P0-LO: an open whose measured time exceeds `open_timeout_ms` × this / 1000 writes
    /// `ledger_open_slow`.
    pub open_warn_ratio_milli: u64,
    /// LN-5 (#422): the rows of one page of a history read.
    pub history_page_rows: u64,
    /// #422 LN-TUNE: how long a caller waits for one reply of the ledger writer.
    pub writer_reply_timeout_ms: u64,
    /// #422 LN-8: how many of the newest records the start's ledger open authenticates.
    pub open_verify_tail_records: u64,
    /// #422 LN-9: the rows per second of the ledger's background scrub.
    pub scrub_rows_per_second: u64,
    /// #422 LN-9: the rows of one scrub chunk.
    pub scrub_chunk_rows: u64,
    /// #422 LN-9: the least time from the start of one scrub pass to the start of the next.
    pub scrub_pass_interval_ms: u64,
    /// #422 LN-WS: the SQLite virtual-machine steps between two looks at the clock of a read that
    /// serves a Runtime request.
    pub read_check_vm_steps: u64,
    /// #422 LN-WS: the sequences one history statement of a view page spans at most.
    pub history_scan_rows: u64,
    /// #422 LN-7c Q: the SQLite steps per second of the frame cleaner's ledger queries.
    pub frame_query_steps_per_second: u64,
    /// #422 LN-7c Q: the live frames of one statement L of the frame cleaner.
    pub frame_query_chunk_frames: u64,
    /// Since 0.12.193: the least time between two whole-file checks of the scrub.
    pub scrub_whole_file_check_interval_ms: u64,
    /// Since 0.12.193: the time from one background copy of the write-ahead log to the next.
    pub wal_checkpoint_interval_ms: u64,
    /// Since 0.12.193: the write-ahead log's limit.
    pub wal_limit_bytes: u64,
    /// Since 0.12.193: how long the log may stay over its limit before it is reported.
    pub wal_over_limit_ms: u64,
    /// Since 0.12.196: how often at most the scrub records its progress.
    pub scrub_progress_interval_ms: u64,
    /// Since 0.12.196: after how many days a missing round of the scrub is said.
    pub scrub_overdue_days: u64,
    /// Since 0.12.200: the write-ahead log's limit while the scrub's whole-file check reads a table,
    /// never below `wal_limit_bytes`.
    pub scrub_whole_file_check_wal_limit_bytes: u64,
    /// Since 0.12.205: the least time between two writes of the Runtime's whole fact store.
    pub fact_snapshot_interval_ms: u64,
    /// Since 0.12.205: how many bytes a second the scrub's check of a table reads, and how many at
    /// once before it waits.
    pub scrub_table_check_bytes_per_second: u64,
    pub scrub_table_check_burst_bytes: u64,
    /// Since 0.12.205: the share of the physical memory, in thousandths, at or below which available
    /// memory makes that check yield, the least and the greatest that line may be, and the share of it
    /// at which the check begins again.
    pub scrub_table_check_memory_yield_milli: u64,
    pub scrub_table_check_memory_yield_min_bytes: u64,
    pub scrub_table_check_memory_yield_max_bytes: u64,
    pub scrub_table_check_memory_resume_milli: u64,
    /// Since 0.12.205: over how long the log's growth is measured for the estimate before each table;
    /// 0: nothing is estimated.
    pub scrub_table_check_estimate_window_ms: u64,
    /// Since 0.12.205: after how many deferrals of one table in a row that is said, and after how many
    /// for its estimate it is begun all the same.
    pub scrub_table_check_deferrals_warn: u64,
    /// Since 0.12.206: where the Runtime says which ledger records it read; `None`: nowhere.
    pub start_read_log_path: Option<PathBuf>,
}

fn invalid(key: &str, problem: ConfigValueProblem) -> ConfigFailure {
    ConfigFailure::invalid_value(key, problem)
}

/// The values of the section's keys, read one by one from the configuration in effect.
struct Reader<'a> {
    value: &'a dyn Fn(&str) -> Option<FactScalar>,
}

impl Reader<'_> {
    fn scalar(&self, key: &str) -> Result<FactScalar, ConfigFailure> {
        (self.value)(key).ok_or_else(|| invalid(key, ConfigValueProblem::WrongType))
    }

    fn count(&self, key: &str) -> Result<u64, ConfigFailure> {
        match self.scalar(key)? {
            FactScalar::Integer(number) => {
                u64::try_from(number).map_err(|_| invalid(key, ConfigValueProblem::OutOfRange))
            }
            _ => Err(invalid(key, ConfigValueProblem::WrongType)),
        }
    }

    fn duration(&self, key: &str) -> Result<u64, ConfigFailure> {
        match self.scalar(key)? {
            FactScalar::DurationMs(ms) => Ok(ms),
            _ => Err(invalid(key, ConfigValueProblem::WrongType)),
        }
    }

    /// A list or decimal key's value, from its canonical JSON text.
    fn json(&self, key: &str) -> Result<Value, ConfigFailure> {
        match self.scalar(key)? {
            FactScalar::String(text) => serde_json::from_str::<Value>(&text)
                .map_err(|_| invalid(key, ConfigValueProblem::WrongType)),
            _ => Err(invalid(key, ConfigValueProblem::WrongType)),
        }
    }

    fn ratio(&self, key: &str) -> Result<f64, ConfigFailure> {
        self.json(key)?
            .as_f64()
            .ok_or_else(|| invalid(key, ConfigValueProblem::WrongType))
    }

    fn waits(&self, key: &str) -> Result<Vec<u64>, ConfigFailure> {
        match self.json(key)? {
            Value::Array(items) => items
                .iter()
                .map(|item| {
                    item.as_u64()
                        .ok_or_else(|| invalid(key, ConfigValueProblem::WrongType))
                })
                .collect(),
            _ => Err(invalid(key, ConfigValueProblem::WrongType)),
        }
    }

    /// A list of key patterns or prefixes: each a non-empty text without space or control
    /// characters.
    fn keys(&self, key: &str) -> Result<Vec<String>, ConfigFailure> {
        let Value::Array(items) = self.json(key)? else {
            return Err(invalid(key, ConfigValueProblem::WrongType));
        };
        items
            .into_iter()
            .map(|item| match item {
                Value::String(text)
                    if !text.is_empty()
                        && !text.chars().any(|character| {
                            character.is_whitespace() || character.is_control()
                        }) =>
                {
                    Ok(text)
                }
                Value::String(_) => Err(invalid(key, ConfigValueProblem::SectionCheck)),
                _ => Err(invalid(key, ConfigValueProblem::WrongType)),
            })
            .collect()
    }

    /// An absolute path that may not be set.
    fn path(&self, key: &str) -> Result<Option<PathBuf>, ConfigFailure> {
        match (self.value)(key) {
            None => Ok(None),
            Some(FactScalar::String(text)) => {
                let path = PathBuf::from(text);
                if path.is_absolute() {
                    Ok(Some(path))
                } else {
                    Err(invalid(key, ConfigValueProblem::SectionCheck))
                }
            }
            Some(_) => Err(invalid(key, ConfigValueProblem::WrongType)),
        }
    }
}

impl LedgerObserverConfig {
    /// The section from `value` (the configuration in effect), checked whole (M387 §5.3).
    pub fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        let reader = Reader { value };
        let tiers = CaptureTiers {
            tier1_ratio: reader.ratio(BUFFER_TIER1_RATIO)?,
            tier2_ratio: reader.ratio(BUFFER_TIER2_RATIO)?,
            tier3_ratio: reader.ratio(BUFFER_TIER3_RATIO)?,
            hysteresis_ratio: reader.ratio(BUFFER_HYSTERESIS_RATIO)?,
        };
        // The tiers rise strictly within (0, 1]; each release line, tier × (1 − hysteresis),
        // lies below its activation line (§7 "configuration check").
        let tier1_rises = tiers.tier1_ratio > 0.0 && tiers.tier1_ratio < tiers.tier2_ratio;
        let tier2_rises = tiers.tier2_ratio < tiers.tier3_ratio;
        let tier3_within = tiers.tier3_ratio <= 1.0;
        let hysteresis_within = tiers.hysteresis_ratio > 0.0 && tiers.hysteresis_ratio < 1.0;
        for (holds, key) in [
            (tier1_rises, BUFFER_TIER1_RATIO),
            (tier2_rises, BUFFER_TIER2_RATIO),
            (tier3_within, BUFFER_TIER3_RATIO),
            (hysteresis_within, BUFFER_HYSTERESIS_RATIO),
        ] {
            if !holds {
                return Err(invalid(key, ConfigValueProblem::SectionCheck));
            }
        }
        let buffer_bytes = reader.count(BUFFER_BYTES)?;
        let spill_batch_bytes = reader.count(SPILL_BATCH_BYTES)?;
        // Tier 3 − tier 2 leaves room for at least one spill batch (§7).
        let spill_room = (tiers.tier3_ratio - tiers.tier2_ratio) * (buffer_bytes as f64);
        if spill_room < spill_batch_bytes as f64 {
            return Err(invalid(SPILL_BATCH_BYTES, ConfigValueProblem::SectionCheck));
        }
        let write_attempts = u32::try_from(reader.count(WRITE_ATTEMPTS)?)
            .map_err(|_| invalid(WRITE_ATTEMPTS, ConfigValueProblem::OutOfRange))?;
        let write_retry_backoff_ms = reader.waits(WRITE_RETRY_BACKOFF_MS)?;
        // One wait before each attempt, the first included (§9.1).
        if usize::try_from(write_attempts).ok() != Some(write_retry_backoff_ms.len()) {
            return Err(invalid(
                WRITE_RETRY_BACKOFF_MS,
                ConfigValueProblem::SectionCheck,
            ));
        }
        // #411 A51: a read stops before its caller stops waiting for it (#422 LN-TUNE: the
        // reply limit in effect), and the close waits longer than one read.
        let writer_reply_timeout_ms = reader.duration(WRITER_REPLY_TIMEOUT_MS)?;
        let read_budget_ms = reader.duration(READ_BUDGET_MS)?;
        if read_budget_ms == 0 || read_budget_ms >= writer_reply_timeout_ms {
            return Err(invalid(READ_BUDGET_MS, ConfigValueProblem::SectionCheck));
        }
        let close_timeout_ms = reader.duration(CLOSE_TIMEOUT_MS)?;
        if close_timeout_ms <= read_budget_ms {
            return Err(invalid(CLOSE_TIMEOUT_MS, ConfigValueProblem::SectionCheck));
        }
        // Since 0.12.200: the whole-file check, whose snapshot holds the log, lets it grow at least
        // as far as it may without one.
        let wal_limit_bytes = reader.count(WAL_LIMIT_BYTES)?;
        let scrub_whole_file_check_wal_limit_bytes =
            reader.count(SCRUB_WHOLE_FILE_CHECK_WAL_LIMIT_BYTES)?;
        if scrub_whole_file_check_wal_limit_bytes < wal_limit_bytes {
            return Err(invalid(
                SCRUB_WHOLE_FILE_CHECK_WAL_LIMIT_BYTES,
                ConfigValueProblem::SectionCheck,
            ));
        }
        // Since 0.12.205: the line at which a table's check yields has room between its bounds, and a
        // window of the log's growth spans at least two of the copies it is measured at.
        let scrub_table_check_memory_yield_min_bytes =
            reader.count(SCRUB_TABLE_CHECK_MEMORY_YIELD_MIN_BYTES)?;
        let scrub_table_check_memory_yield_max_bytes =
            reader.count(SCRUB_TABLE_CHECK_MEMORY_YIELD_MAX_BYTES)?;
        if scrub_table_check_memory_yield_max_bytes < scrub_table_check_memory_yield_min_bytes {
            return Err(invalid(
                SCRUB_TABLE_CHECK_MEMORY_YIELD_MAX_BYTES,
                ConfigValueProblem::SectionCheck,
            ));
        }
        let scrub_table_check_estimate_window_ms =
            reader.duration(SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_MS)?;
        if (1..MIN_ESTIMATE_WINDOW_MS).contains(&scrub_table_check_estimate_window_ms) {
            return Err(invalid(
                SCRUB_TABLE_CHECK_ESTIMATE_WINDOW_MS,
                ConfigValueProblem::SectionCheck,
            ));
        }
        Ok(Self {
            buffer_bytes,
            buffer_records: reader.count(BUFFER_RECORDS)?,
            tiers,
            spill_batch_bytes,
            dump_max_bytes: reader.count(DUMP_MAX_BYTES)?,
            flush_batch_records: reader.count(FLUSH_BATCH_RECORDS)?,
            flush_batch_records_busy: reader.count(FLUSH_BATCH_RECORDS_BUSY)?,
            write_attempts,
            write_retry_backoff_ms,
            flush_attempt_stall_ms: reader.duration(FLUSH_ATTEMPT_STALL_MS)?,
            flush_lag_warn_ms: reader.duration(FLUSH_LAG_WARN_MS)?,
            health_probe_interval_ms: reader.duration(HEALTH_PROBE_INTERVAL_MS)?,
            probe_interval_ms: reader.duration(PROBE_INTERVAL_MS)?,
            probe_sample_keys: reader.count(PROBE_SAMPLE_KEYS)?,
            request_index_records: reader.count(REQUEST_INDEX_RECORDS)?,
            status_gap_window_ms: reader.duration(STATUS_GAP_WINDOW_MS)?,
            tag_workbench_patterns: reader.keys(TAG_WORKBENCH_PATTERNS)?,
            tag_reobserve_prefixes: reader.keys(TAG_REOBSERVE_PREFIXES)?,
            read_budget_ms,
            close_timeout_ms,
            open_timeout_ms: reader.duration(OPEN_TIMEOUT_MS)?,
            open_warn_ratio_milli: reader.count(OPEN_WARN_RATIO_MILLI)?,
            history_page_rows: reader.count(HISTORY_PAGE_ROWS)?,
            writer_reply_timeout_ms,
            open_verify_tail_records: reader.count(OPEN_VERIFY_TAIL_RECORDS)?,
            scrub_rows_per_second: reader.count(SCRUB_ROWS_PER_SECOND)?,
            scrub_chunk_rows: reader.count(SCRUB_CHUNK_ROWS)?,
            scrub_pass_interval_ms: reader.duration(SCRUB_PASS_INTERVAL_MS)?,
            read_check_vm_steps: reader.count(READ_CHECK_VM_STEPS)?,
            history_scan_rows: reader.count(HISTORY_SCAN_ROWS)?,
            frame_query_steps_per_second: reader.count(FRAME_QUERY_STEPS_PER_SECOND)?,
            frame_query_chunk_frames: reader.count(FRAME_QUERY_CHUNK_FRAMES)?,
            scrub_whole_file_check_interval_ms: reader
                .duration(SCRUB_WHOLE_FILE_CHECK_INTERVAL_MS)?,
            wal_checkpoint_interval_ms: reader.duration(WAL_CHECKPOINT_INTERVAL_MS)?,
            wal_limit_bytes,
            wal_over_limit_ms: reader.duration(WAL_OVER_LIMIT_MS)?,
            scrub_progress_interval_ms: reader.duration(SCRUB_PROGRESS_INTERVAL_MS)?,
            scrub_overdue_days: reader.count(SCRUB_OVERDUE_DAYS)?,
            scrub_whole_file_check_wal_limit_bytes,
            fact_snapshot_interval_ms: reader.duration(FACT_SNAPSHOT_INTERVAL_MS)?,
            scrub_table_check_bytes_per_second: reader.count(SCRUB_TABLE_CHECK_BYTES_PER_SECOND)?,
            scrub_table_check_burst_bytes: reader.count(SCRUB_TABLE_CHECK_BURST_BYTES)?,
            scrub_table_check_memory_yield_milli: reader
                .count(SCRUB_TABLE_CHECK_MEMORY_YIELD_MILLI)?,
            scrub_table_check_memory_yield_min_bytes,
            scrub_table_check_memory_yield_max_bytes,
            scrub_table_check_memory_resume_milli: reader
                .count(SCRUB_TABLE_CHECK_MEMORY_RESUME_MILLI)?,
            scrub_table_check_estimate_window_ms,
            scrub_table_check_deferrals_warn: reader.count(SCRUB_TABLE_CHECK_DEFERRALS_WARN)?,
            start_read_log_path: reader.path(START_READ_LOG_PATH)?,
        })
    }
}
