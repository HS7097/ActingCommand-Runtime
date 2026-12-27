// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S2 (`runtime-client` 33; the owner's direction that a takeover is normal or realtime;
//! the coordinator's rulings of 12-20; contracts/runtime-interface.md, `RealtimeControl`;
//! contracts/runtime-fact-store.md, `host.realtime_holds`), through the host's own request entry:
//!
//! - a: a tool's hold of A with a deadline and a game root whose `realtime.json` holds A's server:
//!   declaring realtime answers the declaration and writes A's one row (its hold's reason and
//!   deadline, its game, server and package, when it was declared); after a press A is realtime.
//!   Realtime S3: the declaration and the after-press are each judged at once, here on a screen
//!   that shows another page of the package (`not_in_battle`, nothing pressed); `gate_realtime_s3`
//!   gates the judgement.
//! - b: declaring normal drops the row; after a press is answered `normal`; a resume and a step are
//!   `realtime_not_declared`; a step's `run_ms` outside 1 to 10 000 is refused by the request's
//!   own check (`invalid_realtime_control`).
//! - c: a game root without `realtime.json`, and a file without an entry of A's server, are
//!   `realtime_declaration_absent`; nothing is written.
//! - d: each problem of the file and of the package it names is `realtime_declaration_invalid` with
//!   its `realtime_problem` (a refused file, a package `bundle.json` does not list, one that cannot
//!   be read, one of another server, one that is not `recognize_only`, an unknown page, an unknown
//!   target, a box outside the base), its pointer in the file (an entry's place kept), the contract
//!   crate's own word where it has one and the package; the check's every word maps to its own
//!   `realtime_problem`; nothing is written.
//! - e: no pause, a pause of another reason and a pause without a deadline are each
//!   `realtime_hold_missing`, whatever the action, with the reason and deadline found.
//! - f: C, whom the configuration gives no game and server, is `invalid_application_identity`.
//! - g: a row counts for nothing once its hold is resumed (`realtime_hold_missing`), held again
//!   with another deadline (`normal`) or displaced by a person's pause (`realtime_hold_missing`
//!   with the person's reason); the row stays until the next write.
//! - h: the row and the hold come back with a restart, and the row still counts (S3: the package is
//!   loaded again from the root and the after-press judged).
//! - i: after a press under a normal takeover nothing is captured, no lease is taken and nothing is
//!   recorded for the request.
//!
//! Every game, server, package, page and target is made up. A manual Runtime clock; nothing sleeps.
//! Realtime S3: the fake devices' frames are the package's 16x9 and show, unless a test scripts
//! otherwise, the page `result` in their first pixel; `gate_realtime_s3` builds on this harness.
//! Realtime S3 fix round 1 (the coordinator's rulings of 12-20 on S3, item 7): every pack also has
//! the template target `pause_icon`, a 4x4 icon of four flat quadrants searched at (8, 4), which the
//! sound set's pause follows; the frames show it swapped (never matched) unless a test draws it,
//! and a click that follows a colour probe, which gives no box to press, is `target_boxless` (d).
//! Since 0.12.196 the harness also starts with A and C on one device, and keeps the warnings handed to
//! the daemon's log (`gate_realtime_hand_over`); since 0.12.197 also with C bound to A's game, and with
//! the shipped settings, under which an application takes blackouts of its own ([`Setup`],
//! `gate_realtime_deadline`).

use super::gate_369_s6c::of_request;
use super::gate_386_sr4a3::silence_manifest;
use super::gate_run_scope::DaemonLog;
use super::*;
use crate::codes::{HostCode, RealtimeCode};
use crate::host::reference_problem;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::{
    ConfigSettingChange, FactScalar, HolderId, InstanceStuckRecovery, REALTIME_HOLDS_FACT_KEY,
    RealtimeAction, RealtimeControlAnswer, RealtimeDeclarationView, RealtimeMode, RealtimePress,
    RealtimeProblem, RealtimeSetView, RealtimeVerdict, RuntimeFactScope, SchedulingPauseMode,
    SchedulingPauseReason, SchedulingPauseScope, StandardPackProblem,
};
use actingcommand_runtime_config::instance_key;
use actingcommand_runtime_config::scheduling::INSTANCE_BLACKOUT;
use serde_json::{Value, json};

pub(super) const A: &str = POLICY_INSTANCE_ALIAS;
/// An instance the configuration gives no game and server.
pub(super) const C: &str = "fixture-instance-c";
const GAME: &str = "neutral";
pub(super) const SERVER: &str = "test";
/// The `recognize_only` package of the realtime declaration.
pub(super) const REALTIME_PACK: &str = "neutral.test.realtime";
/// Realtime S3: a `recognize_only` package of two sets' pages: those of [`REALTIME_PACK`] and the
/// set `boss`'s, told by the second pixel.
pub(super) const DUEL_PACK: &str = "neutral.test.duel";
/// A `navigable_route` package.
const ROUTE_PACK: &str = "neutral.test.route";
/// A `recognize_only` package whose control declaration names another server.
const ELSEWHERE_PACK: &str = "neutral.test.elsewhere";
/// A package `bundle.json` lists whose directory holds nothing.
const BROKEN_PACK: &str = "neutral.test.broken";
/// A package `bundle.json` does not list.
const ABSENT_PACK: &str = "neutral.test.absent";
/// The reason of the tool's holds here.
pub(super) const HOLD: &str = "neutral.hold";
/// A reason no hold here has.
const OTHER: &str = "neutral.other";
/// The reason of a person's pause.
const PERSON: &str = "person.stop";
pub(super) const MINUTE_MS: u64 = 60_000;
pub(super) const COMPLETED: &str = "request_realtime_control_completed";
/// Realtime S3 fix round 1: the template target of every pack.
pub(super) const PAUSE_ICON: &str = "pause_icon";
/// The frames' width, in pixels.
const FRAME_WIDTH: usize = 16;
/// Where the icon is searched and drawn (its left and top pixel), and its side.
const ICON_AT: (usize, usize) = (8, 4);
const ICON_SIDE: usize = 4;
const DARK: [u8; 3] = [30, 30, 30];
const BRIGHT: [u8; 3] = [230, 230, 230];

