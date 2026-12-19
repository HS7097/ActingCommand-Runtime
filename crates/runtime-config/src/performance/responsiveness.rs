// SPDX-License-Identifier: AGPL-3.0-only

//! `performance.responsiveness.*` (Workflow #385 P-c, PERF §10.2): the responsiveness estimate's
//! window and smoothing, the host probes, the scored signals and their baselines. P-m reads them.
//! Since 0.12.179 (`actingd-config` revision 59): `signals.touch_response.slow.*` and
//! `signals.capture_acquire.slow.*`, the slow judgment of each of the two signals; revision 60
//! adds `slow.exempt_host_score` to each.

use super::{AT_START, Values, at_least, between, failure, integer_within, row, rule};
use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::{KeyRange, KeyRow, ValueType};
use serde_json::Value;
use std::collections::BTreeMap;

/// A signal's initial baseline per capture backend (an object with a `default` member).
pub const CAPTURE_ACQUIRE_INITIAL_BASELINE_US: &str =
    "performance.responsiveness.signals.capture_acquire.initial_baseline_us";
/// The touch response's initial baseline per backend (an object with a `default` member).
pub const TOUCH_RESPONSE_INITIAL_BASELINE_US: &str =
    "performance.responsiveness.signals.touch_response.initial_baseline_us";
pub const BASELINE_MIN_SAMPLES: &str = "performance.responsiveness.baseline.min_samples";
pub const BASELINE_WINDOW_SAMPLES: &str = "performance.responsiveness.baseline.window_samples";
pub const BASELINE_CLAMP_MIN_MILLI: &str = "performance.responsiveness.baseline.clamp_min_milli";
pub const BASELINE_CLAMP_MAX_MILLI: &str = "performance.responsiveness.baseline.clamp_max_milli";

/// The member every per-backend baseline object holds: the value of a backend it does not name.
const DEFAULT_BACKEND: &str = "default";

const READER: &str = "P-m";

const fn flag(name: &'static str) -> KeyRow {
    row(name, ValueType::Boolean, KeyRange::Any, AT_START, READER)
}

const fn integer(name: &'static str, range: KeyRange) -> KeyRow {
    row(name, ValueType::Integer, range, AT_START, READER)
}

const fn duration(name: &'static str, range: KeyRange) -> KeyRow {
    row(name, ValueType::DurationMs, range, AT_START, READER)
}

/// The keys of one signal's slow judgment (`signals.<signal>.slow.*`).
struct SlowKeys {
    enabled: &'static str,
    ratio_milli: &'static str,
    floor_us: &'static str,
    quantile: &'static str,
    sustain_ms: &'static str,
    recover_ms: &'static str,
    /// Since `actingd-config` revision 60.
    exempt_host_score: &'static str,
}

const TOUCH_RESPONSE_SLOW: SlowKeys = SlowKeys {
    enabled: "performance.responsiveness.signals.touch_response.slow.enabled",
    ratio_milli: "performance.responsiveness.signals.touch_response.slow.ratio_milli",
    floor_us: "performance.responsiveness.signals.touch_response.slow.floor_us",
    quantile: "performance.responsiveness.signals.touch_response.slow.quantile",
    sustain_ms: "performance.responsiveness.signals.touch_response.slow.sustain_ms",
    recover_ms: "performance.responsiveness.signals.touch_response.slow.recover_ms",
    exempt_host_score: "performance.responsiveness.signals.touch_response.slow.exempt_host_score",
};

const CAPTURE_ACQUIRE_SLOW: SlowKeys = SlowKeys {
    enabled: "performance.responsiveness.signals.capture_acquire.slow.enabled",
    ratio_milli: "performance.responsiveness.signals.capture_acquire.slow.ratio_milli",
    floor_us: "performance.responsiveness.signals.capture_acquire.slow.floor_us",
    quantile: "performance.responsiveness.signals.capture_acquire.slow.quantile",
    sustain_ms: "performance.responsiveness.signals.capture_acquire.slow.sustain_ms",
    recover_ms: "performance.responsiveness.signals.capture_acquire.slow.recover_ms",
    exempt_host_score: "performance.responsiveness.signals.capture_acquire.slow.exempt_host_score",
};

