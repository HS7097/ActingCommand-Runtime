// SPDX-License-Identifier: AGPL-3.0-only

//! W3: the per-user scheduled task that runs `<root>\tools\actingwatch.exe` every minute.
//! Registration and removal use `schtasks.exe`; a hidden PowerShell reads the scheduler's
//! registered tasks through COM. The definition is written as UTF-16LE XML
//! with a BOM, the form `schtasks /Query /XML` declares (`contracts/runtime-watchdog.md`).

use super::{json_failure, powershell, process_failure};
use crate::codes::ActingctlCode;
use actingcommand_contract::outcome::{IoOp, Outcome};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use super::powershell::CREATE_NO_WINDOW;

pub const INTERVAL: &str = "PT1M";
pub const LOGON_TYPE: &str = "InteractiveToken";
pub const RUN_LEVEL: &str = "LeastPrivilege";
/// How long Task Scheduler lets one tick run before it ends the process (`ExecutionTimeLimit`), so
/// that a tick that hangs keeps the next ones away for this long at most (`IgnoreNew`).
pub const TIME_LIMIT: &str = "PT5M";
/// [`TIME_LIMIT`] in milliseconds; a tick stops waiting for a start before it
/// (`decide::TICK_WAIT_MS`).
pub const TIME_LIMIT_MS: u64 = 5 * 60 * 1000;
pub const TASK_XML: &str = "task.xml";

/// `ActingCommand Runtime watchdog <fp12>` in the root folder `\`: the first 12 hex digits of
/// SHA-256 over the plain install root without trailing separators, lowercased.
pub fn task_name(root_plain: &Path) -> String {
    let root = root_plain.to_string_lossy();
    let digest = Sha256::digest(root.trim_end_matches(['\\', '/']).to_lowercase().as_bytes());
    let fingerprint = digest
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("ActingCommand Runtime watchdog {fingerprint}")
}

pub fn launcher(root_plain: &Path) -> PathBuf {
    root_plain.join("tools").join("actingwatch.exe")
}

fn system32(program: &str) -> PathBuf {
    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(system_root).join("System32").join(program)
}

/// Runs a System32 tool; one that does not run is the OS's failure (`foreign_os_error` with
/// the program's `path`).
fn run(program: &str, arguments: &[&OsStr]) -> Result<Output, Outcome> {
    let path = system32(program);
    Command::new(&path)
        .args(arguments)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| Outcome::from_io_error(&error, IoOp::Spawn).path(&path))
}

/// A tool that answered with a failure: what it printed, stdout then stderr, as the raw text of
/// `foreign_other_error`, with its exit code.
fn tool_failure(output: &Output) -> Outcome {
    let printed = format!(
        "{} {}",
        decode(&output.stdout).trim(),
        decode(&output.stderr).trim()
    );
    process_failure(output.status, printed.trim().as_bytes())
}