// ---- The packages and the game root.

/// A pack of the game: its execution mode, the server its control declares, its entry and target
/// page and one operation per `(id, from, to)`; its pages are the ones these name, each told by
/// the colour of one pixel of the frame's first row ([`mark`]), a colour probe `<page>_colour`
/// that gives a box.
struct Pack {
    package_id: &'static str,
    mode: &'static str,
    server: &'static str,
    entry: &'static str,
    target: &'static str,
    operations: Vec<(&'static str, &'static str, &'static str)>,
}

/// The pixel of the frame's first row and the colour there that tell `page`: the first pixel for
/// the set `field`'s pages and `result`, the second for the set `boss`'s (Realtime S3).
pub(super) fn mark(page: &str) -> (usize, [u8; 3]) {
    match page {
        "battle_field" => (0, [0, 0, 255]),
        "battle_paused" => (0, [255, 0, 0]),
        "result" => (0, [255, 255, 255]),
        "boss_field" => (1, [255, 0, 255]),
        "boss_paused" => (1, [255, 255, 0]),
        other => panic!("no page {other}"),
    }
}

/// Realtime S3 fix round 1: the icon's pixel at (`across`, `down`) within it, dark on its two
/// diagonal quadrants and bright on the others; `swapped` the other way round, which the template
/// never matches (its four quadrants each the opposite).
fn icon_pixel(across: usize, down: usize, swapped: bool) -> [u8; 3] {
    if ((across < ICON_SIDE / 2) == (down < ICON_SIDE / 2)) != swapped {
        DARK
    } else {
        BRIGHT
    }
}

/// Realtime S3 fix round 1: the frame's pixels (index, RGB) that draw the icon at its place when
/// `shown`, else its swapped form, so that its search region never shows a flat field.
pub(super) fn icon(shown: bool) -> Vec<(usize, [u8; 3])> {
    (0..ICON_SIDE)
        .flat_map(|down| {
            (0..ICON_SIDE).map(move |across| {
                (
                    (ICON_AT.1 + down) * FRAME_WIDTH + ICON_AT.0 + across,
                    icon_pixel(across, down, !shown),
                )
            })
        })
        .collect()
}

/// The icon's template, a PNG of its 4x4 pixels.
fn icon_png() -> Vec<u8> {
    Frame::from_pixels(
        ICON_SIDE as u32,
        ICON_SIDE as u32,
        (0..ICON_SIDE)
            .flat_map(|down| (0..ICON_SIDE).flat_map(move |across| icon_pixel(across, down, false)))
            .collect(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("the icon")
    .png_for_artifact()
    .expect("the icon's PNG")
}

impl Pack {
    /// Writes the pack as a package directory: its control, its resource table and its task.
    fn write(&self, directory: &Path) {
        let mut pages = BTreeSet::from([self.entry, self.target]);
        for (_, from, to) in &self.operations {
            pages.insert(*from);
            pages.insert(*to);
        }
        let control = json!({
            "schema_version": "Lab-1y.control.v2",
            "package_id": self.package_id,
            "execution_mode": self.mode,
            "game": GAME,
            "server": self.server,
            "resolution": {"width": 16, "height": 9},
            "entry_task_id": "task",
            "capture_interval_ms": 10,
            "step_timeout_ms": 600,
            "timeout_ms": 8000,
            "max_steps": 2
        });
        let task = json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": GAME,
            "server_scope": [self.server],
            "locale": "en-US",
            "goal": "Realtime S2 fixture",
            "coordinate_space": {"width": 16, "height": 9},
            "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
            "color_probes": pages
                .iter()
                .map(|page| {
                    let (pixel, colour) = mark(page);
                    let rect = json!({"x": pixel, "y": 0, "width": 1, "height": 1});
                    json!({
                        "id": format!("{page}_colour"),
                        "region": {"mode": "rect", "rect": rect},
                        "expected": colour
                    })
                })
                .collect::<Vec<_>>(),
            // Realtime S3 fix round 1: the template target a realtime click can follow.
            "verify_templates": [{
                "id": PAUSE_ICON,
                "template": "assets/pause_icon.png",
                "region": {"mode": "rect", "rect": {
                    "x": ICON_AT.0, "y": ICON_AT.1, "width": ICON_SIDE, "height": ICON_SIDE
                }}
            }],
            "page_rules": pages
                .iter()
                .map(|page| ((*page).to_owned(), json!({"required": [format!("{page}_colour")]})))
                .collect::<serde_json::Map<_, _>>(),
            "entry_page": self.entry,
            "target_page": self.target,
            "operations": self
                .operations
                .iter()
                .map(|(id, from, to)| json!({
                    "id": id,
                    "from": from,
                    "to": to,
                    "click": {"kind": "point", "x": 1, "y": 0},
                    "unguarded_trusted_coordinate": true,
                    "retryable": false
                }))
                .collect::<Vec<_>>()
        });
        for (path, value) in [
            ("control.json", control),
            (
                "resources/operations/resources.json",
                json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
            ),
            ("resources/operations/task/task.json", task),
        ] {
            let path = directory.join(path);
            fs::create_dir_all(path.parent().expect("pack file parent")).expect("pack directory");
            fs::write(path, serde_json::to_vec_pretty(&value).expect("pack JSON"))
                .expect("pack file");
        }
        let template = directory.join("resources/operations/task/assets/pause_icon.png");
        fs::create_dir_all(template.parent().expect("template parent")).expect("assets directory");
        fs::write(template, icon_png()).expect("the icon's template");
    }
}

/// A `recognize_only` pack of `battle_field`, `battle_paused` and `result` whose control declares
/// `server`.
fn realtime_pack(package_id: &'static str, server: &'static str) -> Pack {
    Pack {
        package_id,
        mode: "recognize_only",
        server,
        entry: "battle_field",
        target: "battle_field",
        operations: vec![
            ("see_paused", "battle_paused", "battle_field"),
            ("see_result", "result", "battle_field"),
        ],
    }
}

/// Realtime S3: the `recognize_only` pack of [`DUEL_PACK`]: the pages of [`realtime_pack`] and the
/// set `boss`'s `boss_field` and `boss_paused`.
fn duel_pack() -> Pack {
    Pack {
        package_id: DUEL_PACK,
        mode: "recognize_only",
        server: SERVER,
        entry: "battle_field",
        target: "battle_field",
        operations: vec![
            ("see_paused", "battle_paused", "battle_field"),
            ("see_result", "result", "battle_field"),
            ("see_boss", "boss_field", "battle_field"),
            ("see_boss_paused", "boss_paused", "battle_field"),
        ],
    }
}

/// A `navigable_route` pack from `battle_field` to `result`.
fn route_pack() -> Pack {
    Pack {
        package_id: ROUTE_PACK,
        mode: "navigable_route",
        server: SERVER,
        entry: "battle_field",
        target: "result",
        operations: vec![("finish", "battle_field", "result")],
    }
}

/// The game root below `packs`: every pack written but the broken one, which `bundle.json` lists
/// beside them all; no `realtime.json` yet.
fn game_root(packs: &Path) -> PathBuf {
    let root = packs.join(GAME);
    fs::create_dir_all(&root).expect("game root");
    for pack in [
        realtime_pack(REALTIME_PACK, SERVER),
        realtime_pack(ELSEWHERE_PACK, "other"),
        route_pack(),
        duel_pack(),
    ] {
        pack.write(&root.join(pack.package_id));
    }
    let listed = [
        REALTIME_PACK,
        ELSEWHERE_PACK,
        ROUTE_PACK,
        BROKEN_PACK,
        DUEL_PACK,
    ]
    .iter()
    .map(|package_id| {
        json!({
            "package_id": package_id,
            "server": SERVER,
            "entry_task_id": "task",
            "path": format!("packs/{package_id}"),
            "file_count": 3,
            "byte_count": 64
        })
    })
    .collect::<Vec<_>>();
    fs::write(
        root.join("bundle.json"),
        serde_json::to_vec_pretty(&json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": GAME,
            "packs": listed
        }))
        .expect("bundle JSON"),
    )
    .expect("bundle index");
    root
}