/// The release from which the slow judgment's keys have their rows.
const SLOW_SINCE: &str = "0.12.179";

/// `row` from [`SLOW_SINCE`].
const fn slow_row(row: KeyRow) -> KeyRow {
    KeyRow {
        since: SLOW_SINCE,
        ..row
    }
}

pub(crate) static ROWS: &[KeyRow] = &[
    duration("performance.responsiveness.window_ms", at_least(1)),
    integer("performance.responsiveness.min_window_samples", at_least(1)),
    integer(
        "performance.responsiveness.ewma_alpha_milli",
        between(1, 1_000),
    ),
    duration("performance.responsiveness.emu_stale_ms", at_least(1)),
    flag("performance.responsiveness.host_probe.timer.enabled"),
    duration(
        "performance.responsiveness.host_probe.timer.interval_ms",
        at_least(1),
    ),
    integer(
        "performance.responsiveness.host_probe.timer.burst",
        at_least(1),
    ),
    duration(
        "performance.responsiveness.host_probe.timer.period_ms",
        at_least(1),
    ),
    integer(
        "performance.responsiveness.host_probe.timer.initial_baseline_us",
        at_least(1),
    ),
    integer(
        "performance.responsiveness.host_probe.timer.allowance_milli",
        at_least(0),
    ),
    integer(
        "performance.responsiveness.host_probe.timer.slack_us",
        at_least(0),
    ),
    flag("performance.responsiveness.host_probe.message.enabled"),
    duration(
        "performance.responsiveness.host_probe.message.interval_ms",
        at_least(1),
    ),
    integer(
        "performance.responsiveness.host_probe.message.burst",
        at_least(1),
    ),
    integer(
        "performance.responsiveness.host_probe.message.initial_baseline_us",
        at_least(1),
    ),
    integer(
        "performance.responsiveness.host_probe.message.allowance_milli",
        at_least(0),
    ),
    integer(
        "performance.responsiveness.host_probe.message.slack_us",
        at_least(0),
    ),
    flag("performance.responsiveness.signals.capture_acquire.enabled"),
    row(
        CAPTURE_ACQUIRE_INITIAL_BASELINE_US,
        ValueType::Object,
        KeyRange::Any,
        AT_START,
        READER,
    ),
    integer(
        "performance.responsiveness.signals.capture_acquire.allowance_milli",
        at_least(0),
    ),
    integer(
        "performance.responsiveness.signals.capture_acquire.slack_us",
        at_least(0),
    ),
    slow_row(flag(CAPTURE_ACQUIRE_SLOW.enabled)),
    slow_row(integer(CAPTURE_ACQUIRE_SLOW.ratio_milli, at_least(1_000))),
    slow_row(integer(CAPTURE_ACQUIRE_SLOW.floor_us, at_least(0))),
    slow_row(integer(CAPTURE_ACQUIRE_SLOW.quantile, between(0, 100))),
    slow_row(duration(CAPTURE_ACQUIRE_SLOW.sustain_ms, at_least(1))),
    slow_row(duration(CAPTURE_ACQUIRE_SLOW.recover_ms, at_least(1))),
    slow_row(flag(CAPTURE_ACQUIRE_SLOW.exempt_host_score)),
    flag("performance.responsiveness.signals.touch_response.enabled"),
    row(
        TOUCH_RESPONSE_INITIAL_BASELINE_US,
        ValueType::Object,
        KeyRange::Any,
        AT_START,
        READER,
    ),
    integer(
        "performance.responsiveness.signals.touch_response.allowance_milli",
        at_least(0),
    ),
    integer(
        "performance.responsiveness.signals.touch_response.slack_us",
        at_least(0),
    ),
    flag("performance.responsiveness.signals.touch_response.score_gestures"),
    slow_row(flag(TOUCH_RESPONSE_SLOW.enabled)),
    slow_row(integer(TOUCH_RESPONSE_SLOW.ratio_milli, at_least(1_000))),
    slow_row(integer(TOUCH_RESPONSE_SLOW.floor_us, at_least(0))),
    slow_row(integer(TOUCH_RESPONSE_SLOW.quantile, between(0, 100))),
    slow_row(duration(TOUCH_RESPONSE_SLOW.sustain_ms, at_least(1))),
    slow_row(duration(TOUCH_RESPONSE_SLOW.recover_ms, at_least(1))),
    slow_row(flag(TOUCH_RESPONSE_SLOW.exempt_host_score)),
    flag("performance.responsiveness.signals.recognition.enabled"),
    flag("performance.responsiveness.signals.page_settle.record"),
    flag("performance.responsiveness.signals.page_settle.enabled"),
    flag("performance.responsiveness.emu_freeze_while_paused"),
    integer(BASELINE_MIN_SAMPLES, at_least(1)),
    integer(BASELINE_WINDOW_SAMPLES, at_least(1)),
    integer(
        "performance.responsiveness.baseline.quantile",
        between(0, 100),
    ),
    integer(BASELINE_CLAMP_MIN_MILLI, at_least(1)),
    integer(BASELINE_CLAMP_MAX_MILLI, at_least(1)),
    integer(
        "performance.responsiveness.baseline.persist_delta_milli",
        at_least(0),
    ),
    duration(
        "performance.responsiveness.baseline.persist_min_interval_ms",
        at_least(0),
    ),
];

