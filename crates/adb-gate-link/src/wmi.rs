// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.200: the second way a gate is started, for whoever runs in a job that lets no process
//! leave it, as the task scheduler's jobs do on some machines. The system's management service, WMI, is
//! asked to start it (`Win32_Process.Create`), as the watchdog has it start the Runtime
//! (`crates/watchdog/src/start.rs`). What it starts is no child of the one that asks and in none of its
//! jobs. No handle reaches it, so the gate opens its log itself (`--log`); no shell stands between, so
//! the process id that comes back is the gate's own.
//!
//! A hidden Windows PowerShell asks, with a script that is always the same: the command line and the
//! folder travel in two variables of its environment.
//!
//! WMI may start the gate long after nobody waits for it any more. So the gate is told up to when somebody
//! may (`--not-after`, since 0.12.205): as long as WMI has to answer, and then as long as a gate that was
//! started has to (`keep`). One that comes past that moment ends by itself and touches nothing.

use crate::codes::AdbGateTrouble;
use crate::keep::START;
use crate::words::Trouble;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{CauseRelation, IoOp, Outcome, RawSource};
use actingcommand_contract::process_start::process_start_lock;
use std::ffi::{OsStr, OsString};
use std::io;
use std::iter::repeat_n;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long WMI has to answer. A tick of the watchdog turns to the Runtime only after that.
const ANSWER: Duration = Duration::from_secs(30);
const LOOK: Duration = Duration::from_millis(50);

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const LINE: &str = "AC_ADB_GATE_LINE";
const FOLDER: &str = "AC_ADB_GATE_FOLDER";
/// Without a window and at normal priority, whatever that of the one that asks. It prints what WMI
/// returned and, for 0, the process id.
const SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
    $ProgressPreference = 'SilentlyContinue'; \
    $startup = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{ ShowWindow = [uint16]0; PriorityClass = [uint32]32 }; \
    $made = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $env:AC_ADB_GATE_LINE; CurrentDirectory = $env:AC_ADB_GATE_FOLDER; ProcessStartupInformation = $startup }; \
    [Console]::Out.Write(('{0} {1}' -f $made.ReturnValue, $made.ProcessId))";

/// Has WMI start `program` with `arguments` in `folder`: its process id, or the outcome of a gate that
/// does not stand for that.
pub(crate) fn start(program: &Path, arguments: &[OsString], folder: &Path) -> Result<u32, Outcome> {
    // Read before the asking begins, so that the gate's time is over no later than the longest wait for it.
    let line = command_line(program, &in_time(arguments, SystemTime::now()));
    process_id(program, &ask(program, &line, folder, ANSWER)?)
}

/// `arguments` of a gate that is asked for at `now`, and up to when it is to stand.
fn in_time(arguments: &[OsString], now: SystemTime) -> Vec<OsString> {
    let not_after = (now + ANSWER + START)
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    arguments
        .iter()
        .cloned()
        .chain(["--not-after".into(), not_after.to_string().into()])
        .collect()
}

/// The outcome of a gate WMI did not start, `why`.
fn not_started(program: &Path, why: AdbGateTrouble) -> Outcome {
    Trouble::of(why).with_program(program).not_standing()
}

/// What the PowerShell that asks WMI ended with, within `limit`.
fn ask(program: &Path, line: &OsStr, folder: &Path, limit: Duration) -> Result<Output, Outcome> {
    let shell = powershell();
    let failure = |error: &io::Error, op| Outcome::from_io_error(error, op).path(&shell);
    let unanswered = || not_started(program, AdbGateTrouble::WmiUnanswered);
    let mut command = Command::new(&shell);
    command
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            SCRIPT,
        ])
        .env(LINE, line)
        .env(FOLDER, folder)
        // A later PowerShell that is somewhere above names modules here this one cannot load; without
        // the variable it finds its own.
        .env_remove("PSModulePath")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    let started = {
        let _start = process_start_lock();
        command.spawn()
    };
    let mut asks = started.map_err(|error| unanswered().caused_by(failure(&error, IoOp::Spawn)))?;
    let until = Instant::now() + limit;
    loop {
        match asks.try_wait() {
            // It prints a line at most, or one failure: far less than a pipe holds unread.
            Ok(Some(_)) => {
                return asks
                    .wait_with_output()
                    .map_err(|error| unanswered().caused_by(failure(&error, IoOp::Read)));
            }
            Ok(None) if Instant::now() < until => thread::sleep(LOOK),
            // WMI may have started the gate all the same, or do so yet, and the next look finds it then;
            // one that comes later than [`START`] from here does not stand.
            Ok(None) => {
                let late = unanswered().timeout_ms(limit);
                return Err(match asks.kill().and_then(|()| asks.wait()) {
                    Ok(_) => late,
                    Err(error) => late.link(CauseRelation::Cleanup, failure(&error, IoOp::Wait)),
                });
            }
            Err(error) => return Err(unanswered().caused_by(failure(&error, IoOp::Wait))),
        }
    }
}