/// One set of battle `field` of `battle` and `paused` pages, paused by `pause` and resumed by
/// `resume`.
fn battle_set(battle: &str, paused: &str, pause: Value, resume: Value) -> Value {
    json!({
        "id": "field",
        "battle_pages": [battle],
        "paused_pages": [paused],
        "pause": pause,
        "resume": resume,
        "confirm_within_ms": 1500,
        "max_presses": 1,
        "repress_after_ms": 800,
        "resume_lead_ms": 0,
        "operable_while_paused": true
    })
}

/// The set that keeps every rule over the realtime pack: its pause follows the template target's
/// box (Realtime S3 fix round 1: a colour probe gives none), its resume is a box within the base.
fn sound_set() -> Value {
    battle_set(
        "battle_field",
        "battle_paused",
        json!({"kind": "target", "target_id": PAUSE_ICON}),
        json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4}),
    )
}

/// A server's entry naming `package_id` with `set`.
pub(super) fn entry(server: &str, package_id: &str, set: Value) -> Value {
    json!({"server": server, "package_id": package_id, "settle_within_ms": 2000, "sets": [set]})
}

/// A `realtime.json` of `entries`.
pub(super) fn declaration(entries: Vec<Value>) -> Value {
    json!({"schema_version": "actingcommand.realtime.v1", "game": GAME, "servers": entries})
}

/// The declaration of A's server over the realtime pack, which keeps every rule.
fn accepted() -> Value {
    declaration(vec![entry(SERVER, REALTIME_PACK, sound_set())])
}

// ---- The host.

/// The policy identities of the test configuration with A's game and server this game's, and C's too
/// when `c_plays`.
fn identities(c_plays: bool) -> PolicyInputSnapshot {
    let mut facts = policy_facts();
    for instance in &mut facts.instances {
        instance.game_id = GAME.to_owned();
        instance.server_id = SERVER.to_owned();
    }
    if c_plays {
        let mut of_c = facts.instances[0].clone();
        of_c.instance_id = C.to_owned();
        facts.instances.push(of_c);
    }
    PolicyInputSnapshot::new(facts, policy_resources())
}

/// How a harness is set up beyond [`Realtime::start`].
#[derive(Clone, Copy, Default)]
pub(super) struct Setup {
    /// A and C are one device group of several.
    pub(super) one_device: bool,
    /// Since 0.12.197: the configuration gives C A's game and server.
    pub(super) c_plays: bool,
    /// Since 0.12.197: the configuration is the one actingd assembles from the shipped defaults, whose
    /// key table holds each application's own blackouts ([`Realtime::set_blackout`]).
    pub(super) settings: bool,
}

/// A and C, each alone on a bound device endpoint of its own, stuck recovery off, the resident
/// monitor loop held, a manual Runtime clock, and a standard-pack root of the game. Realtime S3:
/// each device's frames are the packages' 16x9 and show `result` unless a test scripts them.
pub(super) struct Realtime {
    pub(super) host: RuntimeHost,
    pub(super) clock: Arc<ManualRuntimeClock>,
    pub(super) states: BTreeMap<&'static str, Arc<FakeState>>,
    /// The daemon's log, a restart's the same one.
    pub(super) log: Arc<DaemonLog>,
    ids: BTreeMap<&'static str, InstanceId>,
    root: TempDir,
    packs: TempDir,
    next_connection: AtomicU64,
    setup: Setup,
}

impl Realtime {
    pub(super) fn start() -> Self {
        Self::start_with(Setup::default())
    }