/// §10.2, §3.5: each per-backend baseline names a `default` and positive values under backend
/// words; the baseline window holds at least its minimum; the clamp's floor is not above its
/// ceiling.
pub(super) fn check(values: &Values<'_>) -> Result<(), ConfigFailure> {
    for key in [
        CAPTURE_ACQUIRE_INITIAL_BASELINE_US,
        TOUCH_RESPONSE_INITIAL_BASELINE_US,
    ] {
        check_per_backend(key, &values.json(key)?)?;
    }
    rule(
        BASELINE_WINDOW_SAMPLES,
        values.integer(BASELINE_WINDOW_SAMPLES)? >= values.integer(BASELINE_MIN_SAMPLES)?,
    )?;
    rule(
        BASELINE_CLAMP_MAX_MILLI,
        values.integer(BASELINE_CLAMP_MAX_MILLI)? >= values.integer(BASELINE_CLAMP_MIN_MILLI)?,
    )
}

/// A per-backend object: backend words (`[a-z0-9_]`), each a positive number of microseconds,
/// `default` among them.
fn check_per_backend(key: &str, value: &Value) -> Result<(), ConfigFailure> {
    let members = value
        .as_object()
        .ok_or_else(|| failure(key, ConfigValueProblem::WrongType))?;
    for (backend, microseconds) in members {
        let word = !backend.is_empty()
            && backend
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
        if !word {
            return Err(failure(key, ConfigValueProblem::OutOfRange));
        }
        integer_within(key, Some(microseconds), 1, i64::MAX)?;
    }
    rule(key, members.contains_key(DEFAULT_BACKEND))
}

/// Workflow #385 P-m (PERF §3.3, §10.2): one scored signal. Its sample scores 1 at or below the
/// allowance `baseline × allowance_milli / 1000 + slack_us`, else `allowance / sample`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalSettings {
    pub enabled: bool,
    /// The initial baseline per backend word; `default` is the one of a backend it does not
    /// name, or of a backend that is not known.
    pub initial_baseline_us: BTreeMap<String, u64>,
    pub allowance_milli: u64,
    pub slack_us: u64,
}

impl SignalSettings {
    /// The initial baseline of `backend` (`None`: not known), else the `default` member's.
    pub fn initial_baseline_us(&self, backend: Option<&str>) -> u64 {
        backend
            .and_then(|word| self.initial_baseline_us.get(word))
            .or_else(|| self.initial_baseline_us.get(DEFAULT_BACKEND))
            .copied()
            .unwrap_or(1)
    }
}

/// Workflow #385 P-m (PERF §3.2): a host probe's cadence and its signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostProbeSettings {
    pub signal: SignalSettings,
    pub interval_ms: u64,
    pub burst: u32,
    /// The timer probe's sleep; the message probe has none.
    pub period_ms: Option<u64>,
}

