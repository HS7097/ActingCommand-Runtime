// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.186 (the coordinator's ruling of 12-25; `contracts/scheduling-pause.md`, "Conditional
// resume"): what the Lab answers of a pause, handed back whole as `resume`'s `expect`, lifts that
// pause and no other. Until then no answer of the Lab held both members the row wants together
// (`owner_epoch` stood in `daemon` alone), and a pause handed back whole was refused `wrong_type`
// for the members it has beside them.
// - `resume_expect_a_command_line_lifts_exactly_the_pause_it_was_shown`: with both instances
//   paused, the JSON text of `status`'s `instances[].pause` lifts that instance's pause alone, the
//   whole answer of `pause` the pause it answered, and `global_pause` the global pause alone.
// - `resume_expect_an_mcp_call_takes_the_pause_as_an_object_or_as_its_text`: the arguments
//   `ac_resume` hands on, the object `ac_status` answered for one instance and the text of it for
//   the other, each lift that instance's pause.
// - `resume_expect_a_pause_that_is_gone_is_refused_by_the_runtime`: a pause lifted and set again
//   meanwhile is `scheduling_pause_revision_mismatch`, one of another owner epoch
//   `scheduling_pause_owner_epoch_mismatch`; the pause that stands stays.
// - `resume_expect_each_malformed_pause_is_refused_by_its_own_word`: no JSON object `wrong_type`, a
//   missing member `required` and a member of another type `unusable`, each naming the member, on
//   the command line and through MCP alike; the pause stays.
// A Runtime host runs in the test over two fake instances whose capture opens and gives one frame
// and whose input opens and takes nothing; the rows are served as the command line and the MCP
// server serve them. No device, no clock, no sleep.

use super::*;
use crate::cli_module;
use actingcommand_contract::{ApplicationLifecycleAction, BackendOpenEntry, FencedWrite};
use actingcommand_device::{
    CaptureBackendName, DeviceCloseAuthority, DeviceResourceCloseOutcome, Frame, OpenedBackend,
    PixelFormat,
};
use actingcommand_lab_ops::core_ops::{self, Caller};
use actingcommand_lab_ops::front::{Connection, Front};
use actingcommand_lab_ops::initiator::ENVIRONMENT_VARIABLE;

/// The host's two instances.
const A: &str = "neutral.a";
const B: &str = "neutral.b";

struct FakeCapture;

impl CaptureBackend for FakeCapture {
    fn capture(&mut self) -> DeviceResult<Frame> {
        Frame::from_pixels(
            2,
            1,
            vec![40; 6],
            PixelFormat::Rgb8,
            CaptureBackendName::AdbScreencap,
        )
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    }
}

struct FakeInput;

/// No row here presses.
fn no_press() -> DeviceResult<()> {
    Err(DeviceError::fatal(
        "the resume test's instances take no input",
    ))
}

impl InputBackend for FakeInput {
    fn tap(&mut self, _witness: &FencedWrite, _x: i32, _y: i32) -> DeviceResult<()> {
        no_press()
    }

    fn long_tap(
        &mut self,
        _witness: &FencedWrite,
        _x: i32,
        _y: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        no_press()
    }

    fn swipe(
        &mut self,
        _witness: &FencedWrite,
        _x1: i32,
        _y1: i32,
        _x2: i32,
        _y2: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        no_press()
    }

    fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
        no_press()
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        no_press()
    }

    fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
        Ok(())
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

