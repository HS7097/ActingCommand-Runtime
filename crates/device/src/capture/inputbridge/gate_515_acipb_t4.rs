// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 ACIPB-T4 (the owner's ruling: whether this backend is used is its handshake's
// alone, so the open's self-check holds a phone back only for a quarantine said in so many words).
// adb is scripted as one-shot children behind S0's launcher (`InputBridgeLauncher`); a child's
// time is its own and moves only by the Runtime's pauses, so no clock is read and nothing sleeps.
// The status answers are handset 1's of the S1a gate (the phones' own bytes, their identifiers
// replaced); the serial is a neutral fake, and every member or text added here is a made-up
// neutral one.

use super::answer::{
    InputBridgeAdbRootState, InputBridgeAdbRootStatus, InputBridgePolicyState,
    InputBridgePolicyStatus, InputBridgeQuarantine, InputBridgeTouchCheck, InputBridgeTouchState,
    InputBridgeTouchStatus, InputBridgeUnreadable, read_inputbridge_policy_check,
    read_inputbridge_policy_status,
};
use super::check::{
    InputBridgeCheckNote, InputBridgeCheckProblem, InputBridgeReady, inputbridge_self_check,
};
use super::command::InputBridgeCommand;
use super::frame::{
    INPUTBRIDGE_FRAME_MAGIC, InputBridgeFrameFormat, InputBridgeFrameProblem,
    InputBridgeFrameReader,
};
use super::run::{InputBridgeChildProblem, InputBridgeProblem};
use super::{
    INPUTBRIDGE_PICTURE_LIMIT_BYTES, InputBridgeInvocation, InputBridgeLauncher, InputBridgeLine,
    InputBridgeProcess, InputBridgeSource,
};
use crate::{
    DeviceError, DeviceResourceCloseOutcome, DeviceResourceClosePhase, DeviceResourceKind,
    DeviceResourceQuiescence, DeviceResult, DeviceSerial,
};
use std::collections::VecDeque;
use std::io::{self, Cursor, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SERIAL: &str = "TESTSERIAL5154";
const ALIAS: &str = "neutral.inputbridge.t4";
const ADB: &str = "neutral-adb";
/// What every scripted child writes on its standard error.
const STDERR: &[u8] = b"NEUTRAL-STDERR-515-T4";

// ---- handset 1's status answers (the S1a gate's), each one line ending with CRLF ----

const POLICY: &str = concat!(
    r#"{"inventory_update":{"trigger":"PROPERTY_SOURCE_EPOCH_CHANGED","result":"SUCCESS","sequence":1,"last_attempt_wall_ms":1000000000000,"error":null,"last_success_sequence":1,"last_success_generation":34,"last_success_wall_ms":1000000000000,"last_failure_sequence":null,"last_failure_wall_ms":null,"last_failure_error":null},"schema":"example-ordinary-policy-status\/2","state":"ACTIVE","effective_projection_active":true,"process_selector_enabled":true,"transition_generation":32,"policy_generation":34,"boot_id":"neutral-boot-id","classifier_snapshot_sha256":"0000000000000000000000000000000000000000000000000000000000000000","surfaces":[{"surface":"CLASSIFIER","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"NATIVE_PROPERTY","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"SETTINGS_PROVIDER","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"ACCESSIBILITY_MANAGER","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"USB","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"INPUT","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"PROCESS_SELECTOR","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"CACHE","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true}],"control_roles":[],"warnings":["stale prior-boot journal requires fresh BOOT_OFF cleanup committed=[CLASSIFIER, NATIVE_PROPERTY, SETTINGS_PROVIDER, ACCESSIBILITY_MANAGER, USB, INPUT, PROCESS_SELECTOR, CACHE]"],"secondary_errors":[],"input_parameter_source":"caller_payload_or_original_platform_event","input_precision_source":"current_touchscreen_mapper","input_snapshot":"idle@0@0","input_snapshot_failure":null,"first_error":null,"failed_participant":null,"committed_surfaces":[],"quarantined_journal_read_failed":false,"quarantined_journal_write_failed":false}"#,
    "\r\n"
);
const ROOT: &str = concat!(
    r#"{"schema":"inputbridge-adb-root-status/1","status":"OFF","boot_id":"neutral-boot-id","enabled":false,"cgroup_root":"/sys/fs/cgroup/neutral_adb_root","active_grant_leaves":0,"active_cgroup_tasks":0,"ksu_driver_supported":true,"ksu_adb_root_feature":0,"unscoped_shell_root_granted":false,"touch_driver_query_ok":true,"grant_generation":11,"total_open_touch_sessions":0,"scoped_open_touch_sessions":0,"active_unrevoked_scoped_touch_sessions":0,"error":null}"#,
    "\r\n"
);
const TOUCH: &str = concat!(
    r#"{"schema":"inputbridge-touch-status/2","status":"OK","bound":true,"suspended":false,"current_generation":11,"total_open_sessions":0,"scoped_open_sessions":0,"active_unrevoked_scoped_sessions":0,"hw_slot_mask":0,"sw_slot_mask":0,"hw_frame_open":0,"deferred_pending":0,"num_slots":10,"max_slots_cap":16,"device_max_slots":10,"profile_matched":true,"capability_mismatch_fail_closed":false,"active_owner_epoch":0,"current_owner_epoch":36,"current_layout_seq":11,"current_focus_seq":33,"display_calibrated":true,"display_width":2400,"display_height":1080,"display_rotation":1,"sw_shield_active":true,"hw_shadow_slot_mask":0,"hw_shadow_frame_open":0,"hw_shadow_all_slots_lifted_at_complete_syn":true,"blackout_fsm_state":"ON","power_key_intercept_enabled":true,"l2_draining_slot_mask":0,"l4_quarantined":false,"first_error_code":0,"last_secondary_error_code":0,"secondary_error_count":0,"aborted_gesture_count":1,"last_abort_reason":"FOCUS_CHANGED","last_reject_reason":"ERANGE_COORD","rejected_admission_count":1,"kernel_rejected_admission_count":0,"frontend_rejected_admission_count":1,"kernel_last_reject_reason":"NONE","frontend_last_reject_reason":"ERANGE_COORD","abs_x_max":143999,"abs_y_max":319999,"touch_major_max":255,"width_major_max":100,"width_minor_max":100,"has_pressure":false,"hw_preemptions":0,"watchdog_releases":0,"error":null,"broker_quarantined":false,"broker_first_error":null,"broker_secondary_error_count":0,"broker_secondary_errors":[]}"#,
    "\r\n"
);

/// Members no reader reads, in the three layouts an answer may carry them: top-level in camelCase,
/// top-level in snake_case, and an object nested in the answer; made-up names, values that would
/// look bad if anything read them.
const LAYOUTS: [&str; 3] = [
    r#""neutralExtensionState":"NEUTRAL_RUNNING","neutralExtensionFailed":true"#,
    r#""neutral_extension_state":"NEUTRAL_RUNNING","neutral_extension_failed":true"#,
    r#""neutral_extension":{"state":"NEUTRAL_RUNNING","failed":true,"blocked":"NEUTRAL"}"#,
];

/// What the self-check reads of handset 1's answers.
const POLICY_ACTIVE: InputBridgePolicyStatus = InputBridgePolicyStatus {
    state: InputBridgePolicyState::Active,
};
const ROOT_OFF: InputBridgeAdbRootStatus = InputBridgeAdbRootStatus {
    status: InputBridgeAdbRootState::Off,
    enabled: false,
    unscoped_shell_root_granted: false,
};
const TOUCH_OK: InputBridgeTouchCheck = InputBridgeTouchCheck {
    status: InputBridgeTouchStatus {
        status: InputBridgeTouchState::Ok,
        l4_quarantined: false,
        display_calibrated: true,
    },
    broker_quarantined: false,
    bound: Some(true),
    suspended: Some(false),
};

/// The three commands of the self-check, in its order.
const CHECKED: [InputBridgeCommand; 3] = [
    InputBridgeCommand::PolicyStatus,
    InputBridgeCommand::AdbRootStatus,
    InputBridgeCommand::TouchStatus,
];

/// Handset 1 read through, with `notes`.
fn ready(notes: Vec<InputBridgeCheckNote>) -> InputBridgeReady {
    InputBridgeReady {
        policy: Some(POLICY_ACTIVE),
        adb_root: Some(ROOT_OFF),
        touch: Some(TOUCH_OK),
        notes,
    }
}

/// `answer` with `from`, which it holds, replaced by `to`.
fn with(answer: &str, from: &str, to: &str) -> String {
    assert!(answer.contains(from), "{from}");
    answer.replace(from, to)
}

/// `answer` with `members` added at its end.
fn adding(answer: &str, members: &str) -> String {
    let body = answer
        .trim_end()
        .strip_suffix('}')
        .expect("one JSON object");
    format!("{body},{members}}}\r\n")
}

fn unanswered(
    command: InputBridgeCommand,
    unreadable: InputBridgeUnreadable,
) -> InputBridgeCheckNote {
    InputBridgeCheckNote::Unanswered {
        command,
        problem: InputBridgeProblem::Unreadable(unreadable),
    }
}

// ---- the scripted adb ----

/// One scripted one-shot child.
struct Script {
    /// Its whole output.
    output: Vec<u8>,
    /// Whether it ends by itself at once (else never: only the Runtime ends it).
    ends: bool,
    /// Whether its end is confirmed when the Runtime ends it.
    end_confirmed: bool,
}

impl Script {
    /// A child that printed `output` and ended.
    fn printed(output: Vec<u8>) -> Self {
        Self {
            output,
            ends: true,
            end_confirmed: true,
        }
    }

    /// A status command that printed `answer` and exited `exit`.
    fn status(answer: &str, exit: i32) -> Self {
        Self::printed(format!("{answer}ac_inputbridge_rc={exit}\n").into_bytes())
    }

    /// A child that prints nothing and never ends by itself.
    fn never_ending(end_confirmed: bool) -> Self {
        Self {
            output: Vec::new(),
            ends: false,
            end_confirmed,
        }
    }
}

/// The three status commands answering `policy`, `root` and `touch`, each exiting 0.
fn three(policy: &str, root: &str, touch: &str) -> Vec<Script> {
    vec![
        Script::status(policy, 0),
        Script::status(root, 0),
        Script::status(touch, 0),
    ]
}

struct ScriptedChild {
    output: Option<Vec<u8>>,
    errors: Option<Vec<u8>>,
    ends: bool,
    end_confirmed: bool,
    ended_by_runtime: bool,
    now: Duration,
}

impl InputBridgeProcess for ScriptedChild {
    fn input(&mut self) -> Option<Box<dyn Write + Send>> {
        None
    }

    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        self.output
            .take()
            .map(|bytes| Box::new(Cursor::new(bytes)) as Box<dyn Read + Send>)
    }

    fn errors(&mut self) -> Option<Box<dyn Read + Send>> {
        self.errors
            .take()
            .map(|bytes| Box::new(Cursor::new(bytes)) as Box<dyn Read + Send>)
    }

    fn next_line(&mut self, _span: Duration, _limit: usize) -> InputBridgeLine {
        InputBridgeLine::Ended
    }

    fn ended(&mut self) -> io::Result<bool> {
        Ok(self.ends || self.ended_by_runtime)
    }

    fn elapsed(&self) -> Duration {
        self.now
    }

    fn pause(&mut self, span: Duration) -> io::Result<()> {
        if !self.ends && !self.ended_by_runtime {
            self.now += span;
        }
        Ok(())
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        if self.end_confirmed {
            self.ended_by_runtime = true;
            return Ok(DeviceResourceCloseOutcome::confirmed(1));
        }
        Err(
            DeviceError::fatal("scripted adb child did not exit").with_resource_close_cause(
                DeviceResourceKind::ExternalChild,
                DeviceResourceClosePhase::Deadline,
                "inputbridge",
                None,
                None,
                DeviceResourceQuiescence::Unconfirmed,
                1,
            ),
        )
    }
}