/// Workflow #385 P-m (PERF §3.5): how a baseline is learned and bounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BaselineSettings {
    pub min_samples: usize,
    pub window_samples: usize,
    /// The quantile of the calm samples, in percent (50: the median).
    pub quantile: u8,
    pub clamp_min_milli: u64,
    pub clamp_max_milli: u64,
}

/// Since 0.12.179: one signal's slow judgment (`signals.<signal>.slow.*`). A window of the signal
/// is slow when the `quantile` of its samples is at least `max(baseline × ratio_milli / 1000,
/// floor_us)`; the signal is judged slow after `sustain_ms` of such windows with no normal one
/// between, and recovered after `recover_ms` of normal windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlowSettings {
    pub enabled: bool,
    pub ratio_milli: u64,
    pub floor_us: u64,
    /// In percent (50: the median).
    pub quantile: u8,
    pub sustain_ms: u64,
    pub recover_ms: u64,
    /// Since `actingd-config` revision 60: while the signal is judged slow on an instance, from
    /// the judgment to the recovery, its spans there score no host responsiveness for the
    /// controller (`contracts/performance-control.md`, "Responsiveness input"); false scores them
    /// as before.
    pub exempt_host_score: bool,
}

/// One signal's slow judgment as the configuration in effect gives it.
fn slow(values: &Values<'_>, keys: &SlowKeys) -> Result<SlowSettings, ConfigFailure> {
    Ok(SlowSettings {
        enabled: values.flag(keys.enabled)?,
        ratio_milli: values.unsigned(keys.ratio_milli)?,
        floor_us: values.unsigned(keys.floor_us)?,
        quantile: values.unsigned(keys.quantile)?,
        sustain_ms: values.unsigned(keys.sustain_ms)?,
        recover_ms: values.unsigned(keys.recover_ms)?,
        exempt_host_score: values.flag(keys.exempt_host_score)?,
    })
}

/// Workflow #385 P-m: `performance.responsiveness.*` as the shadow measurement reads it.
/// `signals.recognition.enabled`, `signals.page_settle.*`, `emu_freeze_while_paused` and
/// `baseline.persist_*` are not read here: no recognition or page-settle score exists yet, a
/// paused instance comes with P-s, and a baseline stays in memory until AO-5 and AO-6 (§3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponsivenessSettings {
    pub window_ms: u64,
    pub min_window_samples: usize,
    pub ewma_alpha_milli: u32,
    pub emu_stale_ms: u64,
    pub timer: HostProbeSettings,
    pub message: HostProbeSettings,
    pub capture_acquire: SignalSettings,
    pub touch_response: SignalSettings,
    /// Whether a gesture's touch response is scored too (§3.2: by default only a tap is).
    pub score_gestures: bool,
    pub baseline: BaselineSettings,
    /// Since 0.12.179: the slow judgment of a tap's touch response.
    pub touch_response_slow: SlowSettings,
    /// Since 0.12.179: the slow judgment of a frame's acquisition.
    pub capture_acquire_slow: SlowSettings,
}

/// A host probe's signal: one initial baseline (no backend), its allowance and slack.
fn probe_signal(
    values: &Values<'_>,
    enabled: &'static str,
    initial: &'static str,
    allowance: &'static str,
    slack: &'static str,
) -> Result<SignalSettings, ConfigFailure> {
    Ok(SignalSettings {
        enabled: values.flag(enabled)?,
        initial_baseline_us: BTreeMap::from([(
            DEFAULT_BACKEND.to_owned(),
            values.unsigned::<u64>(initial)?,
        )]),
        allowance_milli: values.unsigned(allowance)?,
        slack_us: values.unsigned(slack)?,
    })
}

/// A device signal: its initial baseline per backend, its allowance and slack.
fn device_signal(
    values: &Values<'_>,
    enabled: &'static str,
    initial: &'static str,
    allowance: &'static str,
    slack: &'static str,
) -> Result<SignalSettings, ConfigFailure> {
    Ok(SignalSettings {
        enabled: values.flag(enabled)?,
        initial_baseline_us: per_backend(initial, &values.json(initial)?)?,
        allowance_milli: values.unsigned(allowance)?,
        slack_us: values.unsigned(slack)?,
    })
}