    /// The harness, A and C on one device when `one_device`.
    pub(super) fn start_on(one_device: bool) -> Self {
        Self::start_with(Setup {
            one_device,
            ..Setup::default()
        })
    }

    /// The harness set up as `setup` says.
    pub(super) fn start_with(setup: Setup) -> Self {
        let root = TempDir::new().expect("tempdir");
        let packs = TempDir::new().expect("packs tempdir");
        game_root(packs.path());
        let ids = [A, C]
            .into_iter()
            .map(|alias| (alias, instance_id()))
            .collect::<BTreeMap<_, _>>();
        let states = [A, C]
            .into_iter()
            .map(|alias| (alias, Arc::new(FakeState::default())))
            .collect::<BTreeMap<_, _>>();
        let (pixel, colour) = mark("result");
        for state in states.values() {
            state.observed_open.store(true, Ordering::Release);
            state.physical_task_geometry.store(true, Ordering::Release);
            *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
                move |_capture: usize, _inputs: usize| -> Vec<(usize, [u8; 3])> {
                    let mut pixels = icon(false);
                    pixels.push((pixel, colour));
                    pixels
                },
            ));
        }
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let log = Arc::new(DaemonLog::default());
        let host = Self::host(&root, &packs, (&clock, &log), &ids, &states, setup);
        Self {
            host,
            clock,
            states,
            log,
            ids,
            root,
            packs,
            next_connection: AtomicU64::new(8_000),
            setup,
        }
    }

    fn host(
        root: &TempDir,
        packs: &TempDir,
        (clock, log): (&Arc<ManualRuntimeClock>, &Arc<DaemonLog>),
        ids: &BTreeMap<&'static str, InstanceId>,
        states: &BTreeMap<&'static str, Arc<FakeState>>,
        setup: Setup,
    ) -> RuntimeHost {
        let mut config = config(root)
            .with_daemon_reporter(log.clone())
            .with_policy_inputs(identities(setup.c_plays))
            // Realtime S3 fix round 1: a judgement may run to its request's bound (40 s and more on
            // the manual clock, `gate_realtime_s3`'s t) under one lease, so the leases last the
            // scheduler's default time, as a Runtime's do, not the test configuration's 5 s.
            .with_scheduler(SchedulerConfig {
                maximum_client_heartbeat_interval_ms: 20,
                takeover_cooldown_ms: 40,
                lease_ttl_ms: DEFAULT_LEASE_TTL_MS,
                ..SchedulerConfig::default()
            })
            .with_runtime_clock(clock.clone())
            .with_standard_packs_root(Some(packs.path().to_owned()))
            .with_stuck_recovery(
                [A, C]
                    .iter()
                    .map(|alias| {
                        (
                            (*alias).to_owned(),
                            InstanceStuckRecovery {
                                enabled: false,
                                cooldown_secs: 600,
                            },
                        )
                    })
                    .collect(),
            );
        if setup.settings {
            let own = ids.values().map(|id| (*id, json!([]))).collect::<Vec<_>>();
            config = config.with_config_manifest(silence_manifest(json!({}), json!([]), &own));
        }
        if setup.one_device {
            let device = ids.values().copied().min().expect("the group's members");
            config = config
                .with_device_keys(ids.values().map(|member| (*member, device)).collect())
                .with_device_group_names(
                    ids.keys()
                        .map(|alias| ((*alias).to_owned(), "device.one".to_owned()))
                        .collect(),
                );
        }
        let entries = states
            .iter()
            .map(|(alias, state)| ((*alias).to_owned(), ids[alias], Arc::clone(state)))
            .collect::<Vec<_>>();
        let host = RuntimeHost::start(
            config,
            Arc::new(FakeProvider::from_entries(entries).with_device_endpoints()),
        )
        .expect("start the host");
        host.hold_monitor_loop_for_test()
            .expect("hold the resident monitor loop");
        host
    }

    /// The host closed and started again on the same state root and the same packs.
    pub(super) fn restart(self) -> Self {
        self.restart_after(0)
    }

    /// Since 0.12.197: [`Self::restart`], the clock moved on `down_ms` while no host runs.
    pub(super) fn restart_after(self, down_ms: u64) -> Self {
        let Self {
            host,
            clock,
            states,
            log,
            ids,
            root,
            packs,
            setup,
            ..
        } = self;
        assert!(
            host.fatal_error().expect("runtime health").is_none(),
            "the Runtime ran before its restart"
        );
        host.close().expect("close the host");
        clock.advance(down_ms);
        let host = Self::host(&root, &packs, (&clock, &log), &ids, &states, setup);
        Self {
            host,
            clock,
            states,
            log,
            ids,
            root,
            packs,
            next_connection: AtomicU64::new(9_000),
            setup,
        }
    }

    pub(super) fn now(&self) -> u64 {
        self.clock.sample().expect("the clock").unix_ms
    }

    /// The game root's `realtime.json` written as `value`.
    pub(super) fn declare_file(&self, value: &Value) {
        fs::write(
            self.packs.path().join(GAME).join("realtime.json"),
            serde_json::to_vec_pretty(value).expect("realtime JSON"),
        )
        .expect("realtime.json");
    }

    pub(super) fn request(operation: RuntimeOperation) -> RuntimeRequest {
        runtime_request(&IdentifierIssuer::new().expect("issuer"), operation)
    }

    pub(super) fn submit(&self, request: &RuntimeRequest) -> RuntimeReceipt {
        let connection = ConnectionId::new(self.next_connection.fetch_add(1, Ordering::AcqRel))
            .expect("a test connection");
        self.host
            .process_request_for_test(request, connection)
            .expect("the request's receipt")
    }

    pub(super) fn send(&self, operation: RuntimeOperation) -> RuntimeReceipt {
        self.submit(&Self::request(operation))
    }

    /// A raw request frame whose operation is `operation` as JSON, past the request's own check,
    /// as a client of another build could send it.
    pub(super) fn send_wire(&self, operation: Value) -> RuntimeReceipt {
        let mut wire =
            serde_json::to_value(Self::request(RuntimeOperation::Health)).expect("request JSON");
        wire["operation"] = operation;
        let request = serde_json::from_value::<RuntimeRequest>(wire).expect("the frame decodes");
        self.submit(&request)
    }

    /// Since 0.12.197, with [`Setup::settings`]: `alias`'s own blackout from now until `until_unix_ms`, in
    /// effect at once. Both times are the manual Runtime clock's, which the host judges blackouts by.
    pub(super) fn set_blackout(&self, alias: &str, until_unix_ms: u64) {
        let id = crate::failure_identity::identifier_text(&self.ids[alias]);
        let from_unix_ms = self.now();
        let entry = json!({
            "kind": "once",
            "id": "realtime.quiet",
            "from_unix_ms": from_unix_ms,
            "until_unix_ms": until_unix_ms
        });
        let set = self.send(RuntimeOperation::ConfigureSettings {
            expected_version: None,
            changes: vec![ConfigSettingChange {
                key: instance_key(&id, INSTANCE_BLACKOUT),
                value: Some(json!([entry])),
            }],
        });
        assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
    }

    /// `action` on `alias` under the hold of `reason`.
    pub(super) fn control(
        &self,
        alias: &str,
        reason: &str,
        action: RealtimeAction,
    ) -> RuntimeReceipt {
        self.send(control(alias, reason, action))
    }

    /// A tool's hold of `alias` with the deadline `due`: answered Completed.
    pub(super) fn hold(&self, alias: &str, due: u64) {
        let held = self.send(pause(
            alias,
            HOLD,
            SchedulingPauseMode::QuietOrLift,
            Some(due),
        ));
        assert_eq!(held.state(), RuntimeReceiptState::Completed, "{held:?}");
    }

    /// A person's resume of `alias`: answered Completed.
    pub(super) fn resume(&self, alias: &str) {
        let resumed = self.send(RuntimeOperation::ResumeScheduling {
            scope: SchedulingPauseScope::Instance {
                instance_alias: alias.to_owned(),
            },
            expected: None,
            person_dealt_with: false,
        });
        assert_eq!(
            resumed.state(),
            RuntimeReceiptState::Completed,
            "{resumed:?}"
        );
    }

    /// A person's pause of `alias` (no deadline): answered Completed.
    pub(super) fn person_pause(&self, alias: &str) {
        let paused = self.send(pause(alias, PERSON, SchedulingPauseMode::Stand, None));
        assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    }

    /// The rows of `host.realtime_holds`, `None` without the fact.
    pub(super) fn rows(&self) -> Option<Vec<BTreeMap<String, FactScalar>>> {
        self.record_list(REALTIME_HOLDS_FACT_KEY)
    }

    /// The rows of the Runtime's fact `key`, `None` without it.
    pub(super) fn record_list(&self, key: &str) -> Option<Vec<BTreeMap<String, FactScalar>>> {
        self.host
            .runtime_fact_for_test(&RuntimeFactScope::Runtime, key)
            .expect("the fact store reads")
            .map(|record| match record.value {
                ContractFactValue::RecordList(rows) => rows,
                other => panic!("{key} is a record list: {other:?}"),
            })
    }

    pub(super) fn close(self) {
        assert!(
            self.host.fatal_error().expect("runtime health").is_none(),
            "the Runtime keeps running"
        );
        self.host.close().expect("close the host");
    }
}