#[derive(Default)]
struct ScriptedLauncher {
    scripts: Mutex<VecDeque<Script>>,
    /// The arguments adb was given at each launch, in turn.
    launched: Mutex<Vec<Vec<String>>>,
}

impl ScriptedLauncher {
    fn with(scripts: Vec<Script>) -> Arc<Self> {
        Arc::new(Self {
            scripts: Mutex::new(scripts.into()),
            ..Self::default()
        })
    }

    fn launched(&self) -> Vec<Vec<String>> {
        self.launched.lock().expect("launches").clone()
    }
}

impl InputBridgeLauncher for ScriptedLauncher {
    fn launch(
        &self,
        invocation: &InputBridgeInvocation,
    ) -> io::Result<Box<dyn InputBridgeProcess>> {
        self.launched
            .lock()
            .expect("launches")
            .push(invocation.arguments());
        let script = self
            .scripts
            .lock()
            .expect("scripts")
            .pop_front()
            .expect("a script for every launch");
        Ok(Box::new(ScriptedChild {
            output: Some(script.output),
            errors: Some(STDERR.to_vec()),
            ends: script.ends,
            end_confirmed: script.end_confirmed,
            ended_by_runtime: false,
            now: Duration::ZERO,
        }))
    }
}

fn serial() -> DeviceSerial {
    DeviceSerial::handset(SERIAL, ALIAS)
}