/// `schtasks` writes in the console code page when redirected, UTF-16 when asked for it;
/// the watchdog's own paths are compared after this decoding.
fn decode(bytes: &[u8]) -> String {
    let utf16 =
        bytes.starts_with(&[0xff, 0xfe]) || bytes.iter().skip(1).step_by(2).any(|b| *b == 0);
    if utf16 && bytes.len().is_multiple_of(2) {
        let (pairs, _) = bytes.as_chunks::<2>();
        let units = pairs
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect::<Vec<_>>();
        String::from_utf16_lossy(&units)
            .trim_start_matches('\u{feff}')
            .to_owned()
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// The current user's SID, the task's principal; `watchdog_user_unavailable` caused by
/// `whoami`'s failure, or by what it printed when that holds no SID.
pub fn current_user_sid() -> Result<String, Outcome> {
    let unavailable = || Outcome::new(ActingctlCode::WatchdogUserUnavailable);
    let output = run(
        "whoami.exe",
        &["/user", "/fo", "csv", "/nh"].map(OsStr::new),
    )
    .map_err(|failure| unavailable().caused_by(failure))?;
    let text = decode(&output.stdout);
    let sid = csv_fields(text.lines().next().unwrap_or_default())
        .pop()
        .filter(|sid| sid.starts_with("S-1-"));
    match (output.status.success(), sid) {
        (true, Some(sid)) => Ok(sid),
        _ => Err(unavailable().caused_by(tool_failure(&output))),
    }
}

/// One CSV line of a Windows tool: quoted fields, `""` inside quotes.
fn csv_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' if quoted && characters.peek() == Some(&'"') => {
                field.push('"');
                characters.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut field)),
            other => field.push(other),
        }
    }
    fields.push(field);
    fields
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The task definition (`contracts/runtime-watchdog.md`, "Task"): a time trigger from
/// `start_boundary` repeating every minute without end, the user's interactive token at the
/// least privilege, no new instance while one runs, five minutes at most, no battery stops,
/// no restart on failure, visible in Task Scheduler.
pub fn definition_xml(root_plain: &Path, user_sid: &str, start_boundary: &str) -> String {
    let root = escape(&root_plain.display().to_string());
    let command = escape(&launcher(root_plain).display().to_string());
    let user = escape(user_sid);
    let start = escape(start_boundary);
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>ActingCommand Runtime watchdog of {root}: every minute tools\actingwatch.exe runs the watchdog's tick (Workflow #374). Remove it with tools\actingwatch.exe uninstall, or the Lab's watchdog uninstall, in {root}.</Description>
  </RegistrationInfo>
  <Triggers>
    <TimeTrigger>
      <Repetition>
        <Interval>{INTERVAL}</Interval>
        <StopAtDurationEnd>false</StopAtDurationEnd>
      </Repetition>
      <StartBoundary>{start}</StartBoundary>
      <Enabled>true</Enabled>
    </TimeTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>{LOGON_TYPE}</LogonType>
      <RunLevel>{RUN_LEVEL}</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>{TIME_LIMIT}</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <WorkingDirectory>{root}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// UTF-16LE with a byte order mark, matching the declared `encoding="UTF-16"`.
pub fn utf16le_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xfe];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

/// `schtasks /Create`; a failure is `watchdog_task_register_failed` (`name`) caused by
/// schtasks' failure.
pub fn register(name: &str, xml: &Path) -> Result<(), Outcome> {
    let failed = || Outcome::new(ActingctlCode::WatchdogTaskRegisterFailed).name(name);
    let output = run(
        "schtasks.exe",
        &[
            OsStr::new("/Create"),
            OsStr::new("/TN"),
            OsStr::new(name),
            OsStr::new("/XML"),
            xml.as_os_str(),
            OsStr::new("/F"),
        ],
    )
    .map_err(|failure| failed().caused_by(failure))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(failed().caused_by(tool_failure(&output)))
    }
}

/// `schtasks /Delete`; a failure is `watchdog_task_delete_failed` (`name`) caused by
/// schtasks' failure.
pub fn delete(name: &str) -> Result<(), Outcome> {
    let failed = || Outcome::new(ActingctlCode::WatchdogTaskDeleteFailed).name(name);
    let output = run(
        "schtasks.exe",
        &["/Delete", "/TN", name, "/F"].map(OsStr::new),
    )
    .map_err(|failure| failed().caused_by(failure))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(failed().caused_by(tool_failure(&output)))
    }
}

/// The parts of a registered definition the watchdog depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub command: Option<String>,
    pub interval: Option<String>,
    pub logon_type: Option<String>,
    pub run_level: Option<String>,
    /// No `<Enabled>false</Enabled>` in the task or its trigger.
    pub enabled: bool,
}

/// The run state Task Scheduler reports for the registered task.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunState {
    /// `Ready`, `Running`, `Disabled`, … (the enum's name, not a localised text).
    pub state: Option<String>,
    pub last_run_time: Option<String>,
    pub last_result: Option<u64>,
    pub next_run_time: Option<String>,
}

pub enum Registration {
    Absent,
    Present(Definition, RunState),
}