fn holder() -> HolderId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_holder_id()
        .expect("holder")
        .transport()
}

pub(super) fn control(alias: &str, reason: &str, action: RealtimeAction) -> RuntimeOperation {
    RuntimeOperation::RealtimeControl {
        instance_alias: alias.to_owned(),
        holder_id: holder(),
        hold_reason: SchedulingPauseReason::new(reason).expect("hold reason"),
        action,
    }
}

fn pause(
    alias: &str,
    reason: &str,
    pause_mode: SchedulingPauseMode,
    expires_at_unix_ms: Option<u64>,
) -> RuntimeOperation {
    RuntimeOperation::PauseScheduling {
        scope: SchedulingPauseScope::Instance {
            instance_alias: alias.to_owned(),
        },
        pause_reason: SchedulingPauseReason::new(reason).expect("pause reason"),
        drain_timeout_ms: 1_000,
        pause_mode,
        expires_at_unix_ms,
    }
}

pub(super) const fn declare(mode: RealtimeMode) -> RealtimeAction {
    RealtimeAction::Declare { mode }
}

/// The answer of a completed receipt.
#[track_caller]
pub(super) fn answered(receipt: &RuntimeReceipt) -> RealtimeControlAnswer {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(receipt.outcome().code().as_str(), COMPLETED, "{receipt:?}");
    let Some(RuntimeResult::RealtimeControlled { answer }) = receipt.result() else {
        panic!("a realtime answer: {receipt:?}");
    };
    (**answer).clone()
}

/// The answer that `alias` is normal.
pub(super) fn normal(alias: &str) -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        instance_alias: alias.to_owned(),
        mode: RealtimeMode::Normal,
        declaration: None,
        judgement: None,
        resumed: None,
        ran_ms: None,
        agent_press: None,
        run_out: None,
    }
}

/// Realtime S3: the judgement of a realtime answer on a screen that shows `result`, another page of
/// the package: `not_in_battle` on its first frame, nothing pressed.
#[track_caller]
fn assert_not_in_battle(answer: &RealtimeControlAnswer) {
    let judged = answer.judgement.as_deref().expect("a judgement");
    assert_eq!(judged.press, RealtimePress::Pause, "{answer:?}");
    assert_eq!(
        judged.verdict,
        Some(RealtimeVerdict::NotInBattle),
        "{answer:?}"
    );
    assert_eq!(judged.presses, 0, "{answer:?}");
    assert_eq!(judged.frames.len(), 1, "{answer:?}");
    assert_eq!(judged.frames[0].pages, ["result"], "{answer:?}");
}