/// Workflow #385 P-m: the subsection in effect.
pub(super) fn read(values: &Values<'_>) -> Result<ResponsivenessSettings, ConfigFailure> {
    Ok(ResponsivenessSettings {
        window_ms: values.unsigned("performance.responsiveness.window_ms")?,
        min_window_samples: values.unsigned("performance.responsiveness.min_window_samples")?,
        ewma_alpha_milli: values.unsigned("performance.responsiveness.ewma_alpha_milli")?,
        emu_stale_ms: values.unsigned("performance.responsiveness.emu_stale_ms")?,
        timer: HostProbeSettings {
            signal: probe_signal(
                values,
                "performance.responsiveness.host_probe.timer.enabled",
                "performance.responsiveness.host_probe.timer.initial_baseline_us",
                "performance.responsiveness.host_probe.timer.allowance_milli",
                "performance.responsiveness.host_probe.timer.slack_us",
            )?,
            interval_ms: values
                .unsigned("performance.responsiveness.host_probe.timer.interval_ms")?,
            burst: values.unsigned("performance.responsiveness.host_probe.timer.burst")?,
            period_ms: Some(
                values.unsigned("performance.responsiveness.host_probe.timer.period_ms")?,
            ),
        },
        message: HostProbeSettings {
            signal: probe_signal(
                values,
                "performance.responsiveness.host_probe.message.enabled",
                "performance.responsiveness.host_probe.message.initial_baseline_us",
                "performance.responsiveness.host_probe.message.allowance_milli",
                "performance.responsiveness.host_probe.message.slack_us",
            )?,
            interval_ms: values
                .unsigned("performance.responsiveness.host_probe.message.interval_ms")?,
            burst: values.unsigned("performance.responsiveness.host_probe.message.burst")?,
            period_ms: None,
        },
        capture_acquire: device_signal(
            values,
            "performance.responsiveness.signals.capture_acquire.enabled",
            CAPTURE_ACQUIRE_INITIAL_BASELINE_US,
            "performance.responsiveness.signals.capture_acquire.allowance_milli",
            "performance.responsiveness.signals.capture_acquire.slack_us",
        )?,
        touch_response: device_signal(
            values,
            "performance.responsiveness.signals.touch_response.enabled",
            TOUCH_RESPONSE_INITIAL_BASELINE_US,
            "performance.responsiveness.signals.touch_response.allowance_milli",
            "performance.responsiveness.signals.touch_response.slack_us",
        )?,
        score_gestures: values
            .flag("performance.responsiveness.signals.touch_response.score_gestures")?,
        baseline: BaselineSettings {
            min_samples: values.unsigned(BASELINE_MIN_SAMPLES)?,
            window_samples: values.unsigned(BASELINE_WINDOW_SAMPLES)?,
            quantile: values.unsigned("performance.responsiveness.baseline.quantile")?,
            clamp_min_milli: values.unsigned(BASELINE_CLAMP_MIN_MILLI)?,
            clamp_max_milli: values.unsigned(BASELINE_CLAMP_MAX_MILLI)?,
        },
        touch_response_slow: slow(values, &TOUCH_RESPONSE_SLOW)?,
        capture_acquire_slow: slow(values, &CAPTURE_ACQUIRE_SLOW)?,
    })
}

/// A per-backend object as [`check_per_backend`] accepts it, read into its members.
fn per_backend(key: &str, value: &Value) -> Result<BTreeMap<String, u64>, ConfigFailure> {
    check_per_backend(key, value)?;
    let members = value
        .as_object()
        .ok_or_else(|| failure(key, ConfigValueProblem::WrongType))?;
    members
        .iter()
        .map(|(backend, microseconds)| {
            let microseconds = integer_within(key, Some(microseconds), 1, i64::MAX)?;
            u64::try_from(microseconds)
                .map(|microseconds| (backend.clone(), microseconds))
                .map_err(|_| failure(key, ConfigValueProblem::OutOfRange))
        })
        .collect()
}