/// The two instances, physical ones to the Runtime.
struct TwoInstances {
    ids: [(&'static str, InstanceId); 2],
}

impl ExecutionBackendProvider for TwoInstances {
    fn instance_aliases(&self) -> Vec<String> {
        self.ids
            .iter()
            .map(|(alias, _)| (*alias).to_owned())
            .collect()
    }

    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        self.ids
            .iter()
            .find(|(alias, _)| *alias == instance_alias)
            .map(|(alias, id)| {
                ResolvedExecutionInstance::new(*id, format!("<resume-expect-{alias}>"))
            })
    }

    fn open_input(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<OpenedBackend<Box<dyn InputBackend>>> {
        let backend: Box<dyn InputBackend> = Box::new(FakeInput);
        Ok(OpenedBackend::unobserved(backend, BackendOpenEntry::Input))
    }

    fn open_capture(
        &self,
        _instance_alias: &str,
        _memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<OpenedBackend<Box<dyn CaptureBackend>>> {
        let backend: Box<dyn CaptureBackend> = Box::new(FakeCapture);
        Ok(OpenedBackend::unobserved(
            backend,
            BackendOpenEntry::Capture,
        ))
    }

    fn control_application(
        &self,
        _witness: &FencedWrite,
        _instance_alias: &str,
        _action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal(
            "the resume test's instances control no application",
        ))
    }
}

/// A Runtime host over the two instances, its state root the Lab's. The fields drop in order: the
/// host first, the environment lock last.
struct Live {
    host: Option<RuntimeHost>,
    _runtime_env: RuntimeStateEnvGuard,
    _runtime: TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Live {
    fn new() -> Self {
        let guard = env_lock();
        unsafe {
            env::remove_var(ENVIRONMENT_VARIABLE);
        }
        let runtime = TempDir::new().expect("Runtime state root");
        let runtime_env = use_runtime_state_root(runtime.path());
        let ids = [A, B].map(|alias| {
            let id = *IdentifierIssuer::new()
                .expect("identifier issuer")
                .mint_instance_id()
                .expect("instance id")
                .transport();
            (alias, id)
        });
        let host = RuntimeHost::start(
            RuntimeHostConfig::new(runtime.path(), b"actinglab-resume-expect-test"),
            Arc::new(TwoInstances { ids }),
        )
        .expect("Runtime host");
        Self {
            host: Some(host),
            _runtime_env: runtime_env,
            _runtime: runtime,
            _guard: guard,
        }
    }

    /// Stops the Runtime host, which must close cleanly.
    fn close(mut self) {
        self.host
            .take()
            .expect("the Runtime host")
            .close()
            .expect("close the Runtime host");
    }
}

/// The line and the exit code the command line answers `words` with.
fn line(words: &[&str]) -> (Value, u8) {
    let words = words
        .iter()
        .map(|word| (*word).to_owned())
        .collect::<Vec<_>>();
    let exit = cli_module::run_line(&words);
    let line = exit
        .line
        .unwrap_or_else(|error| panic!("{words:?}: the line does not encode: {error}"));
    (line, exit.code)
}

/// The line and the exit code of `ac_resume` with `arguments`, which the MCP server hands to the
/// code that serves the row as they came (`actinglab-mcp`'s `calls::prepare`, held there).
fn ac_resume(arguments: Value) -> (Value, u8) {
    let table = cli_module::table().expect("the operation table");
    let operation = table.operation("resume").expect("the row resume");
    let Value::Object(params) = arguments else {
        panic!("arguments are an object");
    };
    let exit = core_ops::answer(
        operation,
        &params,
        &Caller {
            connection: Connection::Connect(Front::Mcp),
            ..cli_module::core_ops::caller()
        },
    );
    let line = exit
        .line
        .unwrap_or_else(|error| panic!("the line does not encode: {error}"));
    (line, exit.code)
}

/// `pause` of `scope` (an instance, or no word for the whole Runtime): its answer.
#[track_caller]
fn pause(scope: &[&str]) -> Value {
    let mut words = vec!["pause"];
    words.extend_from_slice(scope);
    words.extend(["--reason", "neutral.hold", "--drain", "5s"]);
    let (answered, code) = line(&words);
    assert_eq!(code, 0, "{words:?}: {answered}");
    answered
}

/// What `status` shows: its whole answer.
#[track_caller]
fn status() -> Value {
    let (answered, code) = line(&["status", "--sections", "instances,global_pause"]);
    assert_eq!(code, 0, "{answered}");
    answered
}

/// The pause `status` shows on `alias`, whole; null without one.
#[track_caller]
fn shown(alias: &str) -> Value {
    let status = status();
    status["instances"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["alias"] == alias)
        .unwrap_or_else(|| panic!("no row of {alias}: {status}"))["pause"]
        .clone()
}

/// The two members that tell one pause from another.
fn which(pause: &Value) -> (Value, Value) {
    (pause["owner_epoch"].clone(), pause["revision"].clone())
}

/// `answered` is a pause lifted.
#[track_caller]
fn lifted((line, code): (Value, u8)) {
    assert_eq!(code, 0, "{line}");
    assert_eq!(
        line["outcome"]["code"], "runtime_scheduling_resumed",
        "{line}"
    );
}

#[test]
fn resume_expect_a_command_line_lifts_exactly_the_pause_it_was_shown() {
    let live = Live::new();
    let answered = pause(&[A]);
    pause(&[B]);
    let (a, b) = (shown(A), shown(B));
    assert!(
        a["owner_epoch"].is_string() && a["revision"].is_u64(),
        "{a}"
    );
    assert_eq!(which(&answered), which(&a), "{answered}");

    // As `status` showed it, its other members included.
    lifted(line(&["resume", A, "--expect", &a.to_string()]));
    assert_eq!(shown(A), Value::Null);
    assert_eq!(which(&shown(B)), which(&b), "the other instance's stands");

    // As `pause` answered it, the whole line.
    let again = pause(&[A]);
    lifted(line(&["resume", A, "--expect", &again.to_string()]));
    assert_eq!(shown(A), Value::Null);

    // The global pause, and nothing of an instance's.
    let everywhere = pause(&[]);
    let global = status()["global_pause"].clone();
    assert_eq!(which(&everywhere), which(&global), "{global}");
    lifted(line(&["resume", "--expect", &global.to_string()]));
    assert_eq!(status().get("global_pause"), None);
    assert_eq!(which(&shown(B)), which(&b), "the other instance's stands");
    live.close();
}

#[test]
fn resume_expect_an_mcp_call_takes_the_pause_as_an_object_or_as_its_text() {
    let live = Live::new();
    pause(&[A]);
    pause(&[B]);
    let (a, b) = (shown(A), shown(B));

    lifted(ac_resume(json!({"instance": A, "expect": a})));
    assert_eq!(shown(A), Value::Null);
    assert_eq!(which(&shown(B)), which(&b), "the other instance's stands");

    lifted(ac_resume(json!({"instance": B, "expect": b.to_string()})));
    assert_eq!(shown(B), Value::Null);
    live.close();
}

#[test]
fn resume_expect_a_pause_that_is_gone_is_refused_by_the_runtime() {
    let live = Live::new();
    pause(&[A]);
    let first = shown(A);
    lifted(line(&["resume", A, "--expect", &first.to_string()]));
    pause(&[A]);
    let second = shown(A);
    let mut elsewhere = second.clone();
    elsewhere["owner_epoch"] = json!(
        IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_owner_epoch()
            .expect("owner epoch")
            .transport()
    );
    for (pause, code) in [
        (&first, "scheduling_pause_revision_mismatch"),
        (&elsewhere, "scheduling_pause_owner_epoch_mismatch"),
    ] {
        for (line, exit) in [
            line(&["resume", A, "--expect", &pause.to_string()]),
            ac_resume(json!({"instance": A, "expect": pause})),
        ] {
            assert_eq!(exit, 1, "{code}: {line}");
            assert_eq!(line["outcome"]["code"], code, "{line}");
        }
    }
    assert_eq!(which(&shown(A)), which(&second), "the pause stays");
    live.close();
}

#[test]
fn resume_expect_each_malformed_pause_is_refused_by_its_own_word() {
    let live = Live::new();
    pause(&[A]);
    let a = shown(A);
    let without = |member: &str| {
        let mut pause = a.clone();
        pause.as_object_mut().expect("a pause").remove(member);
        pause.to_string()
    };
    let with = |member: &str, value: Value| {
        let mut pause = a.clone();
        pause[member] = value;
        pause.to_string()
    };
    let cases = [
        // No JSON object: text that is no JSON, and JSON of another type.
        ("neutral".to_owned(), "wrong_type", Value::Null),
        (a["revision"].to_string(), "wrong_type", Value::Null),
        // A member that is not there.
        (without("owner_epoch"), "required", json!("owner_epoch")),
        (without("revision"), "required", json!("revision")),
        // A member that is no owner epoch, or no revision.
        (
            with("owner_epoch", json!(7)),
            "unusable",
            json!("owner_epoch"),
        ),
        (with("revision", json!("1")), "unusable", json!("revision")),
    ];
    for (text, word, member) in &cases {
        // The command line's text, the same text through MCP, and the JSON value it is.
        let mut answers = vec![
            line(&["resume", A, "--expect", text]),
            ac_resume(json!({"instance": A, "expect": text})),
        ];
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            answers.push(ac_resume(json!({"instance": A, "expect": value})));
        }
        for (line, exit) in answers {
            assert_eq!(exit, 1, "{text}: {line}");
            let outcome = &line["outcome"];
            assert_eq!(outcome["code"], "actingctl_usage_invalid", "{text}: {line}");
            let values = &outcome["values"];
            assert_eq!(
                (
                    &values["argument"],
                    &values["argument_problem"],
                    &values["member"]
                ),
                (&json!("--expect"), &json!(word), member),
                "{text}: {line}"
            );
        }
    }
    assert_eq!(which(&shown(A)), which(&a), "the pause stays");
    live.close();
}