/// Denied with `code`, answering nothing, its operation the request's.
#[track_caller]
pub(super) fn assert_refused(receipt: &RuntimeReceipt, code: &str) {
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
    assert!(receipt.result().is_none(), "{receipt:?}");
}

/// The value `key` of `receipt`'s outcome.
pub(super) fn value(receipt: &RuntimeReceipt, key: &str) -> Option<Value> {
    receipt.outcome().value(key).cloned()
}

/// The row of A that a declaration under the hold whose deadline is `due` writes, declared at
/// `since`.
fn row(due: u64, since: u64) -> BTreeMap<String, FactScalar> {
    let text = |value: &str| FactScalar::String(value.to_owned());
    BTreeMap::from([
        ("instance_alias".to_owned(), text(A)),
        ("hold_reason".to_owned(), text(HOLD)),
        ("hold_due_unix_ms".to_owned(), FactScalar::TimestampMs(due)),
        ("mode".to_owned(), text("realtime")),
        ("game".to_owned(), text(GAME)),
        ("server".to_owned(), text(SERVER)),
        ("package_id".to_owned(), text(REALTIME_PACK)),
        ("since_unix_ms".to_owned(), FactScalar::TimestampMs(since)),
    ])
}

/// The one row of `rows`, A's under the hold whose deadline is `due`, declared between `before`
/// and `after` on the Runtime's clock.
#[track_caller]
fn assert_one_row(rows: Option<Vec<BTreeMap<String, FactScalar>>>, due: u64, window: (u64, u64)) {
    let rows = rows.expect("host.realtime_holds is recorded");
    let [written] = rows.as_slice() else {
        panic!("one row: {rows:?}");
    };
    let Some(FactScalar::TimestampMs(since)) = written.get("since_unix_ms") else {
        panic!("since_unix_ms: {written:?}");
    };
    assert!(
        (window.0..=window.1).contains(since),
        "declared within the request: {written:?}"
    );
    assert_eq!(written, &row(due, *since));
}

// ---- The tests.

#[test]
fn realtime_s2_a_declaring_realtime_answers_the_declaration_and_writes_the_row() {
    let held = Realtime::start();
    held.declare_file(&accepted());
    let due = held.now() + 10 * MINUTE_MS;
    held.hold(A, due);
    let before = held.now();
    let declared = answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    let after = held.now();
    assert_eq!(declared.instance_alias, A);
    assert_eq!(declared.mode, RealtimeMode::Realtime);
    assert_eq!(
        declared.declaration,
        Some(RealtimeDeclarationView {
            game: GAME.to_owned(),
            server: SERVER.to_owned(),
            package_id: REALTIME_PACK.to_owned(),
            sets: vec![RealtimeSetView {
                id: "field".to_owned(),
                operable_while_paused: true,
                resume_lead_ms: 0,
            }],
        })
    );
    // Realtime S3 (the coordinator's rulings of 12-20, item 2): judged at once.
    assert_not_in_battle(&declared);
    assert_one_row(held.rows(), due, (before, after));
    // A is realtime: after a press its screen is judged.
    let pressed = answered(&held.control(A, HOLD, RealtimeAction::AfterPress));
    assert_eq!(pressed.mode, RealtimeMode::Realtime);
    assert_eq!(pressed.declaration, None);
    assert_not_in_battle(&pressed);
    assert_eq!(
        held.states[A].input_count.load(Ordering::Acquire),
        0,
        "nothing is pressed"
    );
    held.close();
}

#[test]
fn realtime_s2_b_declaring_normal_drops_the_row_and_a_resume_or_step_is_not_declared() {
    let held = Realtime::start();
    held.declare_file(&accepted());
    let due = held.now() + 10 * MINUTE_MS;
    held.hold(A, due);
    answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    assert_eq!(held.rows().map(|rows| rows.len()), Some(1));

    assert_eq!(
        answered(&held.control(A, HOLD, declare(RealtimeMode::Normal))),
        normal(A)
    );
    assert_eq!(held.rows(), Some(Vec::new()), "the row is dropped");
    assert_eq!(
        answered(&held.control(A, HOLD, RealtimeAction::AfterPress)),
        normal(A)
    );
    for action in [RealtimeAction::Resume, RealtimeAction::Step { run_ms: 100 }] {
        let refused = held.control(A, HOLD, action);
        assert_refused(&refused, SharedCode::RealtimeNotDeclared.as_str());
        assert_eq!(value(&refused, "alias"), Some(json!(A)));
        assert_eq!(value(&refused, "hold_reason"), Some(json!(HOLD)));
    }
    // A step of no time or of more than the bound is refused by the request's own check, sent as
    // a client that skipped it would send it.
    for run_ms in [0, 10_001] {
        let mut step = serde_json::to_value(control(A, HOLD, RealtimeAction::Step { run_ms: 100 }))
            .expect("operation JSON");
        step["action"]["run_ms"] = json!(run_ms);
        assert_refused(&held.send_wire(step), "invalid_realtime_control");
    }
    held.close();
}

#[test]
fn realtime_s2_c_no_file_and_no_entry_of_the_server_are_absent() {
    let held = Realtime::start();
    held.hold(A, held.now() + 10 * MINUTE_MS);
    // The game root holds no `realtime.json`.
    let absent = held.control(A, HOLD, declare(RealtimeMode::Realtime));
    assert_refused(&absent, RealtimeCode::DeclarationAbsent.as_str());
    assert_eq!(value(&absent, "alias"), Some(json!(A)));
    assert_eq!(value(&absent, "game"), Some(json!(GAME)));
    assert_eq!(value(&absent, "server"), Some(json!(SERVER)));
    assert!(value(&absent, "path").is_some(), "{absent:?}");
    // The file declares another server only.
    held.declare_file(&declaration(vec![entry(
        "other",
        REALTIME_PACK,
        sound_set(),
    )]));
    assert_refused(
        &held.control(A, HOLD, declare(RealtimeMode::Realtime)),
        RealtimeCode::DeclarationAbsent.as_str(),
    );
    assert_eq!(held.rows(), None, "nothing is written");
    held.close();
}