fn powershell() -> PathBuf {
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// The process id `answer` gives.
fn process_id(program: &Path, answer: &Output) -> Result<u32, Outcome> {
    let unanswered = |printed: &[u8]| {
        let failure = Outcome::new(ContractCode::ForeignOtherError).raw_source(RawSource::Process);
        let failure = match answer.status.code() {
            Some(exit_code) => failure.exit_code(exit_code),
            None => failure,
        };
        not_started(program, AdbGateTrouble::WmiUnanswered).caused_by(failure.raw_text(printed))
    };
    if !answer.status.success() {
        return Err(unanswered(&answer.stderr));
    }
    let printed = String::from_utf8_lossy(&answer.stdout);
    let mut numbers = printed
        .split_whitespace()
        .map(|number| number.parse::<u32>().ok());
    match (numbers.next().flatten(), numbers.next().flatten()) {
        (Some(0), Some(process_id)) => Ok(process_id),
        (None | Some(0), _) => Err(unanswered(&answer.stdout)),
        (Some(refused), _) => {
            Err(not_started(program, AdbGateTrouble::WmiStartRefused).return_value(refused))
        }
    }
}

/// `program` and `arguments` as one command line, which a program reads back as they are: each between
/// quotation marks, one of these in it behind a backslash, and the backslashes right before either
/// doubled.
fn command_line(program: &Path, arguments: &[OsString]) -> OsString {
    const SPACE: u16 = b' ' as u16;
    const QUOTE: u16 = b'"' as u16;
    const BACKSLASH: u16 = b'\\' as u16;
    let mut line = Vec::new();
    for word in
        std::iter::once(program.as_os_str()).chain(arguments.iter().map(OsString::as_os_str))
    {
        if !line.is_empty() {
            line.push(SPACE);
        }
        line.push(QUOTE);
        let mut backslashes = 0;
        for unit in word.encode_wide() {
            match unit {
                BACKSLASH => backslashes += 1,
                QUOTE => {
                    line.extend(repeat_n(BACKSLASH, backslashes + 1));
                    backslashes = 0;
                }
                _ => backslashes = 0,
            }
            line.push(unit);
        }
        line.extend(repeat_n(BACKSLASH, backslashes));
        line.push(QUOTE);
    }
    OsString::from_wide(&line)
}

#[cfg(test)]
mod tests {
    use super::{ask, command_line, in_time, process_id, start};
    use crate::codes::AdbGateTrouble;
    use actingcommand_contract::outcome::Outcome;
    use serde_json::json;
    use std::ffi::OsString;
    use std::os::windows::process::ExitStatusExt;
    use std::path::Path;
    use std::process::{ExitStatus, Output};
    use std::time::{Duration, UNIX_EPOCH};

    #[track_caller]
    fn is_for(outcome: &Outcome, why: AdbGateTrouble) {
        assert_eq!(
            outcome.value("adb_gate_trouble"),
            Some(&json!(why.as_str())),
            "{outcome}"
        );
    }

    // Whatever a word holds, it is one word of the line and read back as it is, by the rules a program's
    // arguments are read by: a space, a character of a shell, a backslash at the end, a quotation mark.
    #[test]
    fn each_word_of_a_command_line_is_whole() {
        let words = [
            r"C:\an install root\&%!\adb.exe",
            r"ends in\",
            r#"a "b\" c"#,
        ]
        .map(OsString::from);
        assert_eq!(
            command_line(Path::new(r"C:\the tools\gate.exe"), &words),
            OsString::from(concat!(
                r#""C:\the tools\gate.exe" "#,
                r#""C:\an install root\&%!\adb.exe" "#,
                r#""ends in\\" "#,
                r#""a \"b\\\" c""#,
            ))
        );
    }

    // A gate that is asked for has its own options as they are, and behind them the moment forty seconds
    // later, in milliseconds of the Unix time: the thirty WMI has to answer, and the ten whoever asked then
    // waits for the gate.
    #[test]
    fn a_gate_is_told_how_long_whoever_asked_waits() {
        let told = in_time(
            &["--mode", "off"].map(OsString::from),
            UNIX_EPOCH + Duration::from_millis(1_000_000),
        );
        assert_eq!(told, ["--mode", "off", "--not-after", "1040000"]);
    }

    // What WMI answers is told apart: the process it started, a start it refused, by its number, and no
    // answer at all, with what PowerShell said.
    #[test]
    fn an_answer_is_a_process_a_refusal_or_none() {
        let program = Path::new(r"C:\neutral\gate.exe");
        let answered = |status, printed: &str, failed: &str| {
            let answer = Output {
                status: ExitStatus::from_raw(status),
                stdout: printed.into(),
                stderr: failed.into(),
            };
            process_id(program, &answer)
        };
        assert_eq!(answered(0, "0 4321", ""), Ok(4321));
        let refused = answered(0, "2 ", "").expect_err("a refusal");
        is_for(&refused, AdbGateTrouble::WmiStartRefused);
        assert_eq!(refused.value("return_value"), Some(&json!(2)));
        for (status, printed, failed, said) in [
            (1, "", "no service", "no service"),
            (0, "0 ", "", "0 "),
            (0, "", "", ""),
        ] {
            let none = answered(status, printed, failed).expect_err("no answer");
            is_for(&none, AdbGateTrouble::WmiUnanswered);
            let [why] = none.causes() else {
                panic!("{none}");
            };
            assert_eq!(why.outcome().value("raw_text"), Some(&json!(said)));
            assert_eq!(why.outcome().value("exit_code"), Some(&json!(status)));
        }
    }

    // This machine's own WMI, asked for a program that is not there: it answers, and by its number that
    // it started none. Nothing is started, nor where it is given no time to answer, which is said with
    // the time it had.
    #[test]
    fn wmi_says_why_it_starts_nothing_and_is_not_waited_for_without_end() {
        let folder = tempfile::tempdir().expect("a folder");
        let program = folder.path().join("no gate.exe");
        let refused = start(&program, &[], folder.path()).expect_err("there is no such program");
        is_for(&refused, AdbGateTrouble::WmiStartRefused);
        assert!(refused.value("return_value").is_some(), "{refused}");

        let line = command_line(&program, &[]);
        let late = ask(&program, &line, folder.path(), Duration::ZERO).expect_err("no time");
        is_for(&late, AdbGateTrouble::WmiUnanswered);
        assert_eq!(late.value("timeout_ms"), Some(&json!(0)));
    }
}