/// The phone of the tests through `launcher`, within the Runtime's bounds.
fn source(launcher: &Arc<ScriptedLauncher>) -> InputBridgeSource {
    InputBridgeSource::new(ADB, serial())
        .with_launcher(Arc::clone(launcher) as Arc<dyn InputBridgeLauncher>)
}

/// The arguments adb is given for the first `count` commands of the self-check.
fn checked(count: usize) -> Vec<Vec<String>> {
    let serial = serial();
    CHECKED[..count]
        .iter()
        .map(|command| command.adb_arguments(&serial))
        .collect()
}

/// A frame as the module writes it: the 40-byte big-endian header of a PNG picture of 4 x 3, its
/// sequence 7, the screen turned once, then the picture's signature and header chunk.
fn frame() -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&13_u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&4_u32.to_be_bytes());
    png.extend_from_slice(&3_u32.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0]);
    png.extend_from_slice(&[0, 0, 0, 0]);
    let mut bytes = INPUTBRIDGE_FRAME_MAGIC.to_be_bytes().to_vec();
    bytes.extend_from_slice(&1_u16.to_be_bytes());
    bytes.extend_from_slice(&2_u16.to_be_bytes());
    bytes.extend_from_slice(&7_u64.to_be_bytes());
    bytes.extend_from_slice(&123_456_789_000_u64.to_be_bytes());
    bytes.extend_from_slice(&4_i32.to_be_bytes());
    bytes.extend_from_slice(&3_i32.to_be_bytes());
    bytes.extend_from_slice(&1_i32.to_be_bytes());
    let payload_len = i32::try_from(png.len()).expect("a short picture");
    bytes.extend_from_slice(&payload_len.to_be_bytes());
    bytes.extend_from_slice(&png);
    bytes
}