// Interpret the root collection before serialising anything: a failed or partial
// enumeration is not evidence that the task is absent. The scheduler's OLE dates
// are local wall times; a zero DATE is not a run on 30 December 1899.
const READ_TASKS: &str = r#"$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Set-StrictMode -Version 2.0
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)

function Format-TaskTime($value) {
    if ($null -eq $value) { return $null }
    if ($value -isnot [datetime]) { throw 'Invalid Task Scheduler run time' }
    if ($value -eq [datetime]::FromOADate(0)) { return $null }
    if ($value.Kind -eq [DateTimeKind]::Unspecified) {
        $value = [datetime]::SpecifyKind($value, [DateTimeKind]::Local)
    }
    return $value.ToString('o', [Globalization.CultureInfo]::InvariantCulture)
}

function Read-WatchdogTasks($tasks) {
    if ($null -eq $tasks) { throw 'Task Scheduler returned no collection' }
    $count = $tasks.Count
    if ($count -isnot [int] -or $count -lt 0) { throw 'Invalid Task Scheduler collection size' }
    $others = [System.Collections.Generic.List[string]]::new()
    $task = $null
    $seen = 0
    foreach ($entry in $tasks) {
        $seen++
        $name = $entry.Name
        if ([string]::IsNullOrEmpty($name)) { throw 'Task Scheduler returned no task name' }
        if ($name -notlike 'ActingCommand Runtime watchdog *') { continue }
        if ($name -ne $env:AC_WD_TASK) {
            $others.Add($name)
        } elseif ($null -eq $task) {
            $task = $entry
        }
    }
    if ($seen -ne $count) { throw 'Incomplete Task Scheduler collection' }
    $out = [ordered]@{ exists = ($null -ne $task); others = $others.ToArray() }
    if ($null -ne $task) {
        $states = @('Unknown', 'Disabled', 'Queued', 'Ready', 'Running')
        $state = $task.State
        $result = $task.LastTaskResult
        $xml = $task.Xml
        if ($state -isnot [int] -or $state -lt 0 -or $state -ge $states.Length) {
            throw "Invalid Task Scheduler state: $state"
        }
        if ($result -isnot [int] -and $result -isnot [uint32]) { throw 'Invalid Task Scheduler last result' }
        if ([string]::IsNullOrWhiteSpace($xml)) { throw 'Task Scheduler returned no definition' }
        $out['state'] = $states[$state]
        $out['last_run_time'] = Format-TaskTime $task.LastRunTime
        # IRegisteredTask returns LONG; keep the original UInt32 result bits.
        $out['last_result'] = [long]$result -band 4294967295L
        $out['next_run_time'] = Format-TaskTime $task.NextRunTime
        $out['xml'] = $xml
    }
    return ConvertTo-Json -InputObject $out -Compress -Depth 4
}
"#;