#[test]
fn realtime_s2_d_each_problem_of_the_declaration_is_invalid_with_its_word() {
    let held = Realtime::start();
    held.hold(A, held.now() + 10 * MINUTE_MS);
    let outside = json!({"kind": "rect", "x": 14, "y": 0, "width": 4, "height": 4});
    let cases = [
        // A file the reader refuses: no server entry at all.
        (
            declaration(Vec::new()),
            "file_invalid",
            "/servers",
            Some("realtime_out_of_limits"),
            None,
        ),
        // A's server second in the file: its entry's place is kept.
        (
            declaration(vec![
                entry("other", REALTIME_PACK, sound_set()),
                entry(SERVER, ABSENT_PACK, sound_set()),
            ]),
            "package_not_listed",
            "/servers/1/package_id",
            Some("package_not_listed"),
            Some(ABSENT_PACK),
        ),
        (
            declaration(vec![entry(SERVER, BROKEN_PACK, sound_set())]),
            "package_unreadable",
            "/servers/0/package_id",
            None,
            Some(BROKEN_PACK),
        ),
        (
            declaration(vec![entry(SERVER, ELSEWHERE_PACK, sound_set())]),
            "identity_mismatch",
            "/servers/0/package_id",
            Some("realtime_identity_mismatch"),
            Some(ELSEWHERE_PACK),
        ),
        (
            declaration(vec![entry(SERVER, ROUTE_PACK, sound_set())]),
            "package_ineligible",
            "/servers/0/package_id",
            Some("realtime_package_ineligible"),
            Some(ROUTE_PACK),
        ),
        (
            declaration(vec![entry(
                SERVER,
                REALTIME_PACK,
                battle_set(
                    "boss_field",
                    "battle_paused",
                    json!({"kind": "target", "target_id": PAUSE_ICON}),
                    json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4}),
                ),
            )]),
            "page_unknown",
            "/servers/0/sets/0/battle_pages/0",
            Some("realtime_page_unknown"),
            Some(REALTIME_PACK),
        ),
        (
            declaration(vec![entry(
                SERVER,
                REALTIME_PACK,
                battle_set(
                    "battle_field",
                    "battle_paused",
                    json!({"kind": "target", "target_id": "boss_corner"}),
                    json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4}),
                ),
            )]),
            "target_unknown",
            "/servers/0/sets/0/pause/target_id",
            Some("realtime_target_unknown"),
            Some(REALTIME_PACK),
        ),
        // Realtime S3 fix round 1 (the coordinator's rulings of 12-20 on S3, item 7): a click that
        // follows a colour probe, which gives no box to press.
        (
            declaration(vec![entry(
                SERVER,
                REALTIME_PACK,
                battle_set(
                    "battle_field",
                    "battle_paused",
                    json!({"kind": "target", "target_id": "battle_field_colour"}),
                    json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4}),
                ),
            )]),
            "target_boxless",
            "/servers/0/sets/0/pause/target_id",
            Some("realtime_target_boxless"),
            Some(REALTIME_PACK),
        ),
        (
            declaration(vec![entry(
                SERVER,
                REALTIME_PACK,
                battle_set(
                    "battle_field",
                    "battle_paused",
                    json!({"kind": "target", "target_id": PAUSE_ICON}),
                    outside,
                ),
            )]),
            "click_outside",
            "/servers/0/sets/0/resume",
            Some("realtime_click_outside"),
            Some(REALTIME_PACK),
        ),
    ];
    for (file, problem, pointer, word, package_id) in cases {
        held.declare_file(&file);
        let refused = held.control(A, HOLD, declare(RealtimeMode::Realtime));
        assert_refused(&refused, RealtimeCode::DeclarationInvalid.as_str());
        assert_eq!(value(&refused, "realtime_problem"), Some(json!(problem)));
        assert_eq!(
            value(&refused, "json_pointer"),
            Some(json!(pointer)),
            "{problem}"
        );
        assert_eq!(
            value(&refused, "standard_pack_problem"),
            word.map(|word| json!(word)),
            "{problem}"
        );
        assert_eq!(
            value(&refused, "package_id"),
            package_id.map(|package_id| json!(package_id)),
            "{problem}"
        );
        assert_eq!(value(&refused, "alias"), Some(json!(A)), "{problem}");
        assert_eq!(value(&refused, "game"), Some(json!(GAME)), "{problem}");
        assert_eq!(value(&refused, "server"), Some(json!(SERVER)), "{problem}");
        assert!(value(&refused, "path").is_some(), "{problem}");
    }
    assert_eq!(held.rows(), None, "nothing is written");
    // Each word of the check of the references has its own `realtime_problem`, a target that
    // gives no box to press included.
    for (word, problem) in [
        (
            StandardPackProblem::PackageNotListed,
            RealtimeProblem::PackageNotListed,
        ),
        (
            StandardPackProblem::RealtimeIdentityMismatch,
            RealtimeProblem::IdentityMismatch,
        ),
        (
            StandardPackProblem::RealtimePackageIneligible,
            RealtimeProblem::PackageIneligible,
        ),
        (
            StandardPackProblem::RealtimePageUnknown,
            RealtimeProblem::PageUnknown,
        ),
        (
            StandardPackProblem::RealtimeTargetUnknown,
            RealtimeProblem::TargetUnknown,
        ),
        (
            StandardPackProblem::RealtimeTargetBoxless,
            RealtimeProblem::TargetBoxless,
        ),
        (
            StandardPackProblem::RealtimeClickOutside,
            RealtimeProblem::ClickOutside,
        ),
    ] {
        assert_eq!(reference_problem(word), problem, "{word:?}");
    }
    held.close();
}