// ---- the gate ----

/// The owner's ruling: each of the five kinds of note lets the phone pass, runs all three commands
/// and is in the result, one closed word each, in the order met: the policy OFF; the controlled
/// root ACTIVE, enabled or with an unscoped root granted; the display not calibrated; an answer
/// that cannot be read (a state word no reader knows, a member judged missing, exit 1, a child that
/// never ended and was ended, its end confirmed) or whose `schema` is another (another version, or
/// none), read all the same; an answer's `ok` or `clean` false, and a bare failing answer, which
/// notes all three of its own. Several notes add up; `ok` and `clean` absent are not looked at.
#[test]
fn acipb_t4_1_each_note_lets_the_phone_pass_runs_every_command_and_is_in_the_result() {
    use super::check::InputBridgeCheckNote as Note;
    let policy_off = InputBridgePolicyStatus {
        state: InputBridgePolicyState::Off,
    };
    let root = |status, enabled, unscoped_shell_root_granted| InputBridgeAdbRootStatus {
        status,
        enabled,
        unscoped_shell_root_granted,
    };
    let uncalibrated = InputBridgeTouchCheck {
        status: InputBridgeTouchStatus {
            display_calibrated: false,
            ..TOUCH_OK.status
        },
        ..TOUCH_OK
    };
    let off = with(POLICY, r#""state":"ACTIVE""#, r#""state":"OFF""#);
    let rooted = with(ROOT, r#""status":"OFF""#, r#""status":"ACTIVE""#);
    let not_calibrated = with(
        TOUCH,
        r#""display_calibrated":true"#,
        r#""display_calibrated":false"#,
    );
    let bare = r#"{"ok":false,"code":"NEUTRAL_CODE","error":"NEUTRAL-ERROR-TEXT"}"#;
    let cases = [
        // The policy not ACTIVE.
        (
            three(&off, ROOT, TOUCH),
            InputBridgeReady {
                policy: Some(policy_off),
                ..ready(vec![Note::PolicyNotActive])
            },
        ),
        // The controlled root not at its baseline.
        (
            three(POLICY, &rooted, TOUCH),
            InputBridgeReady {
                adb_root: Some(root(InputBridgeAdbRootState::Active, false, false)),
                ..ready(vec![Note::RootNotOff])
            },
        ),
        (
            three(
                POLICY,
                &with(ROOT, r#""enabled":false"#, r#""enabled":true"#),
                TOUCH,
            ),
            InputBridgeReady {
                adb_root: Some(root(InputBridgeAdbRootState::Off, true, false)),
                ..ready(vec![Note::RootNotOff])
            },
        ),
        (
            three(
                POLICY,
                &with(
                    ROOT,
                    r#""unscoped_shell_root_granted":false"#,
                    r#""unscoped_shell_root_granted":true"#,
                ),
                TOUCH,
            ),
            InputBridgeReady {
                adb_root: Some(root(InputBridgeAdbRootState::Off, false, true)),
                ..ready(vec![Note::RootNotOff])
            },
        ),
        // The display not calibrated.
        (
            three(POLICY, ROOT, &not_calibrated),
            InputBridgeReady {
                touch: Some(uncalibrated),
                ..ready(vec![Note::DisplayNotCalibrated])
            },
        ),
        // An answer that cannot be read.
        (
            three(
                &with(POLICY, r#""state":"ACTIVE""#, r#""state":"NEUTRAL_STATE""#),
                ROOT,
                TOUCH,
            ),
            InputBridgeReady {
                policy: None,
                ..ready(vec![unanswered(
                    InputBridgeCommand::PolicyStatus,
                    InputBridgeUnreadable::WordUnknown { member: "state" },
                )])
            },
        ),
        (
            three(
                POLICY,
                ROOT,
                &with(
                    TOUCH,
                    r#""display_calibrated":true"#,
                    r#""neutral_calibrated":true"#,
                ),
            ),
            InputBridgeReady {
                touch: None,
                ..ready(vec![unanswered(
                    InputBridgeCommand::TouchStatus,
                    InputBridgeUnreadable::MemberMissing {
                        member: "display_calibrated",
                    },
                )])
            },
        ),
        (
            vec![
                Script::status(POLICY, 0),
                Script::status(ROOT, 1),
                Script::status(TOUCH, 0),
            ],
            InputBridgeReady {
                adb_root: None,
                ..ready(vec![unanswered(
                    InputBridgeCommand::AdbRootStatus,
                    InputBridgeUnreadable::ExitNotZero { exit: 1 },
                )])
            },
        ),
        (
            vec![
                Script::never_ending(true),
                Script::status(ROOT, 0),
                Script::status(TOUCH, 0),
            ],
            InputBridgeReady {
                policy: None,
                ..ready(vec![Note::Unanswered {
                    command: InputBridgeCommand::PolicyStatus,
                    problem: InputBridgeProblem::Child(InputBridgeChildProblem::NoAnswerInTime),
                }])
            },
        ),
        // A `schema` other than the one its reader was written for: read all the same.
        (
            three(
                &with(
                    POLICY,
                    r"example-ordinary-policy-status\/2",
                    r"example-ordinary-policy-status\/3",
                ),
                &with(
                    ROOT,
                    "inputbridge-adb-root-status/1",
                    "inputbridge-adb-root-status/2",
                ),
                &with(TOUCH, r#""schema":"#, r#""neutral_schema":"#),
            ),
            ready(vec![
                Note::SchemaOther {
                    command: InputBridgeCommand::PolicyStatus,
                },
                Note::SchemaOther {
                    command: InputBridgeCommand::AdbRootStatus,
                },
                Note::SchemaOther {
                    command: InputBridgeCommand::TouchStatus,
                },
            ]),
        ),
        (
            three(
                &with(
                    &off,
                    r"example-ordinary-policy-status\/2",
                    r"example-ordinary-policy-status\/3",
                ),
                ROOT,
                TOUCH,
            ),
            InputBridgeReady {
                policy: Some(policy_off),
                ..ready(vec![
                    Note::SchemaOther {
                        command: InputBridgeCommand::PolicyStatus,
                    },
                    Note::PolicyNotActive,
                ])
            },
        ),
        // `ok` or `clean` false.
        (
            three(&adding(POLICY, r#""ok":false"#), ROOT, TOUCH),
            ready(vec![Note::NotOk {
                command: InputBridgeCommand::PolicyStatus,
            }]),
        ),
        (
            three(POLICY, ROOT, &adding(TOUCH, r#""ok":true,"clean":false"#)),
            ready(vec![Note::NotClean {
                command: InputBridgeCommand::TouchStatus,
            }]),
        ),
        (
            three(POLICY, &format!("{bare}\r\n"), TOUCH),
            InputBridgeReady {
                adb_root: None,
                ..ready(vec![
                    Note::SchemaOther {
                        command: InputBridgeCommand::AdbRootStatus,
                    },
                    Note::NotOk {
                        command: InputBridgeCommand::AdbRootStatus,
                    },
                    unanswered(
                        InputBridgeCommand::AdbRootStatus,
                        InputBridgeUnreadable::MemberMissing { member: "status" },
                    ),
                ])
            },
        ),
        // Several notes add up.
        (
            three(&off, &rooted, &not_calibrated),
            InputBridgeReady {
                policy: Some(policy_off),
                adb_root: Some(root(InputBridgeAdbRootState::Active, false, false)),
                touch: Some(uncalibrated),
                notes: vec![
                    Note::PolicyNotActive,
                    Note::RootNotOff,
                    Note::DisplayNotCalibrated,
                ],
            },
        ),
    ];
    for (index, (scripts, expected)) in cases.into_iter().enumerate() {
        let launcher = ScriptedLauncher::with(scripts);
        let ready = inputbridge_self_check(&source(&launcher)).expect("ready");
        assert_eq!(ready, expected, "case {index}");
        assert_eq!(launcher.launched(), checked(3), "case {index}");
        assert!(
            !format!("{ready:?}").contains("NEUTRAL-ERROR-TEXT"),
            "case {index}"
        );
    }
}

/// The owner's ruling: each of the three quarantines said in so many words holds the phone back
/// with its own cause: the policy FAILED_QUARANTINED (no command after it runs; S0's reader reads
/// the word too), the touch channel quarantined by the kernel or by the broker, the kernel's named
/// first when both are. A quarantine is read apart from the rest of its answer: one whose status
/// word no reader knows, or a bare answer that says it alone, still holds the phone back, and what
/// was noted before it is kept.
#[test]
fn acipb_t4_2_a_quarantine_said_in_so_many_words_holds_the_phone_back_with_its_own_cause() {
    use super::check::InputBridgeCheckNote as Note;
    let quarantined_policy = with(
        POLICY,
        r#""state":"ACTIVE""#,
        r#""state":"FAILED_QUARANTINED""#,
    );
    let kernel = with(
        TOUCH,
        r#""l4_quarantined":false"#,
        r#""l4_quarantined":true"#,
    );
    let broker = with(
        TOUCH,
        r#""broker_quarantined":false"#,
        r#""broker_quarantined":true"#,
    );
    let both = with(
        &kernel,
        r#""broker_quarantined":false"#,
        r#""broker_quarantined":true"#,
    );
    let cases = [
        (
            vec![Script::status(&quarantined_policy, 0)],
            InputBridgeCheckProblem::PolicyQuarantined,
            vec![],
        ),
        (
            vec![Script::status(
                &adding(
                    &with(
                        &quarantined_policy,
                        r"example-ordinary-policy-status\/2",
                        r"example-ordinary-policy-status\/3",
                    ),
                    r#""ok":false"#,
                ),
                0,
            )],
            InputBridgeCheckProblem::PolicyQuarantined,
            vec![
                Note::SchemaOther {
                    command: InputBridgeCommand::PolicyStatus,
                },
                Note::NotOk {
                    command: InputBridgeCommand::PolicyStatus,
                },
            ],
        ),
        (
            three(POLICY, ROOT, &kernel),
            InputBridgeCheckProblem::TouchQuarantined,
            vec![],
        ),
        (
            three(POLICY, ROOT, &broker),
            InputBridgeCheckProblem::BrokerQuarantined,
            vec![],
        ),
        (
            three(POLICY, ROOT, &both),
            InputBridgeCheckProblem::TouchQuarantined,
            vec![],
        ),
        (
            three(
                POLICY,
                ROOT,
                &with(&kernel, r#""status":"OK""#, r#""status":"NEUTRAL_STATUS""#),
            ),
            InputBridgeCheckProblem::TouchQuarantined,
            vec![unanswered(
                InputBridgeCommand::TouchStatus,
                InputBridgeUnreadable::WordUnknown { member: "status" },
            )],
        ),
        (
            three(
                &with(POLICY, r#""state":"ACTIVE""#, r#""state":"OFF""#),
                &with(ROOT, r#""status":"OFF""#, r#""status":"ACTIVE""#),
                "{\"ok\":false,\"broker_quarantined\":true}\r\n",
            ),
            InputBridgeCheckProblem::BrokerQuarantined,
            vec![
                Note::PolicyNotActive,
                Note::RootNotOff,
                Note::SchemaOther {
                    command: InputBridgeCommand::TouchStatus,
                },
                Note::NotOk {
                    command: InputBridgeCommand::TouchStatus,
                },
                unanswered(
                    InputBridgeCommand::TouchStatus,
                    InputBridgeUnreadable::MemberMissing { member: "status" },
                ),
            ],
        ),
    ];
    for (index, (scripts, problem, notes)) in cases.into_iter().enumerate() {
        let commands = scripts.len();
        let launcher = ScriptedLauncher::with(scripts);
        let refused = inputbridge_self_check(&source(&launcher)).expect_err("not ready");
        assert_eq!(refused.problem, problem, "case {index}");
        assert_eq!(refused.notes, notes, "case {index}");
        assert!(refused.unconfirmed.is_none(), "case {index}");
        assert_eq!(launcher.launched(), checked(commands), "case {index}");
    }

    let output = format!("{quarantined_policy}ac_inputbridge_rc=0\n");
    assert_eq!(
        read_inputbridge_policy_status(output.as_bytes()),
        Ok(InputBridgePolicyStatus {
            state: InputBridgePolicyState::FailedQuarantined
        })
    );
    let read = read_inputbridge_policy_check(output.as_bytes()).expect("read");
    assert_eq!(read.quarantined, Some(InputBridgeQuarantine::Policy));
    assert_eq!(
        read.reading,
        Ok(InputBridgePolicyStatus {
            state: InputBridgePolicyState::FailedQuarantined
        })
    );
}

/// The owner's ruling (now apart from before): records of past errors left in the answers of a
/// phone well now (`first_error`, `failed_participant`, `secondary_errors` and the last failure of
/// the policy's inventory; the touch channel's first and last error codes, its error count and the
/// broker's first error and errors), members of each of the three layouts no reader reads, `ok`
/// and `clean` true, and `bound` and `suspended` absent change nothing: the phone passes with
/// nothing noted and the same readings, `bound` and `suspended` then unread.
#[test]
fn acipb_t4_3_records_of_past_errors_and_members_of_any_layout_change_nothing() {
    let mut policy = POLICY.to_owned();
    for (from, to) in [
        (
            r#""first_error":null"#,
            r#""first_error":"NEUTRAL-PAST-ERROR""#,
        ),
        (
            r#""failed_participant":null"#,
            r#""failed_participant":"NEUTRAL""#,
        ),
        (
            r#""secondary_errors":[]"#,
            r#""secondary_errors":["NEUTRAL-PAST-ERROR"]"#,
        ),
        (
            r#""last_failure_sequence":null"#,
            r#""last_failure_sequence":1"#,
        ),
        (
            r#""last_failure_error":null"#,
            r#""last_failure_error":"NEUTRAL-PAST-ERROR""#,
        ),
    ] {
        policy = with(&policy, from, to);
    }
    let mut touch = TOUCH.to_owned();
    for (from, to) in [
        (r#""first_error_code":0"#, r#""first_error_code":5"#),
        (
            r#""last_secondary_error_code":0"#,
            r#""last_secondary_error_code":7"#,
        ),
        (
            r#""secondary_error_count":0"#,
            r#""secondary_error_count":2"#,
        ),
        (
            r#""broker_first_error":null"#,
            r#""broker_first_error":"NEUTRAL-PAST-ERROR""#,
        ),
        (
            r#""broker_secondary_error_count":0"#,
            r#""broker_secondary_error_count":1"#,
        ),
        (
            r#""broker_secondary_errors":[]"#,
            r#""broker_secondary_errors":["NEUTRAL-PAST-ERROR"]"#,
        ),
    ] {
        touch = with(&touch, from, to);
    }
    let well = r#""ok":true,"clean":true"#;
    let unbound = with(
        &with(TOUCH, r#""bound":true"#, r#""neutral_bound":true"#),
        r#""suspended":false"#,
        r#""neutral_suspended":false"#,
    );
    let mut cases = vec![
        (three(POLICY, ROOT, TOUCH), ready(vec![])),
        (
            three(
                &adding(&policy, well),
                &adding(ROOT, well),
                &adding(&touch, well),
            ),
            ready(vec![]),
        ),
        (
            three(POLICY, ROOT, &unbound),
            InputBridgeReady {
                touch: Some(InputBridgeTouchCheck {
                    bound: None,
                    suspended: None,
                    ..TOUCH_OK
                }),
                ..ready(vec![])
            },
        ),
    ];
    cases.extend(LAYOUTS.map(|layout| {
        (
            three(
                &adding(&policy, layout),
                &adding(ROOT, layout),
                &adding(&touch, layout),
            ),
            ready(vec![]),
        )
    }));
    for (index, (scripts, expected)) in cases.into_iter().enumerate() {
        let launcher = ScriptedLauncher::with(scripts);
        let ready = inputbridge_self_check(&source(&launcher)).expect("ready");
        assert_eq!(ready, expected, "case {index}");
        assert_eq!(launcher.launched(), checked(3), "case {index}");
    }
}

/// A status command whose child could not be ended, its end unconfirmed, ends the self-check
/// there: the cause names the command and what the runner saw, the resources are beside it, what
/// was noted before is kept, and no child is started after it. Its end confirmed, the same child
/// is a note (the first test).
#[test]
fn acipb_t4_4_a_child_whose_end_cannot_be_confirmed_ends_the_self_check_there() {
    let off = with(POLICY, r#""state":"ACTIVE""#, r#""state":"OFF""#);
    for (policy, notes) in [
        (POLICY.to_owned(), vec![]),
        (off, vec![InputBridgeCheckNote::PolicyNotActive]),
    ] {
        let launcher = ScriptedLauncher::with(vec![
            Script::status(&policy, 0),
            Script::never_ending(false),
            Script::status(TOUCH, 0),
        ]);
        let refused = inputbridge_self_check(&source(&launcher)).expect_err("not ready");
        assert_eq!(
            refused.problem,
            InputBridgeCheckProblem::Unconfirmed {
                command: InputBridgeCommand::AdbRootStatus,
                problem: InputBridgeProblem::Child(InputBridgeChildProblem::NotEnded),
            }
        );
        assert_eq!(refused.notes, notes);
        assert_eq!(
            refused
                .unconfirmed
                .expect("the child's end unconfirmed")
                .resource_quiescence(),
            Some(DeviceResourceQuiescence::Unconfirmed)
        );
        assert_eq!(launcher.launched(), checked(2));
    }
}

/// The frames' command is one `exec-out` string that ends with the redirection of its standard
/// error, so that the phone's shell drops it: its arguments are pinned word for word (Workflow #515
/// S2d: the stream's, in the place of the one frame's; that adb is started with exactly them is S2d's
/// gate). What comes back is frames alone, and the reading is not loosened: a line after a frame (a
/// summary) and one before the first header (a driver's) are both `MagicWrong`, the frame before
/// that line read whole.
#[test]
fn acipb_t4_5_the_frames_command_is_one_exec_out_string_whose_errors_the_phone_drops() {
    let command = InputBridgeCommand::Stream {
        format: InputBridgeFrameFormat::Png,
    };
    assert_eq!(
        command.adb_arguments(&serial()),
        [
            "-s",
            SERIAL,
            "exec-out",
            "/system/bin/inputbridge-ctl display-stream --stream --frames 3000 --fps 5 --format png 2>/dev/null",
        ]
    );

    let read = |mut output: &[u8]| {
        let mut frames = InputBridgeFrameReader::new(
            InputBridgeFrameFormat::Png,
            INPUTBRIDGE_PICTURE_LIMIT_BYTES,
        );
        let mut read = Vec::new();
        loop {
            match frames.take(&mut output) {
                Ok(Some(frame)) => {
                    assert_eq!(frame.picture, Ok(()));
                    let header = frame.header;
                    read.push((
                        header.width,
                        header.height,
                        header.rotation,
                        header.payload_len,
                    ));
                }
                Ok(None) => return (read, None),
                Err(problem) => return (read, Some(problem)),
            }
        }
    };
    let whole = (4, 3, 1, 33);
    assert_eq!(read(&frame()), (vec![whole], None));

    let mut trailing = frame();
    trailing
        .extend_from_slice(br#"{"neutral_summary":true,"neutral_frames":1,"neutral_dropped":0}"#);
    assert_eq!(
        read(&trailing),
        (vec![whole], Some(InputBridgeFrameProblem::MagicWrong))
    );
    let mut led = b"neutral driver line\n".to_vec();
    led.extend_from_slice(&frame());
    assert_eq!(
        read(&led),
        (Vec::new(), Some(InputBridgeFrameProblem::MagicWrong))
    );
}