/// Query the scheduler directly in the hidden Windows PowerShell, including
/// hidden tasks (TASK_ENUM_HIDDEN). Only the matching task's definition and
/// run state leave the process; other watchdogs contribute names for uninstall.
pub fn query(name: &str) -> Result<(Registration, Vec<String>), Outcome> {
    const QUERY: &str = r#"$service = [Activator]::CreateInstance([type]::GetTypeFromProgID('Schedule.Service'))
$service.Connect()
$root = $service.GetFolder('\')
$tasks = $root.GetTasks(1)
[Console]::Out.Write((Read-WatchdogTasks $tasks))
"#;
    let output = powershell::run(
        &[READ_TASKS, QUERY].concat(),
        &[("AC_WD_TASK", OsStr::new(name))],
        Duration::from_secs(60),
        ActingctlCode::WatchdogTaskQueryFailed,
    )?;
    parse_query(&output)
}

/// The query's answer; output that is not JSON is `watchdog_task_query_failed` caused by the
/// parser's message, output without `exists` (or a task without `xml`) the code alone.
pub fn parse_query(output: &str) -> Result<(Registration, Vec<String>), Outcome> {
    let unreadable = || Outcome::new(ActingctlCode::WatchdogTaskQueryFailed);
    let value: Value = serde_json::from_str(output.trim())
        .map_err(|error| unreadable().caused_by(json_failure(&error)))?;
    let others = match &value["others"] {
        Value::Array(names) => names
            .iter()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect(),
        Value::String(name) => vec![name.clone()],
        _ => Vec::new(),
    };
    let registration = match value["exists"].as_bool() {
        Some(false) => Registration::Absent,
        Some(true) => {
            let xml = value["xml"].as_str().ok_or_else(unreadable)?;
            let text = |key: &str| value[key].as_str().map(str::to_owned);
            Registration::Present(
                parse_definition(xml),
                RunState {
                    state: text("state"),
                    last_run_time: text("last_run_time"),
                    last_result: value["last_result"].as_u64(),
                    next_run_time: text("next_run_time"),
                },
            )
        }
        None => return Err(unreadable()),
    };
    Ok((registration, others))
}

/// `schtasks /End`: ends a tick in flight. Its exit code is reported, not judged: a task that
/// is not running answers non-zero. A schtasks that did not run is the OS's failure.
pub fn end(name: &str) -> Result<Option<i32>, Outcome> {
    run("schtasks.exe", &["/End", "/TN", name].map(OsStr::new)).map(|output| output.status.code())
}

pub fn parse_definition(xml: &str) -> Definition {
    Definition {
        command: element(xml, "Command"),
        interval: element(xml, "Interval"),
        logon_type: element(xml, "LogonType"),
        run_level: element(xml, "RunLevel"),
        enabled: !xml.contains("<Enabled>false</Enabled>"),
    }
}

fn element(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find(&format!("</{tag}>"))?;
    Some(unescape(xml[start..end].trim()))
}

/// What differs from the definition `install` writes, as the names of the members that differ
/// (`command`, `interval`, `logon_type`, `run_level`, `disabled`); empty when it matches. The
/// values themselves are the definition's members.
pub fn mismatches(definition: &Definition, root_plain: &Path) -> Vec<&'static str> {
    let expected = launcher(root_plain).display().to_string();
    let mut differences = Vec::new();
    if !definition
        .command
        .as_deref()
        .is_some_and(|command| command.eq_ignore_ascii_case(&expected))
    {
        differences.push("command");
    }
    for (name, value, expected) in [
        ("interval", &definition.interval, INTERVAL),
        ("logon_type", &definition.logon_type, LOGON_TYPE),
    ] {
        if value.as_deref() != Some(expected) {
            differences.push(name);
        }
    }
    // Task Scheduler omits the default run level, which is the least privilege.
    if definition
        .run_level
        .as_deref()
        .is_some_and(|level| level != RUN_LEVEL)
    {
        differences.push("run_level");
    }
    if !definition.enabled {
        differences.push("disabled");
    }
    differences
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definition_is_utf16_xml_with_every_setting_escaped() {
        let root = Path::new(r"D:\A&B <Install>");
        let xml = definition_xml(root, "S-1-5-21-1-2-3-1001", "2026-10-07T06:50:13Z");
        for setting in [
            r#"<?xml version="1.0" encoding="UTF-16"?>"#,
            "<Interval>PT1M</Interval>",
            "<StopAtDurationEnd>false</StopAtDurationEnd>",
            "<StartBoundary>2026-10-07T06:50:13Z</StartBoundary>",
            "<UserId>S-1-5-21-1-2-3-1001</UserId>",
            "<LogonType>InteractiveToken</LogonType>",
            "<RunLevel>LeastPrivilege</RunLevel>",
            "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<AllowHardTerminate>true</AllowHardTerminate>",
            "<StartWhenAvailable>false</StartWhenAvailable>",
            "<Hidden>false</Hidden>",
            "<ExecutionTimeLimit>PT5M</ExecutionTimeLimit>",
            "<Priority>7</Priority>",
            r"<Command>D:\A&amp;B &lt;Install&gt;\tools\actingwatch.exe</Command>",
            r"<WorkingDirectory>D:\A&amp;B &lt;Install&gt;</WorkingDirectory>",
        ] {
            assert!(xml.contains(setting), "missing {setting}");
        }
        // The limit a tick's wait for a start is counted from is the one registered.
        assert_eq!(TIME_LIMIT, format!("PT{}M", TIME_LIMIT_MS / 60_000));
        assert!(!xml.contains("<Duration>"));
        assert!(!xml.contains("RestartOnFailure"));
        assert!(!xml.contains("<Arguments>"));
        let bytes = utf16le_with_bom(&xml);
        assert_eq!(&bytes[..4], &[0xff, 0xfe, b'<', 0]);
        assert_eq!(decode(&bytes), xml);
        // What Task Scheduler reads back is what install wrote.
        let definition = parse_definition(&xml);
        assert_eq!(
            definition.command.as_deref(),
            Some(r"D:\A&B <Install>\tools\actingwatch.exe")
        );
        assert!(mismatches(&definition, root).is_empty());
        let disabled = parse_definition(&xml.replacen(
            "<Enabled>true</Enabled>",
            "<Enabled>false</Enabled>",
            1,
        ));
        assert_eq!(mismatches(&disabled, root), ["disabled"]);
    }

    #[test]
    fn the_task_query_answers_in_json() {
        let xml = definition_xml(
            Path::new(r"C:\ActingCommand"),
            "S-1-5-21-1",
            "2026-10-07T06:50:13Z",
        );
        let output = serde_json::json!({
            "exists": true,
            "others": "ActingCommand Runtime watchdog 000000000000",
            "state": "Ready",
            "last_run_time": "2026-10-07T15:51:00.0000000+09:00",
            "last_result": 0,
            "next_run_time": null,
            "xml": xml,
        })
        .to_string();
        let (registration, others) = parse_query(&output).expect("present");
        assert_eq!(others, ["ActingCommand Runtime watchdog 000000000000"]);
        let Registration::Present(definition, run) = registration else {
            panic!("expected a registered task");
        };
        assert!(mismatches(&definition, Path::new(r"C:\ActingCommand")).is_empty());
        assert_eq!(
            (run.state.as_deref(), run.last_result),
            (Some("Ready"), Some(0))
        );
        let (absent, others) = parse_query(r#"{"exists":false,"others":[]}"#).expect("absent");
        assert!(matches!(absent, Registration::Absent) && others.is_empty());
        assert!(parse_query("not json").is_err());
        assert!(parse_query(r#"{"exists":true}"#).is_err());

        // Workflow #374: exercise the production reader on in-memory rows only.
        // Unrelated tasks deliberately expose no XML or run properties.
        const ROWS: &str = r#"$other = [pscustomobject]@{ Name = 'ActingCommand Runtime watchdog 000000000000' }
$outside = [pscustomobject]@{ Name = 'Other ActingCommand Runtime watchdog 000000000000' }
[Console]::Out.WriteLine((Read-WatchdogTasks @()))
[Console]::Out.WriteLine((Read-WatchdogTasks @($other, $outside)))
$row = [pscustomobject]@{
    Name = $env:AC_WD_TASK.ToUpperInvariant()
    Xml = $env:AC_WD_XML
    State = 0
    LastRunTime = [datetime]::new(2026, 10, 7, 15, 51, 0)
    LastTaskResult = [int](-2147024894)
    NextRunTime = [datetime]::new(2026, 10, 7, 6, 52, 0, [DateTimeKind]::Utc)
}
foreach ($state in 0..4) {
    $row.State = $state
    [Console]::Out.WriteLine((Read-WatchdogTasks @($other, $row, $outside)))
}
$row.State = 1
$row.Xml = $row.Xml.Replace('<Enabled>true</Enabled>', '<Enabled>false</Enabled>')
$row.LastRunTime = $null
$row.NextRunTime = [datetime]::FromOADate(0)
$row.LastTaskResult = 0
[Console]::Out.WriteLine((Read-WatchdogTasks @($row)))

function Expect-QueryFailure($rows) {
    try { $null = Read-WatchdogTasks $rows } catch { return }
    throw 'An invalid scheduler response was accepted'
}
Expect-QueryFailure $null
Expect-QueryFailure ([pscustomobject]@{ Name = 'other'; Count = 2 })
Expect-QueryFailure @([pscustomobject]@{ Name = '' })
$row.State = 5
Expect-QueryFailure @($row)
$row.State = 3
$row.LastTaskResult = $null
Expect-QueryFailure @($row)
$row.LastTaskResult = 0
$row.Xml = ''
Expect-QueryFailure @($row)
"#;
        let root = Path::new(r"C:\调度 & Test");
        let name = task_name(root);
        let xml = definition_xml(root, "S-1-5-21-1", "2026-10-07T06:50:13Z");
        let output = powershell::run(
            &[READ_TASKS, ROWS].concat(),
            &[
                ("AC_WD_TASK", OsStr::new(&name)),
                ("AC_WD_XML", OsStr::new(&xml)),
            ],
            Duration::from_secs(60),
            ActingctlCode::WatchdogTaskQueryFailed,
        )
        .expect("read only the supplied rows");
        let mut rows = output
            .lines()
            .map(|line| parse_query(line).expect("query response"));
        let (missing, others) = rows.next().expect("empty folder");
        assert!(matches!(missing, Registration::Absent) && others.is_empty());
        let (missing, others) = rows.next().expect("only other tasks");
        assert!(matches!(missing, Registration::Absent));
        assert_eq!(others, ["ActingCommand Runtime watchdog 000000000000"]);
        for expected in ["Unknown", "Disabled", "Queued", "Ready", "Running"] {
            let (Registration::Present(definition, run), others) = rows.next().expect(expected)
            else {
                panic!("the exact name was not found");
            };
            assert_eq!(others, ["ActingCommand Runtime watchdog 000000000000"]);
            assert!(mismatches(&definition, root).is_empty());
            assert_eq!(run.state.as_deref(), Some(expected));
            assert_eq!(run.last_result, Some(0x8007_0002));
            let local = run.last_run_time.expect("local time");
            let offset = local
                .strip_prefix("2026-10-07T15:51:00.0000000")
                .expect("unchanged local clock");
            assert!(
                offset.len() == 6 && offset.starts_with(['+', '-']) && offset.as_bytes()[3] == b':'
            );
            assert_eq!(
                run.next_run_time.as_deref(),
                Some("2026-10-07T06:52:00.0000000Z")
            );
        }
        let (Registration::Present(definition, run), others) = rows.next().expect("only our task")
        else {
            panic!("the disabled task was not found");
        };
        assert_eq!(mismatches(&definition, root), ["disabled"]);
        assert!(others.is_empty());
        assert_eq!(run.state.as_deref(), Some("Disabled"));
        assert_eq!(run.last_result, Some(0));
        assert!(run.last_run_time.is_none() && run.next_run_time.is_none());
        assert!(rows.next().is_none());
    }

    #[test]
    fn names_csv_and_console_output_are_read_as_windows_prints_them() {
        assert_eq!(
            task_name(Path::new(r"C:\ActingCommand")),
            task_name(Path::new(r"c:\actingcommand"))
        );
        assert_eq!(
            task_name(Path::new(r"C:\ActingCommand")),
            task_name(Path::new(r"C:\ActingCommand\"))
        );
        assert!(
            task_name(Path::new(r"C:\ActingCommand"))
                .starts_with("ActingCommand Runtime watchdog ")
        );
        assert_eq!(task_name(Path::new(r"C:\ActingCommand")).len(), 31 + 12);
        assert_eq!(
            csv_fields(
                r#""HOST","\Task, one","N/A","Ready","Interactive only","2026/10/7 6:50:13","0""#
            ),
            [
                "HOST",
                r"\Task, one",
                "N/A",
                "Ready",
                "Interactive only",
                "2026/10/7 6:50:13",
                "0"
            ]
        );
        assert_eq!(csv_fields(r#""a ""b""","c""#), [r#"a "b""#, "c"]);
        assert_eq!(decode(b"<Task>\r\r\n</Task>"), "<Task>\r\r\n</Task>");
    }
}