#[test]
fn realtime_s2_e_no_hold_another_reason_and_no_deadline_are_each_a_missing_hold() {
    let held = Realtime::start();
    held.declare_file(&accepted());
    let actions = [declare(RealtimeMode::Realtime), RealtimeAction::AfterPress];
    // No pause holds A.
    for action in actions.clone() {
        let refused = held.control(A, HOLD, action);
        assert_refused(&refused, RealtimeCode::HoldMissing.as_str());
        assert_eq!(value(&refused, "alias"), Some(json!(A)));
        assert_eq!(value(&refused, "hold_reason"), Some(json!(HOLD)));
        assert_eq!(value(&refused, "pause_reason"), None);
        assert_eq!(value(&refused, "due_at_unix_ms"), None);
    }
    // A hold of another reason.
    let due = held.now() + 10 * MINUTE_MS;
    held.hold(A, due);
    for action in actions.clone() {
        let refused = held.control(A, OTHER, action);
        assert_refused(&refused, RealtimeCode::HoldMissing.as_str());
        assert_eq!(value(&refused, "hold_reason"), Some(json!(OTHER)));
        assert_eq!(value(&refused, "pause_reason"), Some(json!(HOLD)));
        assert_eq!(value(&refused, "due_at_unix_ms"), Some(json!(due)));
    }
    // A person's pause, which has no deadline, named by its own reason.
    held.resume(A);
    held.person_pause(A);
    for action in actions {
        let refused = held.control(A, PERSON, action);
        assert_refused(&refused, RealtimeCode::HoldMissing.as_str());
        assert_eq!(value(&refused, "pause_reason"), Some(json!(PERSON)));
        assert_eq!(value(&refused, "due_at_unix_ms"), None);
    }
    assert_eq!(held.rows(), None, "nothing is written");
    held.close();
}

#[test]
fn realtime_s2_f_an_application_without_a_game_and_server_is_refused() {
    let held = Realtime::start();
    held.declare_file(&accepted());
    held.hold(C, held.now() + 10 * MINUTE_MS);
    let refused = held.control(C, HOLD, declare(RealtimeMode::Realtime));
    assert_refused(&refused, HostCode::InvalidApplicationIdentity.as_str());
    assert_eq!(value(&refused, "alias"), Some(json!(C)));
    assert_eq!(held.rows(), None, "nothing is written");
    // What needs no identity is answered.
    assert_eq!(
        answered(&held.control(C, HOLD, RealtimeAction::AfterPress)),
        normal(C)
    );
    held.close();
}

#[test]
fn realtime_s2_g_a_row_counts_no_more_once_its_hold_is_resumed_held_again_or_displaced() {
    let held = Realtime::start();
    held.declare_file(&accepted());
    let first = held.now() + 10 * MINUTE_MS;
    held.hold(A, first);
    answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    let written = held.rows();
    // Resumed: no hold.
    held.resume(A);
    assert_refused(
        &held.control(A, HOLD, RealtimeAction::AfterPress),
        RealtimeCode::HoldMissing.as_str(),
    );
    // Held again by the same reason with another deadline: the row was another hold's.
    let second = first + MINUTE_MS;
    held.hold(A, second);
    assert_eq!(
        answered(&held.control(A, HOLD, RealtimeAction::AfterPress)),
        normal(A)
    );
    assert_eq!(held.rows(), written, "nothing cleans the row up");
    // Declared again under this hold, then displaced by a person's pause.
    answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    held.person_pause(A);
    let displaced = held.control(A, HOLD, RealtimeAction::AfterPress);
    assert_refused(&displaced, RealtimeCode::HoldMissing.as_str());
    assert_eq!(value(&displaced, "pause_reason"), Some(json!(PERSON)));
    let rows = held.rows().expect("the fact");
    assert_eq!(
        rows.len(),
        1,
        "the row stays until the next write: {rows:?}"
    );
    held.close();
}

#[test]
fn realtime_s2_h_the_row_and_its_hold_come_back_with_a_restart_and_the_row_still_counts() {
    let held = Realtime::start();
    held.declare_file(&accepted());
    let due = held.now() + 10 * MINUTE_MS;
    held.hold(A, due);
    answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    let written = held.rows();
    let held = held.restart();
    assert_eq!(held.rows(), written, "the fact comes back");
    // The hold came back with its deadline, so the row counts: A is realtime, its package loaded
    // again from the root (Realtime S3) and its screen judged after a press.
    let pressed = answered(&held.control(A, HOLD, RealtimeAction::AfterPress));
    assert_eq!(pressed.mode, RealtimeMode::Realtime);
    assert_not_in_battle(&pressed);
    // And declared normal under it, the row is dropped.
    assert_eq!(
        answered(&held.control(A, HOLD, declare(RealtimeMode::Normal))),
        normal(A)
    );
    assert_eq!(held.rows(), Some(Vec::new()));
    held.close();
}

#[test]
fn realtime_s2_i_after_a_press_under_a_normal_takeover_captures_nothing_and_takes_no_lease() {
    let held = Realtime::start();
    held.hold(A, held.now() + 10 * MINUTE_MS);
    let captures = held.states[A].capture_count.load(Ordering::Acquire);
    let request = Realtime::request(control(A, HOLD, RealtimeAction::AfterPress));
    assert_eq!(answered(&held.submit(&request)), normal(A));
    assert_eq!(
        held.states[A].capture_count.load(Ordering::Acquire),
        captures,
        "no frame is captured"
    );
    assert!(
        of_request(&held.host, request.request_id()).is_empty(),
        "nothing is recorded for the request: no lease, no frame"
    );
    let (holder, waiting) = held
        .host
        .instance_claims_for_test(A)
        .expect("the device's claims");
    assert!(
        holder.is_none() && waiting.is_empty(),
        "no lease: {holder:?} {waiting:?}"
    );
    assert_eq!(held.rows(), None, "nothing is written");
    held.close();
}
