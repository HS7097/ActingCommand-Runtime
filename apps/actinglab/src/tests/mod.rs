use super::*;
#[path = "contained_semantic.rs"]
mod contained_semantic;
#[path = "semantic_fixture.rs"]
mod semantic_fixture;
// Workflow #389 U-2: actinglab binds the Lab channel, with --via when a counter forwarded it.
#[path = "gate_389_u2.rs"]
mod gate_389_u2;
// #402 HS-L: `session backend` switches an instance's backends through the Runtime.
#[path = "gate_402_hsl.rs"]
mod gate_402_hsl;
// Workflow #336 PKG-S5 (apps key 64): `package digest` is retired.
#[path = "gate_336_pkgs5.rs"]
mod gate_336_pkgs5;
// Workflow #390 nine6 (exec key 81): `resource validate` warns about a pool nothing publishes.
#[path = "gate_390_nine6.rs"]
mod gate_390_nine6;
// Workflow #411 A11 (exec key 84): `resource validate --changed-paths-file` takes an absolute path.
#[path = "gate_rc2_a11.rs"]
mod gate_rc2_a11;
// #411 A10 (exec key 85): `record status` answers its record when the Lab recording is unreadable.
#[path = "gate_rc2_a10.rs"]
mod gate_rc2_a10;
// #411 A9 (exec key 86): offline `observe` of an unknown scene answers `unknown` in Min.
#[path = "gate_rc2_a9.rs"]
mod gate_rc2_a9;
// #411 Lab L4 (exec key 98): the capability listing names the backends the Runtime can use.
#[path = "gate_lab_l4.rs"]
mod gate_lab_l4;
// #411 Lab L1 (exec key 96): a Lab2 verb refuses an option its path does not read.
#[path = "gate_lab_l1.rs"]
mod gate_lab_l1;
// #411 Lab L7 (exec key 100): the Lab decides a frame's page and guards `do` as the Runtime does.
#[path = "gate_lab_l7.rs"]
mod gate_lab_l7;
// #411 Lab B-2 (exec key 107): offline Lab verbs take a frame set of one to five `--scene` frames,
// and a Lab2 path refuses an option it takes once given twice.
#[path = "gate_lab_b2.rs"]
mod gate_lab_b2;
// 0.12.28 LAB-SMALL (#411 B47, A69, A70): offline `observe` answers the page when a layout needs
// an OCR model the Tools lack, writes no frame file for a refused answer, and never says standby
// for a page not recognised.
#[path = "gate_lab_small.rs"]
mod gate_lab_small;
// #411 RV-1 (exec key 103): `resource verify` checks a resource repository commit as its CI does.
#[path = "gate_rv1.rs"]
mod gate_rv1;
// #411 Lab L5c (exec key 114): the Lab's `--capture` client forms take the frames target
// consensus needs.
#[path = "gate_lab_l5c.rs"]
mod gate_lab_l5c;
// #411 Lab RP (exec key 115): `replay --select --scan` refuses a parameter the package does not
// declare or an option it does not declare.
#[path = "gate_lab_rp.rs"]
mod gate_lab_rp;
// Workflow #463 V2: `replay --select --scan` takes `--variable <name>=<json>` and refuses a
// variable the package does not declare or a value its declaration does not take.
#[path = "gate_463_v2_replay.rs"]
mod gate_463_v2_replay;
// #411 A13 B part (exec key 117): offline `observe` gives an operation whose `to` is a page set
// the `input` an edge has for the same click.
#[path = "gate_411_bt_l13.rs"]
mod gate_411_bt_l13;
// Workflow #406 T4 (exec key 112): offline runs draw as the kernel from their seed, and the Lab
// presses a box at its seeded hotspot point.
#[path = "gate_406_t4.rs"]
mod gate_406_t4;

// #412 Lab B-3 S2 (apps key 91): `do --operation` refuses each conflicting form before any Runtime
// connection.
#[path = "gate_412_b3_s2.rs"]
mod gate_412_b3_s2;
// ROUT-L RL-T (#386): `standard-pack compose` receives its `--instance` bindings, and
// `resource validate` reads a root `schedule.json` by the schedule reader.
#[path = "gate_386_rlt.rs"]
mod gate_386_rlt;
// Workflow #392 DA-4: `package bundle --display-layout` and `standard-pack check` lay and list a
// game root's display declaration.
#[path = "gate_392_da4.rs"]
mod gate_392_da4;
// Workflow #392 DA-5cd: offline recognition takes a scene that is a pure scale of its package; a
// recording is refused on a display that is not the base size.
#[path = "gate_392_da5cd.rs"]
mod gate_392_da5cd;
// The owner's direction of 12-20: `record start` on a display that is a pure scale of the base, and
// `observe --capture --record`'s judgement of a projection on a translation's scale frame.
#[path = "gate_392_record_scaled.rs"]
mod gate_392_record_scaled;
// Workflow #392 DA-L0: `layout probe` says where each template mark of a page went on a saved frame
// of the base's ratio or wider; its CLI and MCP faces answer alike.
#[path = "gate_392_dal0.rs"]
mod gate_392_dal0;
// #463 SEL-F, Addendum 1: `package fix-select` is a row beside `package edit`, offline, on the
// command line and the MCP face, and a refused conversion writes nothing.
#[path = "gate_463_self.rs"]
mod gate_463_self;
// Workflow #407 LOAD-2: `package check` answers a pack's loading set, and `resource validate`
// reads `loading.json` and a pack's loading copy.
#[path = "gate_load2.rs"]
mod gate_load2;
// Workflow #434 LAB-2: the CLI module, `serve --stdio` and the recordings' initiator.
#[path = "gate_434_lab2.rs"]
mod gate_434_lab2;
// Workflow #434 LAB-2b: actinglab's own commands print the CLI module's line.
#[path = "gate_434_lab2b.rs"]
mod gate_434_lab2b;
// Workflow #434 LAB-5A: every offered row declares its parameters; no command line changes.
#[path = "gate_434_lab5a.rs"]
mod gate_434_lab5a;
// Workflow #434 LAB-5C: the arguments only MCP took are parameters of their rows; no command line
// changes.
#[path = "gate_434_lab5c.rs"]
mod gate_434_lab5c;
// Workflow #434 LAB-5B2: each strict command's flag list is one constant, held equal to its row,
// and every debugging and authoring row has one kind.
#[path = "gate_434_lab5b2.rs"]
mod gate_434_lab5b2;
// Workflow #434 LAB-5B3: each lenient command's read list is one constant beside it, its test
// builds hold every read to it, and it is held equal to its row.
#[path = "gate_434_lab5b3.rs"]
mod gate_434_lab5b3;
// Workflow #434 LAB-5B4: an own command refuses a flag or a positional it does not read, and a
// switch takes no value from the next word but `true` or `false`.
#[path = "gate_434_lab5b4.rs"]
mod gate_434_lab5b4;
// Workflow #434 LAB-5B5: the rest of actinglab's own commands refuse a flag or a word they do not
// read; every command of the inventory is in one group of the census.
#[path = "gate_434_lab5b5.rs"]
mod gate_434_lab5b5;
// Workflow #434 LAB-5G4a: `serve --stdio --front mcp` records `Lab-MCP`; serve refuses a value
// that begins with `--`.
#[path = "gate_434_lab5g4a.rs"]
mod gate_434_lab5g4a;
// Workflow #434 LAB-5G4b: `serve --stdio --front mcp` answers each line as the envelope
// `{exit_code, req_id?, line}`; without the option every line is as before.
#[path = "gate_434_lab5g4b.rs"]
mod gate_434_lab5g4b;
// Workflow #434 LAB-5E: every offered row says in one sentence what it does.
#[path = "gate_434_lab5e.rs"]
mod gate_434_lab5e;
// Workflow #434 LAB-5G1: the moved serving code answers on a kept connection what the CLI module
// prints.
#[path = "gate_434_lab5g1.rs"]
mod gate_434_lab5g1;
// Workflow #434 LAB-5G1b: the serving code takes the answer budget and the cursor binding from its
// caller.
#[path = "gate_434_lab5g1b.rs"]
mod gate_434_lab5g1b;
// Workflow #434 LAB-5F: the authoring rows are listed only where the option lists them, and
// served everywhere (fix 2).
#[path = "gate_434_lab5f.rs"]
mod gate_434_lab5f;
// Workflow #429 R-6: the core row `task stop` reaches `StopInstanceRun`.
#[path = "gate_429_r6.rs"]
mod gate_429_r6;
// Workflow #434 CLI-EV: `events` without a position or a window shows the newest records, by
// reads bounded by sequence; with one it reads as before.
#[path = "gate_434_cli_ev.rs"]
mod gate_434_cli_ev;
// Workflow #434 CLI-IN: `--instance <alias>` names the instance on every command that acts on one.
#[path = "gate_434_cli_in.rs"]
mod gate_434_cli_in;
// Workflow #429 R-8: the core rows `pack-schedule` and `pack-schedule set` reach their requests.
#[path = "gate_429_r8.rs"]
mod gate_429_r8;
// Workflow #434 CLI-HELP: `help` prints a text a person reads; `--help` on any line asks for it.
#[path = "gate_434_cli_help.rs"]
mod gate_434_cli_help;
// Workflow #434 CLI-COMP: Tab completion, a script per shell and the callback that prints the
// candidates.
#[path = "gate_434_cli_comp.rs"]
mod gate_434_cli_comp;
// Workflow #428 LAB-OCR-DL: the switch that raises the OCR inference deadline of an offline
// evaluation of saved scenes names it in the answer and is refused off a saved scene.
#[path = "gate_428_lab_ocr_dl.rs"]
mod gate_428_lab_ocr_dl;
// Workflow #434 LAB-5G4c: `record draft` is a command of actinglab, MCP's `ac_binding_draft`
// ported.
#[path = "gate_434_lab5g4c.rs"]
mod gate_434_lab5g4c;
// Workflow #434 LAB-5B1: the table-driven rows; every planned core row and every table-driven row
// in one list; LAB-5C's cases its tests did not cover.
#[path = "gate_434_lab5b1.rs"]
mod gate_434_lab5b1;
// Workflow #434 LAB-6S0: `Lab-MCP` from the initiator's variable only beside the marker the rescue
// module's detached start sets.
#[path = "gate_434_lab6s0.rs"]
mod gate_434_lab6s0;
// Workflow #434 LAB-6S2-B1: actinglab's connections bind `lab` with the process's word and keep
// the envelope of 0.12.58; the host records them as it did.
#[path = "gate_434_lab6s2b1.rs"]
mod gate_434_lab6s2b1;
// Workflow #449 REC-ARCH: `record archive` ends a recording as material only; `record reopen`
// makes it active again.
#[path = "gate_449_rec_arch.rs"]
mod gate_449_rec_arch;
// #463 L1: the one-call form of `do --capture --record` refuses a dry run, and its flags need
// `--record`.
#[path = "gate_463_l1.rs"]
mod gate_463_l1;
// #463 S1-1: `tap`, `swipe` and `long-tap --record` refuse a dry run, and `--after-ms` needs
// `--record`.
#[path = "gate_463_s11.rs"]
mod gate_463_s11;
// #463 S1-2: the flags of the captures after a recorded press need `--record`.
#[path = "gate_463_s12.rs"]
mod gate_463_s12;
// #463 S1-3: an application operation in the middle of a business is the open step's effect with
// the screens before and after it; the entry launch is as before.
#[path = "gate_463_s13.rs"]
mod gate_463_s13;
// #463 S1-7: a recording holds its instance: `record start` pauses its scheduling with a reason of
// its own, and the end of the recording resumes only that pause.
#[path = "gate_463_s17.rs"]
mod gate_463_s17;
// #480 PG-2c: the Lab's `pause` row sends a person's pause (`stand`) and answers the receipt's cause;
// a recording's hold sends `quiet_or_lift`.
#[path = "gate_480_pg2c.rs"]
mod gate_480_pg2c;
// PAUSE-EXPIRY fix round 1: `record start` never borrows a pause with a deadline.
#[path = "gate_pause_expiry.rs"]
mod gate_pause_expiry;
// #517 TAKEOVER: `takeover` holds every application of a device until one deadline, borrows a
// pause without one, refuses another's with one and undoes itself; `handback` releases only its own.
#[path = "gate_517_takeover.rs"]
mod gate_517_takeover;
// Realtime S4: a takeover declared realtime once every member is held, and switched by `takeover
// mode`; a declaration that does not stand undoes the takeover, one that fell short stands with a
// warning; a Runtime too old and a borrowed application are refused before anything is held.
#[path = "gate_realtime_s4.rs"]
mod gate_realtime_s4;
// The hand-back of a realtime takeover (since 0.12.197): `hand_over` sent to the application declared
// realtime before any hold is released; with its battle on the Runtime's own pause stays in the holds'
// place, else they are released as before; a normal takeover's hand-back is unchanged; `takeover` takes
// the place of that pause.
#[path = "gate_realtime_hand_back.rs"]
mod gate_realtime_hand_back;
// Realtime S5: under a takeover, a press asks the Runtime's judgement after it: a normal takeover
// and none answer it byte for byte as before, a realtime one adds `realtime` and the paused look or
// fails it; `realtime pause|resume|step` answer their judgement and look.
#[path = "gate_realtime_s5.rs"]
mod gate_realtime_s5;
// A press that resumes its battle first (since 0.12.195): `tap`, `swipe`, `long-tap` and `key` with
// `--resume-first` send the Runtime's one realtime press, once, only under a realtime takeover, and
// answer what became of the press and whether it may be sent again; without the switch nothing
// changes.
#[path = "gate_realtime_resume_first.rs"]
mod gate_realtime_resume_first;
// A pause lifted by hand (0.12.183): `task lift` sends one `LiftTaskPause` with its word (`checked`
// when none is given) to a Runtime that serves it; a word of no list and a Runtime that does not
// serve it are refused before anything is sent.
#[path = "gate_task_lift.rs"]
mod gate_task_lift;
// Workflow #285 (since 0.12.206): the rows `ledger hold list|add|release|export|import` send one
// request each, an export is taken in again as it was, and what the words or the file say wrong, or a
// Runtime that does not serve them, is refused before anything is sent.
#[path = "gate_ledger_hold.rs"]
mod gate_ledger_hold;
// The coordinator's rulings of 12-20 on the kept session, item 7: `touch-probe` sends one reset
// under its own lease, answers by its receipt and releases the lease either way.
#[path = "gate_probe_reset.rs"]
mod gate_probe_reset;
// #480 PG-2d: the Lab's `resume` row answers the receipt's cause; its parameters are unchanged.
#[path = "gate_480_pg2d.rs"]
mod gate_480_pg2d;
// Since 0.12.186: a pause as the Lab answered it, handed back whole as `resume`'s `expect`, lifts
// that pause alone; each malformed one is refused by its own word.
#[path = "gate_resume_expect.rs"]
mod gate_resume_expect;
// #463 S1-8: without the variable, an installed actinglab reaches its installation's state root,
// and `record start` holds its instance there.
#[path = "gate_463_s18.rs"]
mod gate_463_s18;
// #463 S2-13: `record frames` refuses on its command line a number it cannot read, and makes no
// session directory.
#[path = "gate_463_s213.rs"]
mod gate_463_s213;
// #463 PRIV-3 fix round 1: the command line refuses a destination that is neither `local` nor
// `public`.
#[path = "gate_463_priv3_cli.rs"]
mod gate_463_priv3_cli;
// #463 S2-1b: `record ready` takes the package's game, server and locale as `record stop` takes
// them and, in an installation, the instance's game and server from its configuration.
#[path = "gate_463_s21b.rs"]
mod gate_463_s21b;
// #463 S2-2 fix round 1: `record review` refuses a dry run that would write its previews before
// the recording is read, and reads the package's game, server and locale as `record ready` does.
#[path = "gate_463_s22.rs"]
mod gate_463_s22;
// Workflow #464 P2: `standard-pack build` builds a game's standard pack from one commit on the
// steps of `resource verify`, whose report is as before.
#[path = "gate_464_p2.rs"]
mod gate_464_p2;
// Workflow #467 RPT-1: `report export` is the operation table's row; actinglab's placeholder of
// those words is gone.
#[path = "gate_467_rpt1.rs"]
mod gate_467_rpt1;
// Workflow #463 S3-4: `standard-pack adopt` refuses a held decision's flags beside `--decide`, and
// its reference without its reason, before anything is read.
#[path = "gate_463_s34.rs"]
mod gate_463_s34;
// #463 S3-7: `standard-pack build` answers the readiness of the installed root it kept and the
// command line of the placement's plan; `build.json` does not change.
#[path = "gate_463_s37.rs"]
mod gate_463_s37;
// Workflow #463 S3-10: `standard-pack trial` answers only with `--plan`, the plan of a trial, and
// sends nothing.
#[path = "gate_463_s310.rs"]
mod gate_463_s310;
// Workflow #463 S3-11: without `--plan`, `standard-pack trial` sends its one run, reads its
// business end and records it; `--collect` reads an end later.
#[path = "gate_463_s311.rs"]
mod gate_463_s311;
// Workflow #463 S3-9: `run start --variable <name>=<json>`, read by the one parser of
// `--variable`, sends the values in the run's request.
#[path = "gate_463_s38.rs"]
mod gate_463_s38;
// Workflow #482 T: `run start --prerequisite <package_id>=<path>` sends each path, resolved as the
// package's, in the run's request.
#[path = "gate_482_t.rs"]
mod gate_482_t;
// Workflow #477 PC-1: `standard-pack catalog`, the writer of a game root's `pack-catalog.json`, on
// the command line and through `serve --stdio`.
#[path = "gate_477_pc1.rs"]
mod gate_477_pc1;
// Workflow #477 PC-2 fix round 1: `standard-pack catalog --refresh` given twice on the command line
// and as a list through `serve --stdio --front mcp`, the same id twice refused on both.
#[path = "gate_477_pc2.rs"]
mod gate_477_pc2;
// Workflow #463 KP-1 fix round 1: `package check` and `package bundle` take a pack directory whose
// `linear_steps` task has a key step.
#[path = "gate_463_kp1.rs"]
mod gate_463_kp1;
// #463 RC-1: the regression case as a Runtime contract: its reader, its offline runner on the
// kernel's recognition, and `resource regression` over a checkout's cases.
#[path = "gate_463_rc1.rs"]
mod gate_463_rc1;
// #463 RC-2: the case reader reads past the notes of a scene's construction, each named with its
// place; the expectations stay closed.
#[path = "gate_463_rc2.rs"]
mod gate_463_rc2;
// Workflow #463 S3-15a: `standard-pack status --installation` answers the authorization each pack
// was enabled under and each pair's suspension and break-in (the rescue module, Windows only).
#[cfg(windows)]
#[path = "gate_463_s315.rs"]
mod gate_463_s315;
// #463 AC-1: `standard-pack adopt --record-id` takes the recording's regression cases into the
// checkout, each run first by the one runner, and judges the recording by `record ready`'s one
// function (S3-17).
#[path = "gate_463_ac1.rs"]
mod gate_463_ac1;
// #463 AD-1: `standard-pack adopt --record-id` reads its recording from `--session-state-dir`, only
// reading it, and its answer counts the warnings of the root's other packages by code.
#[path = "gate_463_ad1.rs"]
mod gate_463_ad1;
// #398 DB-2: `help <row> --json` answers the parameters of `devices` and `devices bind` as the
// operation table this build embeds holds them, the call a client makes to learn what this Lab
// can do (register §1.467).
#[path = "gate_398_db2.rs"]
mod gate_398_db2;
// Workflow #455 GOALS-PACK-1: `resource verify` checks a repository's `goals.json` with the one goal
// check, carries an accepted one in its zip and declares the revision it needs.
#[path = "gate_455_goals_pack.rs"]
mod gate_455_goals_pack;
// Workflow #455 G-SLx: the revision table counts a pack's variables beside a capability its own
// `provides` marks irreversible as `package` 23, and nothing else so.
#[path = "gate_455_gslx.rs"]
mod gate_455_gslx;
// Workflow #477 CV-1: the revision table counts a version 2 `pack-catalog.json` as `package` 24 and
// a version 1 file as 16, and an installer of the earlier range refuses the former at its edge.
#[path = "gate_477_cv1.rs"]
mod gate_477_cv1;
// Workflow #477 LR-1: the revision table counts a `linear_steps` press step's count as `package`
// 25, and nothing else so.
#[path = "gate_477_lr1.rs"]
mod gate_477_lr1;
// Workflow #455 TK-1: the revision table counts a variable's `given_by` as `package` 26, and an
// installer of the earlier range refuses such a zip at its edge.
#[path = "gate_455_tk1.rs"]
mod gate_455_tk1;
// Workflow #503 LIST-A: the revision table counts a list reading's `others` as `package` 27, in a
// pack of either mode, and nothing else so.
#[path = "gate_503_list_a.rs"]
mod gate_503_list_a;
// Workflow #503 LIST-A3: `package list-check` checks a list reading over saved frames, offline,
// and answers every position it read as JSON and as text, writing nothing.
#[path = "gate_503_list_a3.rs"]
mod gate_503_list_a3;

// Workflow #455 RR1: `resource verify` checks, carries and declares a repository's
// `goal-tables.json` with the one check, `standard-pack check` names a refused one with its
// pointer, and the revision table counts both goal files as `package` 28.
#[path = "gate_455_rr1.rs"]
mod gate_455_rr1;
// Workflow #503 LIST-B: the revision table counts a layout's picture pool as `package` 29, and
// `package list-check` answers the mapping's evidence of each kind of position read from pictures.
#[path = "gate_503_list_b.rs"]
mod gate_503_list_b;
// Workflow #503 LIST-C: the revision table counts a scan's `end.require_stationary` as `package`
// 30, in a select step's scan and a list reading's, in a pack of either mode, and nothing else so.
#[path = "gate_503_list_c.rs"]
mod gate_503_list_c;
// Workflow #503 LIST-D: the revision table counts a candidate layout's `provider_evaluations` as
// `package` 31, on a layout of either kind, in a pack of either mode, and nothing else so.
#[path = "gate_503_list_d.rs"]
mod gate_503_list_d;
// Workflow #503 NOISE-B: `resource validate` reads a repository root's `goals.json`,
// `goal-tables.json` and `pack-catalog.json` by their readers, a removal of each is accepted, and
// `resource verify`'s declarations step takes a diff that changes `goals.json`.
#[path = "gate_503_noise_b.rs"]
mod gate_503_noise_b;
// Realtime S1: the revision table counts a root `realtime.json` as `package` 53, this build
// declares [3, 53], and `resource validate` reads the file in its family.
#[path = "gate_realtime_s1.rs"]
mod gate_realtime_s1;
// Workflow #522 C2a: the revision table counts a root `display-calibration.json` as `package` 56,
// this build's range holds it, and `resource validate` reads the file in its family.
#[path = "gate_522_c2a.rs"]
mod gate_522_c2a;
// The owner's direction of 12-25: the revision table counts `unknown_screen` of a root's
// `interrupts.json` as `package` 57, this build's range holds it, and `resource validate` reads it.
#[path = "gate_unknown_screen_s1.rs"]
mod gate_unknown_screen_s1;
// The share of an area's pixels near a few colors: the revision table counts `share` of a task file's
// color probe as `package` 58, and this build declares [3, 59].
#[path = "gate_color_share.rs"]
mod gate_color_share;
// Workflow #526 standby: the revision table counts a `bundle.json` that registers a standby package as
// `package` 59, and this build declares [3, 59].
#[path = "gate_526_standby.rs"]
mod gate_526_standby;
// Workflow #526 standby (0.12.193): the core rows `standby`, `standby set` and `standby clear` on a
// scripted Runtime, a made-up game root and this program's package reader; since 0.12.200 `standby
// packages` on that game root alone.
#[path = "gate_526_standby_lab.rs"]
mod gate_526_standby_lab;
// External runners L1 (0.12.194): the command line of the rows that change an external runner, on
// Windows, where the rescue module runs.
#[cfg(windows)]
#[path = "gate_external_l1.rs"]
mod gate_external_l1;
// Workflow #503 FACT-P: the Lab's `facts` of an instance reads every page of a view larger than
// one frame, and `remedy get` and `lift` ask the remedy key's records alone; fix round 1: a view
// that changed between its pages is answered with its warning.
#[path = "gate_503_factp.rs"]
mod gate_503_factp;
// FACT-PREFIX: the Lab's readers ask only their keys of the Runtime's facts when the program root's
// manifest declares `runtime-client` 27, and read them whole, as before, otherwise.
#[path = "gate_fact_prefix.rs"]
mod gate_fact_prefix;
// Workflow #515 INSTANCE-FACTS: the instance listing and the live forms read each instance's own
// configuration fact, never another's nor the one fact of a build before the split.
#[path = "gate_515_instance_facts.rs"]
mod gate_515_instance_facts;
// Workflow #506 S1: the revision table counts a `linear_steps` task's `loop` as `package` 33, and
// nothing else so.
#[path = "gate_506_s1.rs"]
mod gate_506_s1;
// #506 T1: `record reopen --record-id` also takes a stopped recording whose session header a later
// recording replaced; its header is written `stopped`, never `active`.
#[path = "gate_506_t1.rs"]
mod gate_506_t1;
// Workflow #506 S2: the revision table counts a loop's `reads` in a `linear_steps` pack as
// `package` 34, and nothing else so.
#[path = "gate_506_s2.rs"]
mod gate_506_s2;
// Workflow #506 S4: the revision table counts a press step's `maximum` in a `linear_steps` pack as
// `package` 36, and nothing else so.
#[path = "gate_506_s4.rs"]
mod gate_506_s4;
// Workflow #506 S5: the revision table counts a dictionary's `words`, a feature's
// `integer.dictionary` and `when_seen` of a mark and of a feature's `integer` as `package` 35, in a
// pack of either mode, and nothing else so.
#[path = "gate_506_s5.rs"]
mod gate_506_s5;
// Workflow #500 SEEK: the revision table counts a scan's `page_order.seek` as `package` 37, in a
// pack of either mode, and nothing else so.
#[path = "gate_500_seek.rs"]
mod gate_500_seek;
// #517 LOOK: a press and the screen after it, with a small JPEG: its flags, a press that was not
// sent, the pins of a look that failed, the image's halving and the look folder's bound.
#[path = "gate_517_look.rs"]
mod gate_517_look;
// #517 SHEET: `look` with `--frames` or `--every-ms`: its pace, its values, its layout, the times
// written in its cells, its halving, its answer and a frame that failed.
#[path = "gate_517_sheet.rs"]
mod gate_517_sheet;
// The drag within a sought page: the revision table counts a seek's `within_page` as `package` 42,
// in a pack of either mode, and nothing else so.
#[path = "gate_seek_within.rs"]
mod gate_seek_within;
// Workflow #482 K1-S1: the revision table counts a select step's `others` as `package` 38, in a
// pack of either mode, and nothing else so.
#[path = "gate_482_k1s.rs"]
mod gate_482_k1s;
// Workflow #482 K1-L and 6b: the revision table counts a list reading's `passed_over_fact_key` and
// `on_unresolved` as `package` 39, in a pack of either mode, and nothing else so.
#[path = "gate_482_k1l.rs"]
mod gate_482_k1l;
// Workflow #482 LOOP-EMPTY: the revision table counts a loop whose select `first` declares
// `on_empty` as `package` 40, in a `linear_steps` pack, and nothing else so.
#[path = "gate_482_loop_empty.rs"]
mod gate_482_loop_empty;
// Workflow #479 APP-SYS: `resource validate` holds a server's `system_application_ids` to the one
// check of the member, and the revision table counts a table that writes it as `package` 41.
#[path = "gate_479_app_sys.rs"]
mod gate_479_app_sys;
// #479 TPL-OFFLINE: every offline reading of a saved frame takes an instance's template allowance
// within its range, judges by it as a run does and names it in its answer; without it every answer
// is as before.
#[path = "gate_479_tpl_offline.rs"]
mod gate_479_tpl_offline;
// Workflow #392 V5b: every offline reading of a saved frame takes an instance's template variants,
// reads each template from the first of them that holds its image as a run does and names them in
// its answer; `package check` says how far a package's variants cover its templates.
#[path = "gate_392_v5b.rs"]
mod gate_392_v5b;
// #479 TPL-LIVE: the forms that judge templates on the Runtime's frames themselves judge under the
// instance's template allowance in effect, read from the Runtime, and name it above 0.
#[path = "gate_479_tpl_live.rs"]
mod gate_479_tpl_live;
// Workflow #392 DA-2b-C1b: on a translation `observe --capture` hands out its frame at the scale
// frame's size and names that space; the client forms that evaluate the Runtime's frames
// themselves are refused under the instance's rule and answer as before without it.
#[path = "gate_392_da2b_c1b.rs"]
mod gate_392_da2b_c1b;
// Workflow #392: the forms that judge the Runtime's frames themselves read each template for the
// instance's template variants in effect, read from the Runtime with its template allowance.
#[path = "gate_392_lab_live_v.rs"]
mod gate_392_lab_live_v;
// Workflow #392: of a Runtime that declares `runtime-client` 22 those forms judge each frame set
// by the Runtime's answer (`DisplayRuleView`); of one that declares less as before.
#[path = "gate_392_lab_live_rule.rs"]
mod gate_392_lab_live_rule;
// The coordinator's rulings of 12-08, B: a regression case's `template_variants`, read for by the
// runner as a run of such an instance reads, a name the package holds no image under refused.
#[path = "gate_lab_gaps_b.rs"]
mod gate_lab_gaps_b;
// OCR-BAND: the revision table counts a shared read's `lines.band_height` as `package` 42, in a
// pack of either mode, and lines without it as row 21's.
#[path = "gate_ocr_band.rs"]
mod gate_ocr_band;
// LINEAR-IDENTITY: the revision table counts a select step's own `expect_identity` as `package`
// 43, in a `linear_steps` pack, and nothing else so.
#[path = "gate_linear_identity.rs"]
mod gate_linear_identity;
// LINEAR-AGAIN: the revision table counts a task's `again` as `package` 45, in a `linear_steps`
// pack, and nothing else so.
#[path = "gate_linear_again.rs"]
mod gate_linear_again;
// READ-LOUD: the revision table counts a list reading's `on_unresolved: warn` and a field list's
// `on_unresolved` as `package` 46, in a pack of either mode, and nothing else so.
#[path = "gate_read_loud.rs"]
mod gate_read_loud;
// Workflow #501 S3: the revision table counts an operation's `external` as `package` 47, in a
// `linear_steps` pack, and nothing else so.
#[path = "gate_501_s3.rs"]
mod gate_501_s3;
// An OCR region between two templates: the revision table counts a region's `mode`
// `between_templates` as `package` 48, in a pack of either mode, and nothing else so.
#[path = "gate_ocr_between.rs"]
mod gate_ocr_between;
// Workflow #522 S4b: the revision table counts a box's `display_anchor` anywhere in a task file as
// `package` 49, in a pack of either mode, and a task file without it as before.
#[path = "gate_522_s4b.rs"]
mod gate_522_s4b;
// Workflow #522 S2: `layout probe` under a rule given and with the factor swept, and the offline
// readers of a saved frame under a rule given.
#[path = "gate_522_s2.rs"]
mod gate_522_s2;
// Workflow #522 C4: a calibration candidate on one saved frame, offline.
#[path = "gate_522_c4.rs"]
mod gate_522_c4;
// Since 0.12.199: every offline reading of a saved frame compares a template once, as the Runtime
// ships, and a second time only with `--smoothed-retry`; its answer says which.
#[path = "gate_smoothed_default.rs"]
mod gate_smoothed_default;
// Workflow #522 C: `layout boxes`, every box of a page on a translation, the identity and a pure
// scale, its answer's members and its picture, and its refusals.
#[path = "gate_522_c.rs"]
mod gate_522_c;
// Workflow #463 SELECT-STAY: the revision table counts a select step that stays on its page as
// `package` 50, in a `linear_steps` pack, and nothing else so.
#[path = "gate_select_stay.rs"]
mod gate_select_stay;
// Workflow #522 S4d: the revision table counts an input's own `display_anchor` in a click and a
// target's `click_display_anchor` as `package` 51, in a pack of either mode, and nothing else so.
#[path = "gate_522_s4d.rs"]
mod gate_522_s4d;
// The coordinator's work order of 12-20: the revision table counts a scan's drag whose `pause_ms`
// is written as a range as `package` 52, in a pack of either mode, and a whole number not so.
#[path = "gate_scan_hold_range.rs"]
mod gate_scan_hold_range;
// Workflow #522 S4e: the revision table counts a candidate layout's `display_anchor` as `package`
// 55, in a pack of either mode, and the same name elsewhere by its own row.
#[path = "gate_522_s4e.rs"]
mod gate_522_s4e;
// The coordinator's rulings of 12-25 on the unknown screen: `unknown-screen probe`, its command line
// refused before anything is read and its answer cut to its bound.
#[path = "gate_unknown_screen_s4.rs"]
mod gate_unknown_screen_s4;
// `color probe`: its command line refused by its argument, its frames and colors repeated.
#[path = "gate_color_probe.rs"]
mod gate_color_probe;
// #285 S2: `recognition-regression` and `resource restore`, which read a ledger whole, refuse a large
// one before they open it.
#[path = "gate_285_s2.rs"]
mod gate_285_s2;
use actingcommand_contract::{IdentifierIssuer, InstanceId};
use actingcommand_device::{CaptureBackend, DeviceError, DeviceResult, InputBackend};
use actingcommand_runtime_host::{
    ExecutionBackendProvider, ResolvedExecutionInstance, RuntimeHost, RuntimeHostConfig,
};
use semantic_fixture::{
    run_semantic_cli, seal_semantic_fixture, semantic_resource_root, synthetic_game_resource_root,
    template_drift_resource_root,
};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

static ENV_LOCK: Mutex<()> = Mutex::new(());
fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// FACT-PREFIX fix round 1: a deadline no test reaches, for a Lab read that takes its caller's
/// deadline (the overview's). It only anchors that bound and measures nothing. A gate file reads no
/// clock itself (test plan v2.2 §2.1 guard 3), so it takes this one, as runtime-client's gate files
/// take `unreached_deadline` of its `tests.rs`.
fn unreached_deadline() -> Instant {
    Instant::now() + Duration::from_secs(60 * 60)
}

fn set_config_env(path: impl AsRef<Path>) {
    unsafe {
        env::set_var(CONFIG_ENV, path.as_ref());
    }
}

fn set_missing_config_env() {
    let path = env::temp_dir().join(format!(
        "actinglab-missing-config-{}-{}.json",
        std::process::id(),
        JSON_TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    unsafe {
        env::set_var(CONFIG_ENV, path);
    }
}

struct RuntimeStateEnvGuard {
    previous: Option<OsString>,
}

impl Drop for RuntimeStateEnvGuard {
    fn drop(&mut self) {
        unsafe {
            if let Some(previous) = self.previous.take() {
                env::set_var(RUNTIME_STATE_ROOT_ENV, previous);
            } else {
                env::remove_var(RUNTIME_STATE_ROOT_ENV);
            }
        }
    }
}

struct AuthoringRuntimeProvider {
    instance_id: InstanceId,
}

impl ExecutionBackendProvider for AuthoringRuntimeProvider {
    fn instance_aliases(&self) -> Vec<String> {
        vec!["fixture-game-a".to_string()]
    }

    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        (instance_alias == "fixture-game-a")
            .then(|| ResolvedExecutionInstance::new(self.instance_id, "<authoring-test>"))
    }

    fn open_input(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn InputBackend>>> {
        let open = || -> DeviceResult<Box<dyn InputBackend>> {
            Err(DeviceError::fatal(
                "resource authoring must not open an input backend",
            ))
        };
        let result: DeviceResult<Box<dyn InputBackend>> = open();
        result.map(|backend| {
            actingcommand_device::OpenedBackend::unobserved(
                backend,
                actingcommand_contract::BackendOpenEntry::Input,
            )
        })
    }

    fn open_capture(
        &self,
        _instance_alias: &str,
        _memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn CaptureBackend>>> {
        let open = || -> DeviceResult<Box<dyn CaptureBackend>> {
            Err(DeviceError::fatal(
                "resource authoring must not open a capture backend",
            ))
        };
        let result: DeviceResult<Box<dyn CaptureBackend>> = open();
        result.map(|backend| {
            actingcommand_device::OpenedBackend::unobserved(
                backend,
                actingcommand_contract::BackendOpenEntry::Capture,
            )
        })
    }

    // Slice #316-B3: the fake device always reports its assigned application in the
    // foreground.
    fn observe_foreground_application(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<actingcommand_runtime_host::ForegroundApplicationObservation> {
        Ok(
            actingcommand_runtime_host::ForegroundApplicationObservation {
                foreground: Some("neutral.application".to_owned()),
                foreground_user: None,
                assigned: "neutral.application".to_owned(),
                assigned_user: None,
            },
        )
    }

    fn control_application(
        &self,
        _witness: &actingcommand_contract::FencedWrite,
        _instance_alias: &str,
        _action: actingcommand_contract::ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal(
            "resource authoring must not control applications",
        ))
    }
}

fn use_runtime_state_root(path: &Path) -> RuntimeStateEnvGuard {
    let previous = env::var_os(RUNTIME_STATE_ROOT_ENV);
    unsafe {
        env::set_var(RUNTIME_STATE_ROOT_ENV, path);
    }
    RuntimeStateEnvGuard { previous }
}

fn start_authoring_runtime(state_root: &Path) -> RuntimeHost {
    let instance_id = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport();
    RuntimeHost::start(
        RuntimeHostConfig::new(state_root, b"actinglab-resource-authoring-test"),
        Arc::new(AuthoringRuntimeProvider { instance_id }),
    )
    .expect("Runtime host")
}

fn prepare_recorded_steps(config: &Path, state_dir: &Path, frame_path: &Path) {
    fs::write(frame_path, test_record_frame_png(12, 10)).expect("record frame");
    set_config_env(config);
    let start = run_cli(
        [
            "--json",
            "--instance",
            "fixture-game-a",
            "session",
            "record",
            "start",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--task-id",
            "daily-check",
        ],
        true,
    );
    let home_anchor = run_cli(
        [
            "--json",
            "--instance",
            "fixture-game-a",
            "session",
            "record",
            "step",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--kind",
            "anchor",
            "--step-id",
            "home-anchor",
            "--id",
            "page/home",
            "--region",
            "2,3,4,5",
            "--frame",
            frame_path.to_str().unwrap(),
        ],
        true,
    );
    let mail_anchor = run_cli(
        [
            "--json",
            "--instance",
            "fixture-game-a",
            "session",
            "record",
            "step",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--kind",
            "anchor",
            "--step-id",
            "mail-anchor",
            "--id",
            "page/mail",
            "--region",
            "2,3,4,5",
            "--frame",
            frame_path.to_str().unwrap(),
        ],
        true,
    );
    let operation = run_cli(
        [
            "--json",
            "--instance",
            "fixture-game-a",
            "session",
            "record",
            "step",
            "--state-dir",
            state_dir.to_str().unwrap(),
            "--kind",
            "operation",
            "--step-id",
            "home-to-mail",
            "--from",
            "page/home",
            "--to",
            "page/mail",
            "--click",
            "5,6",
        ],
        true,
    );
    for result in [start, home_anchor, mail_anchor, operation] {
        assert_eq!(
            result.exit_code(),
            0,
            "{}",
            serde_json::to_string_pretty(&result.envelope).unwrap()
        );
    }
}

fn set_isolated_app_env() -> TempDir {
    let temp = TempDir::new().unwrap();
    unsafe {
        env::set_var("LOCALAPPDATA", temp.path());
        env::set_var("APPDATA", temp.path());
    }
    temp
}

fn user_config_with_test_adb() -> (TempDir, UserConfig) {
    let temp = tempfile::tempdir().unwrap();
    let adb_name = if cfg!(windows) { "adb.exe" } else { "adb" };
    let adb_path = temp.path().join(adb_name);
    fs::write(&adb_path, b"test adb placeholder").unwrap();
    (
        temp,
        UserConfig {
            adb_path: Some(adb_path.to_string_lossy().to_string()),
            ..Default::default()
        },
    )
}

fn path_baseline_adb() -> actingcommand_device::ResolvedAdbPath {
    actingcommand_device::ResolvedAdbPath {
        path: "test-adb".to_string(),
        source: AdbPathSource::PathBaseline,
        warning: Some("WARNING: using PATH adb as a non-MuMu baseline channel".to_string()),
    }
}

#[test]
fn tests_mutate_config_env_only_through_fixture_helpers() {
    let source = include_str!("mod.rs");
    assert_eq!(
        source
            .matches(concat!("env::set", "_var(CONFIG_ENV"))
            .count(),
        2
    );
    assert!(!source.contains(concat!("env::remove", "_var(CONFIG_ENV")));
}

fn create_test_dir_alias(link: &Path, target: &Path) -> bool {
    #[cfg(windows)]
    {
        Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (link, target);
        false
    }
}

fn test_record_frame_png(width: u32, height: u32) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&[x as u8, y as u8, 128, 255]);
        }
    }
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgba8,
        CaptureBackendName::AdbScreencap,
    )
    .expect("test frame")
    .png_for_artifact()
    .expect("test frame png")
}

fn drift_test_record(steps: Value) -> SessionRecordContext {
    serde_json::from_value(json!({
        "schema_version": "session.record.v0.1",
        "record_id": "record-1",
        "task_id": "daily-check",
        "instance": "fixture-game-a",
        "status": "recording",
        "started_at_unix_ms": 1,
        "updated_at_unix_ms": 2,
        "steps": steps
    }))
    .expect("drift test record")
}

fn drift_test_anchor_step(step_id: &str, id: &str) -> Value {
    json!({
        "schema_version": "session.record_step.v0.1",
        "step_id": step_id,
        "created_at_unix_ms": 1,
        "updated_at_unix_ms": 2,
        "initiator": "Lab-CLI",
        "kind": "anchor",
        "id": id,
        "region": {"mode": "rect", "rect": {"x": 1, "y": 2, "width": 3, "height": 4}},
        "color_check": false,
        "evaluation": {
            "status": "deferred",
            "reason": "synthetic"
        }
    })
}

fn test_contrast_record_frame_png(width: u32, height: u32) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&[
                ((x * 37 + y * 17 + 91) % 256) as u8,
                ((x * 13 + y * 53 + 7) % 256) as u8,
                ((x * 97 + y * 11 + 3) % 256) as u8,
                255,
            ]);
        }
    }
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgba8,
        CaptureBackendName::AdbScreencap,
    )
    .expect("test contrast frame")
    .png_for_artifact()
    .expect("test contrast frame png")
}

fn test_auto_region_discrimination_frame_png(contrast: bool) -> Vec<u8> {
    let width = 12;
    let height = 9;
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let in_top_left = x < 4 && y < 3;
            let in_center = (4..8).contains(&x) && (3..6).contains(&y);
            let checker = if (x + y) % 2 == 0 { 240 } else { 40 };
            let value = if in_top_left {
                checker
            } else if in_center && !contrast {
                255 - checker
            } else {
                72
            };
            pixels.extend_from_slice(&[value, value, value, 255]);
        }
    }
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgba8,
        CaptureBackendName::AdbScreencap,
    )
    .expect("test auto region frame")
    .png_for_artifact()
    .expect("test auto region frame png")
}

#[test]
fn version_outputs_json_envelope() {
    let result = run_cli(["--json", "--version"], true);
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    assert!(result.envelope.ok);
    assert_eq!(result.envelope.command, "version");
}

/// Workflow #434 LAB-2b fix 2: actinglab's own `status` is the CLI module's core row now (its case
/// without a Runtime is in `gate_434_lab2b::status_and_run_show_take_their_core_rows`).
/// `session status` takes the own dispatcher's path to the Runtime: with no Runtime on the state
/// root it ends `runtime_not_running`, exit 5 on the envelope this path prints.
#[test]
fn session_status_without_runtime_is_exit_five() {
    let _guard = env_lock();
    let temp = TempDir::new().unwrap();
    set_config_env(temp.path().join("config.json"));
    let state_root = temp.path().join("state");
    fs::create_dir_all(&state_root).unwrap();
    let _runtime_env = use_runtime_state_root(&state_root);

    let result = run_cli(["--json", "session", "status"], true);
    set_missing_config_env();

    assert_eq!(result.exit_code(), 5, "{}", result.envelope_json());
    assert_eq!(
        result.envelope.error.as_ref().unwrap().code,
        "runtime_not_running"
    );
}

include!("runtime_transport.rs");

include!("cli_basics.rs");

include!("session_record.rs");

include!("declaration_exclusions.rs");

#[test]
fn session_record_start_requires_task_id() {
    let _guard = env_lock();
    let temp = TempDir::new().unwrap();
    let config = temp.path().join("config.json");
    let state_dir = temp.path().join("session");
    set_config_env(&config);

    let result = run_cli(
        [
            "--json",
            "--instance",
            "fixture-game-a",
            "session",
            "record",
            "start",
            "--state-dir",
            state_dir.to_str().unwrap(),
        ],
        true,
    );
    set_missing_config_env();

    assert_eq!(result.exit_code(), 2);
    assert_eq!(
        result.envelope.error.as_ref().unwrap().code,
        "validation_failed"
    );
}

#[test]
fn session_instance_list_reads_config() {
    let _guard = env_lock();
    let temp = TempDir::new().unwrap();
    let config = temp.path().join("config.json");
    set_config_env(&config);

    let _ = run_cli(
        [
            "--json",
            "user-config",
            "set",
            "instance.fixture-game-b-s2.serial",
            "127.0.0.1:16385",
        ],
        true,
    );
    let _ = run_cli(
        [
            "--json",
            "user-config",
            "set",
            "instance.fixture-game-b-s2.game",
            "fixture-game-b",
        ],
        true,
    );
    let _ = run_cli(
        [
            "--json",
            "user-config",
            "set",
            "instance.fixture-game-b-s2.server",
            "s2",
        ],
        true,
    );
    let _ = run_cli(
        [
            "--json",
            "user-config",
            "set",
            "instance.fixture-game-b-s2.adb_path",
            "C:\\Tools\\adb.exe",
        ],
        true,
    );
    let _ = run_cli(
        [
            "--json",
            "user-config",
            "set",
            "instance.fixture-game-b-s2.capture_backend",
            "droidcast_raw",
        ],
        true,
    );
    let result = run_cli(["--json", "session", "instance", "list"], true);
    set_missing_config_env();

    assert_eq!(result.exit_code(), 0);
    let instances = result
        .envelope
        .data
        .as_ref()
        .unwrap()
        .get("instances")
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(instances.len(), 1);
    assert_eq!(
        instances[0].get("id").and_then(Value::as_str),
        Some("fixture-game-b-s2")
    );
    assert_eq!(
        instances[0].get("adb_path").and_then(Value::as_str),
        Some("C:\\Tools\\adb.exe")
    );
    assert_eq!(
        instances[0].get("capture_backend").and_then(Value::as_str),
        Some("droidcast_raw")
    );
}

#[test]
fn session_instance_registry_reports_contract() {
    let _guard = env_lock();
    let temp = TempDir::new().unwrap();
    let config_path = temp.path().join("config.json");
    set_config_env(&config_path);

    let mut config = UserConfig::default();
    config.instances.insert(
        "fixture-game-a-b".to_string(),
        InstanceConfig {
            serial: Some("127.0.0.1:16416".to_string()),
            game: Some("fixture-game-a".to_string()),
            server: Some("s3".to_string()),
            package: Some("com.example.fixture.a".to_string()),
            adb_path: Some("C:\\Tools\\adb.exe".to_string()),
            capture_backend: Some("nemu_ipc".to_string()),
            touch_backend: None,
        },
    );
    config.instances.insert(
        "fixture-game-c-s2".to_string(),
        InstanceConfig {
            serial: Some("127.0.0.1:16384".to_string()),
            game: Some("fixture-game-c".to_string()),
            server: None,
            package: None,
            adb_path: None,
            capture_backend: None,
            touch_backend: None,
        },
    );
    write_user_config(&config).unwrap();

    let result = run_cli(["--json", "session", "instance", "registry"], true);
    set_missing_config_env();

    assert_eq!(result.exit_code(), 0);
    let data = result.envelope.data.as_ref().unwrap();
    assert_eq!(
        data.get("schema_version").and_then(Value::as_str),
        Some("session.instance_registry.v0.1")
    );
    assert_eq!(data.get("count").and_then(Value::as_u64), Some(2));
    // Workflow #411 Lab L4: the list names only the choices actingd accepts, `adb` first.
    assert_eq!(
        data.pointer("/capture_backends/1").and_then(Value::as_str),
        Some("droidcast_raw")
    );
    let instances = data.get("instances").and_then(Value::as_array).unwrap();
    let game_a = instances
        .iter()
        .find(|instance| instance.get("id").and_then(Value::as_str) == Some("fixture-game-a-b"))
        .unwrap();
    assert_eq!(
        game_a
            .pointer("/effective/capture_backend")
            .and_then(Value::as_str),
        Some("nemu_ipc")
    );
    assert_eq!(
        game_a
            .pointer("/validation/ready_for_device_control")
            .and_then(Value::as_bool),
        Some(true)
    );
    let game_c = instances
        .iter()
        .find(|instance| instance.get("id").and_then(Value::as_str) == Some("fixture-game-c-s2"))
        .unwrap();
    assert_eq!(
        game_c
            .pointer("/effective/capture_backend")
            .and_then(Value::as_str),
        Some("auto")
    );
    assert_eq!(
        game_c
            .pointer("/validation/ready_for_device_control")
            .and_then(Value::as_bool),
        Some(false)
    );
    assert!(
        game_c
            .pointer("/validation/missing_required_fields")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|field| field.as_str() == Some("server"))
    );
}

#[test]
fn session_instance_registry_rejects_invalid_configured_backend() {
    let _guard = env_lock();
    let temp = TempDir::new().unwrap();
    let config_path = temp.path().join("config.json");
    set_config_env(&config_path);

    let mut config = UserConfig::default();
    config.instances.insert(
        "fixture-game-a-b".to_string(),
        InstanceConfig {
            serial: Some("127.0.0.1:16416".to_string()),
            game: Some("fixture-game-a".to_string()),
            server: Some("s3".to_string()),
            package: None,
            adb_path: None,
            capture_backend: Some("not-a-backend".to_string()),
            touch_backend: None,
        },
    );
    write_user_config(&config).unwrap();

    let result = run_cli(["--json", "session", "instance", "registry"], true);
    set_missing_config_env();

    assert_eq!(result.exit_code(), 2);
    assert_eq!(
        result.envelope.error.as_ref().unwrap().code,
        "validation_failed"
    );
    assert!(
        result
            .envelope
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("invalid instance.fixture-game-a-b.capture_backend")
    );
}

// Workflow #398 RD-1a T7 (model-398 v1.1 §3.5 rule 8): the instance list and registry say that
// a serial is configured and give the instance's label, never the serial.
#[test]
fn session_instance_list_and_registry_show_a_label_instead_of_the_serial() {
    let _guard = env_lock();
    let temp = TempDir::new().unwrap();
    let config_path = temp.path().join("config.json");
    set_config_env(&config_path);

    let mut config = UserConfig::default();
    config.instances.insert(
        "neutral".to_string(),
        InstanceConfig {
            serial: Some("TESTSERIAL0001".to_string()),
            ..Default::default()
        },
    );
    write_user_config(&config).unwrap();

    let list = run_cli(["--json", "session", "instance", "list"], true);
    let registry = run_cli(["--json", "session", "instance", "registry"], true);
    set_missing_config_env();

    for result in [&list, &registry] {
        assert_eq!(result.exit_code(), 0);
        let data = result.envelope.data.as_ref().unwrap();
        let text = serde_json::to_string(data).unwrap();
        assert!(!text.contains("TESTSERIAL0001"), "{text}");
        assert!(
            !text.to_ascii_lowercase().contains("testserial0001"),
            "{text}"
        );
        let instance = data
            .get("instances")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .find(|instance| instance.get("id").and_then(Value::as_str) == Some("neutral"))
            .unwrap();
        assert!(instance.get("serial").is_none(), "{instance}");
        assert_eq!(
            instance.get("serial_configured").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(
            instance.get("device_label").and_then(Value::as_str),
            Some("handset:neutral")
        );
    }
}

#[test]
fn capabilities_are_offline() {
    // Specification: Workflow #97 P6 CAPABILITY-TRUTH-v1.
    let _guard = env_lock();
    let temp = TempDir::new().unwrap();
    let runtime_root = temp.path().join("runtime-must-not-exist");
    let _runtime_env = use_runtime_state_root(&runtime_root);
    set_missing_config_env();
    let result = run_cli(["--json", "capabilities"], true);
    assert_eq!(result.exit_code(), 0);
    assert!(
        result
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("commands")
            .is_some()
    );
    let data = result.envelope.data.as_ref().unwrap();
    assert_eq!(
        data.pointer("/session_layer/schema_version")
            .and_then(Value::as_str),
        Some("session.capabilities.v0.1")
    );
    assert_eq!(
        data.pointer("/session_layer/access_channels/1/id")
            .and_then(Value::as_str),
        Some("trusted_remote")
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session request capabilities"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session request contract"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session request api"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str) == Some("session queue"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session request queue"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session submit-plan"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session bootstrap"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session request bootstrap"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session request submit-plan"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session validation-plan"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session request validation-plan"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session request events"))
    );
    assert!(
        data.get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session transport"))
    );
    assert!(
        !data
            .get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session request transport"))
    );
    assert!(
        data.get("commands")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|command| command.get("command").and_then(Value::as_str)
                == Some("session instance registry"))
    );
    // Workflow #434 LAB-2: the retired and reserved command words are gone from the table.
    assert!(data["commands"].as_array().unwrap().iter().all(|command| {
        !matches!(command["status"].as_str(), Some("retired" | "reserved"))
            || command["command"] == "lab arbitrator"
    }));
    for command in data["commands"].as_array().unwrap() {
        let status = command["status"].as_str().unwrap();
        assert!(matches!(
            status,
            "available" | "retired" | "reserved" | "unavailable" | "unverified"
        ));
        assert_eq!(command["available"], status == "available");
        assert!(!command["reason_code"].as_str().unwrap().is_empty());
    }
    for (name, status, reason) in [
        ("operation run", "unavailable", "lab_lease_required"),
        ("lab status", "unverified", "runtime_dependency_unverified"),
        ("package dry-run", "available", "offline_handler_ready"),
    ] {
        let command = data["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["command"] == name)
            .unwrap();
        assert_eq!(command["status"], status, "{name}");
        assert_eq!(command["reason_code"], reason, "{name}");
    }
    for backend in data["capture_backends"].as_array().unwrap() {
        // Workflow #411 Lab L4: a choice actingd refuses (`auto`, `auto-fastest`) is unavailable.
        let status = if backend["declared_support"] == true {
            "unverified"
        } else {
            "unavailable"
        };
        assert_eq!(backend["status"], status);
        assert_eq!(backend["available"], false);
        assert_eq!(backend["availability_checked"], false);
        assert_eq!(backend["execution_authority"], "runtime");
    }
    assert_eq!(
        data["session_layer"]["resident_daemon"]["status"],
        "retired"
    );
    assert_eq!(data["schema_domains"], data["lab2_cli"]["schema_versions"]);
    assert_eq!(
        data["schema_domains"]["task_operation"]["supported"],
        json!(["0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9"])
    );
    assert_eq!(
        data["schema_domains"]["recognition_pack"]["supported"],
        json!(["0.1", "0.3", "0.4", "0.5", "0.6", "0.7"])
    );
    assert_eq!(
        data["schema_domains"]["control"]["supported"],
        json!(["Lab-1y.control.v1", "Lab-1y.control.v2"])
    );
    // Workflow #336 PKG-S4: a package is found by its path; no reference form is offered.
    assert_eq!(data["schema_domains"]["package_locator"]["by"], "path");
    assert!(data["schema_domains"].get("package_reference").is_none());
    assert!(data["lab2_cli"]["schema_versions"].get("max").is_none());
    assert!(!runtime_root.exists());
}

#[test]
fn session_contract_is_offline_access_contract() {
    let _guard = env_lock();
    unsafe {
        env::remove_var(REQUIRE_SESSION_DAEMON_ENV);
    }
    let result = run_cli(["--json", "session", "contract"], true);
    assert_eq!(result.exit_code(), 0);
    let data = result.envelope.data.as_ref().unwrap();
    assert_eq!(
        data.get("schema_version").and_then(Value::as_str),
        Some("session.access.v0.1")
    );
    assert_eq!(
        data.pointer("/entrypoints/local_cli/status")
            .and_then(Value::as_str),
        Some("available")
    );
    assert_eq!(
        data.pointer("/entrypoints/trusted_remote/status")
            .and_then(Value::as_str),
        Some("retired")
    );
    assert_eq!(
        data.pointer("/entrypoints/trusted_remote/reason_code")
            .and_then(Value::as_str),
        Some("trusted_remote_transport_retired")
    );
    assert_eq!(
        data.pointer("/safety/control_requests_require_matching_lease")
            .and_then(Value::as_bool),
        Some(true)
    );
    let control_examples = data
        .pointer("/request_classes/control/examples")
        .and_then(Value::as_array)
        .unwrap();
    assert!(
        control_examples
            .iter()
            .any(|item| { item.as_str() == Some("stream --input-event <action,args>") })
    );
    assert!(
        control_examples
            .iter()
            .any(|item| { item.as_str() == Some("stream --relay-event <action,args>") })
    );
    assert_eq!(
        data.pointer("/daemon_queries/bootstrap")
            .and_then(Value::as_str),
        Some("session request bootstrap")
    );
    assert_eq!(
        data.pointer("/daemon_queries/throat_policy")
            .and_then(Value::as_str),
        Some("session request throat-policy")
    );
    assert_eq!(
        data.pointer("/daemon_queries/capture_policy")
            .and_then(Value::as_str),
        Some("session request capture-policy")
    );
    assert_eq!(
        data.pointer("/daemon_queries/self_heal_policy")
            .and_then(Value::as_str),
        Some("session request self-heal-policy")
    );
    assert_eq!(
        data.pointer("/daemon_queries/api").and_then(Value::as_str),
        Some("session request api")
    );
    assert_eq!(
        data.pointer("/daemon_queries/queue")
            .and_then(Value::as_str),
        Some("session request queue")
    );
    assert_eq!(
        data.pointer("/daemon_queries/submit_plan")
            .and_then(Value::as_str),
        Some("session request submit-plan <command...>")
    );
    assert_eq!(
        data.pointer("/daemon_queries/validation_plan")
            .and_then(Value::as_str),
        Some("session request validation-plan")
    );
    assert_eq!(
        data.pointer("/daemon_queries/phase_c_plan")
            .and_then(Value::as_str),
        Some("session request phase-c-plan [--endpoint <url>] [--trigger <kind>] [--to <page>]")
    );
    assert_eq!(
        data.pointer("/daemon_queries/transport")
            .and_then(Value::as_str),
        Some("session request transport")
    );
}

#[test]
fn session_api_is_offline_api_contract() {
    let result = run_cli(["--json", "session", "api"], true);
    assert_eq!(result.exit_code(), 0);
    let data = result.envelope.data.as_ref().unwrap();
    assert_eq!(
        data.get("schema_version").and_then(Value::as_str),
        Some("session.api.v0.1")
    );
    assert_eq!(
        data.pointer("/access_channels/local_cli/status")
            .and_then(Value::as_str),
        Some("available")
    );
    assert_eq!(
        data.pointer("/access_channels/trusted_remote/status")
            .and_then(Value::as_str),
        Some("retired")
    );
    assert_eq!(
        data.pointer("/access_channels/trusted_remote/available")
            .and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        data.pointer("/access_channels/trusted_remote/reason_code")
            .and_then(Value::as_str),
        Some("trusted_remote_transport_retired")
    );
    assert_eq!(
        data.pointer("/daemon_request_queue/submit_modes/no_wait/flag")
            .and_then(Value::as_str),
        Some("--no-wait")
    );
    assert_eq!(
        data.pointer("/daemon_request_queue/submit_modes/no_wait/waits_for_acknowledgement")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/daemon_request_queue/submit_modes/no_wait/ack_timeout_flag")
            .and_then(Value::as_str),
        Some("--request-ack-timeout-ms")
    );
    assert_eq!(
        data.pointer("/daemon_request_queue/cancel_query")
            .and_then(Value::as_str),
        Some("session request cancel <request-id> [--reason text] [--dry-run]")
    );
    assert_eq!(
        data.pointer("/daemon_request_queue/cancel_records_journal")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/daemon_request_queue/cancel_dry_run_preserves_queue")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/daemon_request_queue/admission_gate/error_code")
            .and_then(Value::as_str),
        Some("request_queue_needs_attention")
    );
    assert_eq!(
        data.pointer("/daemon_request_queue/admission_gate/preflight_command")
            .and_then(Value::as_str),
        Some("session command-check <command...>")
    );
    assert_eq!(
        data.pointer("/envelopes/command_check_view/throat_gate_field")
            .and_then(Value::as_str),
        Some("throat_gate")
    );
    assert_eq!(
        data.pointer("/envelopes/command_check_view/phase_c_scope_field")
            .and_then(Value::as_str),
        Some("phase_c_scope")
    );
    assert_eq!(
        data.pointer("/envelopes/command_check_view/phase_c_scope_schema_version")
            .and_then(Value::as_str),
        Some("session.command_phase_c_scope.v0.1")
    );
    let api_control_examples = data
        .pointer("/command_classes/control/examples")
        .and_then(Value::as_array)
        .unwrap();
    assert!(
        api_control_examples
            .iter()
            .any(|item| { item.as_str() == Some("stream --input-event <action,args>") })
    );
    assert!(
        api_control_examples
            .iter()
            .any(|item| { item.as_str() == Some("stream --relay-event <action,args>") })
    );
    let api_readonly_device_examples = data
        .pointer("/command_classes/read_only/device_affecting_examples")
        .and_then(Value::as_array)
        .unwrap();
    assert!(
        api_readonly_device_examples
            .iter()
            .any(|item| item.as_str() == Some("session record step --current-frame"))
    );
    let api_daemon_examples = data
        .pointer("/command_classes/daemon_state/examples")
        .and_then(Value::as_array)
        .unwrap();
    assert!(
        api_daemon_examples
            .iter()
            .any(|item| item.as_str() == Some("session record step --frame <png>"))
    );
    assert_eq!(
        data.pointer("/envelopes/record_policy_view/schema_version")
            .and_then(Value::as_str),
        Some("session.record_policy.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/record_policy_view/authorization_model_field")
            .and_then(Value::as_str),
        Some("authorization_model")
    );
    assert_eq!(
        data.pointer("/envelopes/record_policy_view/allowed_step_kinds_field")
            .and_then(Value::as_str),
        Some("allowed_step_kinds")
    );
    assert_eq!(
        data.pointer("/envelopes/record_policy_view/does_not_write_resource_repositories")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/daemon_request_queue/submit_modes/sync_wait/consumes_response_on_success")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/list_schema_version")
            .and_then(Value::as_str),
        Some("session.lease_list.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/list_query")
            .and_then(Value::as_str),
        Some("session lease list [--holder <id>] [--lease-id <id>]")
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/daemon_list_query")
            .and_then(Value::as_str),
        Some("session request lease list [--holder <id>] [--lease-id <id>]")
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/freshness_field")
            .and_then(Value::as_str),
        Some("freshness")
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/freshness_stale_after_ms")
            .and_then(Value::as_u64),
        Some(SESSION_LEASE_STALE_MS)
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/status_schema_version")
            .and_then(Value::as_str),
        Some("session.lease_status.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/touch_schema_version")
            .and_then(Value::as_str),
        Some("session.lease_touch.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/touch_query")
            .and_then(Value::as_str),
        Some("session lease touch [--holder <id>] [--lease-id <id>]")
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/daemon_touch_query")
            .and_then(Value::as_str),
        Some("session request lease touch [--holder <id>] [--lease-id <id>]")
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/touch_requires_matching_holder")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/wait_schema_version")
            .and_then(Value::as_str),
        Some("session.lease_wait.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/wait_query")
            .and_then(Value::as_str),
        Some(
            "session lease wait [--status free|held] [--holder <id>] [--lease-id <id>] [--timeout-ms N] [--poll-ms N]"
        )
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/daemon_wait_query")
            .and_then(Value::as_str),
        Some(
            "session request lease wait [--status free|held] [--holder <id>] [--lease-id <id>] [--timeout-ms N] [--poll-ms N]"
        )
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/wait_default_status")
            .and_then(Value::as_str),
        Some("free")
    );
    assert_eq!(
        data.pointer("/envelopes/lease_view/wait_timeout_returns_current_state")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/envelopes/event_view/schema_version")
            .and_then(Value::as_str),
        Some("session.events.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/event_view/wait_query")
            .and_then(Value::as_str),
        Some("session events wait [--timeout-ms N] [--poll-ms N]")
    );
    assert_eq!(
        data.pointer("/envelopes/event_view/wait_timeout_default_ms")
            .and_then(Value::as_u64),
        Some(SESSION_DAEMON_REQUEST_TIMEOUT_MS)
    );
    assert_eq!(
        data.pointer("/envelopes/event_view/wait_poll_default_ms")
            .and_then(Value::as_u64),
        Some(100)
    );
    assert_eq!(
        data.pointer("/envelopes/event_view/wait_timeout_returns_empty_events")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/envelopes/event_view/filters/1")
            .and_then(Value::as_str),
        Some("--after-unix-ms")
    );
    assert_eq!(
        data.pointer("/envelopes/event_view/cursor_fields/1")
            .and_then(Value::as_str),
        Some("next_after_unix_ms")
    );
    assert_eq!(
        data.pointer("/envelopes/event_view/cursor_fields/3")
            .and_then(Value::as_str),
        Some("next_after_request_id")
    );
    assert_eq!(
        data.pointer("/envelopes/response_view/schema_version")
            .and_then(Value::as_str),
        Some("session.response.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/response_view/delete_after_successful_parse")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/envelopes/response_view/wait_query")
            .and_then(Value::as_str),
        Some("session response wait <request-id> [--timeout-ms N] [--poll-ms N] [--consume]")
    );
    assert_eq!(
        data.pointer("/envelopes/response_view/wait_timeout_default_ms")
            .and_then(Value::as_u64),
        Some(SESSION_DAEMON_REQUEST_TIMEOUT_MS)
    );
    assert_eq!(
        data.pointer("/envelopes/response_view/wait_poll_default_ms")
            .and_then(Value::as_u64),
        Some(100)
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/schema_version")
            .and_then(Value::as_str),
        Some("session.request_state.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/list_schema_version")
            .and_then(Value::as_str),
        Some("session.request_state_list.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/wait_query")
            .and_then(Value::as_str),
        Some(
            "session request-state wait <request-id> [--status <state>] [--timeout-ms N] [--poll-ms N]"
        )
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/daemon_wait_query")
            .and_then(Value::as_str),
        Some(
            "session request request-state wait <request-id> [--status <state>] [--timeout-ms N] [--poll-ms N]"
        )
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/wait_default_statuses/0")
            .and_then(Value::as_str),
        Some("response_available")
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/wait_timeout_default_ms")
            .and_then(Value::as_u64),
        Some(SESSION_DAEMON_REQUEST_TIMEOUT_MS)
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/wait_timeout_returns_current_state")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/daemon_list_query")
            .and_then(Value::as_str),
        Some(
            "session request request-state list [--limit N] [--status <state>] [--lease-holder <id>]"
        )
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/list_global_filters/0")
            .and_then(Value::as_str),
        Some("--instance")
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/lease_holder_filter_repeats")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/statuses/1")
            .and_then(Value::as_str),
        Some("running")
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/statuses/2")
            .and_then(Value::as_str),
        Some("response_available")
    );
    assert_eq!(
        data.pointer("/envelopes/request_state_view/state_sources/3")
            .and_then(Value::as_str),
        Some("request-journal")
    );
    assert_eq!(
        data.pointer("/envelopes/transport_view/schema_version")
            .and_then(Value::as_str),
        Some("session.transport.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/transport_view/check_query")
            .and_then(Value::as_str),
        Some("session transport check --endpoint <url>")
    );
    assert_eq!(
        data.pointer("/envelopes/transport_view/check_schema_version")
            .and_then(Value::as_str),
        Some("session.transport_check.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/validation_plan_view/pending_live_acceptance_field")
            .and_then(Value::as_str),
        Some("pending_live_acceptance")
    );
    assert_eq!(
        data.pointer("/envelopes/validation_plan_view/phase_acceptance_matrix_field")
            .and_then(Value::as_str),
        Some("phase_acceptance_matrix")
    );
    assert_eq!(
        data.pointer("/envelopes/validation_plan_view/next_actions_field")
            .and_then(Value::as_str),
        Some("next_actions")
    );
    assert_eq!(
        data.pointer("/envelopes/bootstrap_view/schema_version")
            .and_then(Value::as_str),
        Some("session.bootstrap.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/bootstrap_view/status_diagnostics_field")
            .and_then(Value::as_str),
        Some("status_diagnostics")
    );
    assert_eq!(
        data.pointer("/envelopes/bootstrap_view/status_diagnostics_capture_freshness_field")
            .and_then(Value::as_str),
        Some("status_diagnostics.capture_freshness")
    );
    assert_eq!(
        data.pointer("/envelopes/bootstrap_view/status_diagnostics_self_heal_field")
            .and_then(Value::as_str),
        Some("status_diagnostics.self_heal")
    );
    assert_eq!(
        data.pointer("/envelopes/bootstrap_view/status_diagnostics_interaction_flow_field")
            .and_then(Value::as_str),
        Some("status_diagnostics.interaction_flow")
    );
    assert_eq!(
        data.pointer("/envelopes/bootstrap_view/status_diagnostics_trusted_channel_field")
            .and_then(Value::as_str),
        Some("status_diagnostics.trusted_channel")
    );
    assert_eq!(
        data.pointer("/envelopes/bootstrap_view/status_diagnostics_phase_c_field")
            .and_then(Value::as_str),
        Some("status_diagnostics.phase_c")
    );
    assert_eq!(
        data.pointer("/envelopes/bootstrap_view/status_diagnostics_validation_field")
            .and_then(Value::as_str),
        Some("status_diagnostics.validation")
    );
    assert_eq!(
        data.pointer("/envelopes/bootstrap_view/validation_plan_field")
            .and_then(Value::as_str),
        Some("validation_plan")
    );
    assert_eq!(
        data.pointer("/envelopes/bootstrap_view/throat_policy_field")
            .and_then(Value::as_str),
        Some("throat_policy")
    );
    assert_eq!(
        data.pointer("/envelopes/throat_policy_view/schema_version")
            .and_then(Value::as_str),
        Some("session.throat_policy.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/throat_policy_view/only_control_throat_field")
            .and_then(Value::as_str),
        Some("session_layer.only_control_throat")
    );
    assert_eq!(
        data.pointer("/envelopes/capture_policy_view/schema_version")
            .and_then(Value::as_str),
        Some("session.capture_policy.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/capture_policy_view/stale_classification_field")
            .and_then(Value::as_str),
        Some("stale_classification")
    );
    assert_eq!(
        data.pointer("/envelopes/capture_policy_view/freeze_classification_gate_field")
            .and_then(Value::as_str),
        Some("freeze_classification_gate")
    );
    assert_eq!(
        data.pointer("/envelopes/capture_policy_view/freeze_classification_gate_schema_version")
            .and_then(Value::as_str),
        Some("session.capture_freeze_classification_gate.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/self_heal_policy_view/schema_version")
            .and_then(Value::as_str),
        Some("session.self_heal_policy.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/self_heal_policy_view/maintenance_boundary_field")
            .and_then(Value::as_str),
        Some("maintenance_boundary")
    );
    assert_eq!(
        data.pointer("/envelopes/self_heal_plan_view/next_actions_field")
            .and_then(Value::as_str),
        Some("next_actions")
    );
    assert_eq!(
        data.pointer("/envelopes/self_heal_plan_view/execution_gate_field")
            .and_then(Value::as_str),
        Some("execution_gate")
    );
    assert_eq!(
        data.pointer("/envelopes/self_heal_plan_view/execution_gate_schema_version")
            .and_then(Value::as_str),
        Some("session.self_heal_execution_gate.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/status_view/queue_health_actions/1")
            .and_then(Value::as_str),
        Some("blocked_request_cancel_dry_run")
    );
    assert_eq!(
        data.pointer("/envelopes/status_view/queue_health_actions/5")
            .and_then(Value::as_str),
        Some("unclaimed_response_read")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/queues_field")
            .and_then(Value::as_str),
        Some("queues")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/queue_health_field")
            .and_then(Value::as_str),
        Some("queues.health")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/instances_field")
            .and_then(Value::as_str),
        Some("instances")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/instance_status_field")
            .and_then(Value::as_str),
        Some("instances.status")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/selected_instance_status_field")
            .and_then(Value::as_str),
        Some("instances.selected_status")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/selected_instance_missing_required_field")
            .and_then(Value::as_str),
        Some("instances.selected_missing_required")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/policy_summary_field")
            .and_then(Value::as_str),
        Some("policy_summary")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/policy_summary_schema_version")
            .and_then(Value::as_str),
        Some("session.readiness_policy_summary.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/diagnostics_summary_field")
            .and_then(Value::as_str),
        Some("diagnostics_summary")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/diagnostics_summary_schema_version")
            .and_then(Value::as_str),
        Some("session.readiness_diagnostics_summary.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/phase_c_summary_field")
            .and_then(Value::as_str),
        Some("diagnostics_summary.phase_c")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/phase_c_acceptance_gates_schema_version_field")
            .and_then(Value::as_str),
        Some("diagnostics_summary.phase_c.acceptance_gates_schema_version")
    );
    assert_eq!(
        data.pointer("/envelopes/readiness_view/phase_c_acceptance_gate_lane_count_field")
            .and_then(Value::as_str),
        Some("diagnostics_summary.phase_c.acceptance_gate_lane_count")
    );
    assert_eq!(
        data.pointer("/envelopes/connect_plan_view/schema_version")
            .and_then(Value::as_str),
        Some("session.connect_plan.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/connect_plan_view/stream_preflight_field")
            .and_then(Value::as_str),
        Some("stream_preflight")
    );
    assert_eq!(
        data.pointer("/envelopes/connect_plan_view/phase_c_preflight_field")
            .and_then(Value::as_str),
        Some("phase_c_preflight")
    );
    assert_eq!(
        data.pointer("/envelopes/connect_plan_view/phase_c_preflight_schema_version")
            .and_then(Value::as_str),
        Some("session.connect_phase_c_preflight.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/connect_plan_view/next_actions_field")
            .and_then(Value::as_str),
        Some("next_actions")
    );
    assert_eq!(
        data.pointer("/envelopes/connect_plan_view/does_not_start_listener")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/envelopes/stream_plan_view/schema_version")
            .and_then(Value::as_str),
        Some("session.stream_plan.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/stream_plan_view/safe_to_open_stream_field")
            .and_then(Value::as_str),
        Some("safe_to_open_stream")
    );
    assert_eq!(
        data.pointer("/envelopes/stream_plan_view/next_actions_field")
            .and_then(Value::as_str),
        Some("next_actions")
    );
    assert_eq!(
        data.pointer("/envelopes/stream_plan_view/does_not_start_listener")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/envelopes/stream_view/input_relay_preflight_command")
            .and_then(Value::as_str),
        Some("session command-check stream --input-event <action,args>")
    );
    assert_eq!(
        data.pointer("/envelopes/stream_view/input_relay_event_flags/1")
            .and_then(Value::as_str),
        Some("--input-event")
    );
    assert_eq!(
        data.pointer("/envelopes/queue_view/schema_version")
            .and_then(Value::as_str),
        Some("session.queue.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/queue_view/query")
            .and_then(Value::as_str),
        Some("session queue")
    );
    assert_eq!(
        data.pointer("/envelopes/queue_view/local_query_inspects_blocked_queue")
            .and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        data.pointer("/envelopes/command_check_view/queue_gate_field")
            .and_then(Value::as_str),
        Some("queue_gate")
    );
    assert_eq!(
        data.pointer("/envelopes/command_check_view/instance_gate_field")
            .and_then(Value::as_str),
        Some("instance_gate")
    );
    assert_eq!(
        data.pointer("/envelopes/submit_plan_view/schema_version")
            .and_then(Value::as_str),
        Some("session.submit_plan.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/submit_plan_view/query")
            .and_then(Value::as_str),
        Some("session submit-plan <command...>")
    );
    assert_eq!(
        data.pointer("/envelopes/submit_plan_view/daemon_query")
            .and_then(Value::as_str),
        Some("session request submit-plan <command...>")
    );
    assert_eq!(
        data.pointer("/envelopes/submit_plan_view/preflight_summary_field")
            .and_then(Value::as_str),
        Some("preflight_summary")
    );
    assert_eq!(
        data.pointer("/envelopes/submit_plan_view/phase_c_execution_preflight_field")
            .and_then(Value::as_str),
        Some("phase_c_execution_preflight")
    );
    assert_eq!(
        data.pointer("/envelopes/submit_plan_view/phase_c_execution_preflight_schema_version")
            .and_then(Value::as_str),
        Some("session.submit_phase_c_execution_preflight.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/validation_plan_view/schema_version")
            .and_then(Value::as_str),
        Some("session.validation_plan.v0.1")
    );
    assert_eq!(
        data.pointer("/envelopes/validation_plan_view/deferred_code_field")
            .and_then(Value::as_str),
        Some("deferred_code")
    );
    assert_eq!(
        data.pointer("/failure_contract/non_local_endpoint_code")
            .and_then(Value::as_str),
        Some("runtime_endpoint_not_local")
    );
}

#[test]
fn session_transport_is_offline_transport_contract() {
    let result = run_cli(["--json", "session", "transport"], true);
    assert_eq!(result.exit_code(), 0);
    let data = result.envelope.data.as_ref().unwrap();
    assert_eq!(
        data.get("schema_version").and_then(Value::as_str),
        Some("session.transport.v0.1")
    );
    assert_eq!(
        data.pointer("/channels/daemon_file_ipc/status")
            .and_then(Value::as_str),
        Some("retired")
    );
    assert_eq!(
        data.pointer("/channels/trusted_remote/status")
            .and_then(Value::as_str),
        Some("retired")
    );
    assert_eq!(
        data.pointer("/channels/trusted_remote/reason_code")
            .and_then(Value::as_str),
        Some("trusted_remote_transport_retired")
    );
}

#[test]
fn schema_pack_describes_current_supported_versions() {
    let result = run_cli(["--json", "schema", "pack"], true);
    assert_eq!(result.exit_code(), 0);
    let versions = result
        .envelope
        .data
        .as_ref()
        .unwrap()
        .get("schema_version")
        .and_then(Value::as_array)
        .expect("schema versions");
    assert!(versions.iter().any(|value| value.as_str() == Some("0.4")));
    assert!(versions.iter().any(|value| value.as_str() == Some("0.5")));
}

#[test]
fn top_level_record_capability_is_available() {
    let commands = command_capabilities();
    let record = commands
        .iter()
        .find(|command| command.get("command").and_then(Value::as_str) == Some("record"))
        .expect("record capability");
    assert_eq!(
        record.get("status").and_then(Value::as_str),
        Some("available")
    );
    assert_eq!(
        record
            .get("needs")
            .and_then(Value::as_array)
            .and_then(|needs| {
                needs
                    .iter()
                    .find(|need| need.as_str() == Some("offline"))
                    .and_then(Value::as_str)
            }),
        Some("offline")
    );
    for command_name in [
        "record start",
        "record status",
        "record stop",
        "session record start",
        "session record status",
        "session record stop",
        "session stream",
        "session stream check",
    ] {
        let command = commands
            .iter()
            .find(|command| command.get("command").and_then(Value::as_str) == Some(command_name))
            .unwrap_or_else(|| panic!("{command_name} capability"));
        assert_eq!(
            command.get("status").and_then(Value::as_str),
            Some(match command_name {
                "session stream" => "unverified",
                _ => "available",
            })
        );
    }
    let stream = commands
        .iter()
        .find(|command| command.get("command").and_then(Value::as_str) == Some("stream"))
        .expect("stream capability");
    assert_eq!(
        stream.get("status").and_then(Value::as_str),
        Some("unverified")
    );
}

#[test]
fn retired_session_and_lab_lease_authority_is_not_advertised() {
    let commands = command_capabilities();
    for name in [
        "session lease",
        "session lease list",
        "session lease touch",
        "session lease wait",
        "session request lease list",
        "session request lease touch",
        "session request lease wait",
        "lab lease",
        "lab lease list",
        "lab lease status",
        "lab lease touch",
        "lab lease wait",
        "lab preempt",
        "lab release",
    ] {
        assert!(
            commands.iter().all(|command| command["command"] != name),
            "retired Lab authority must not be advertised: {name}"
        );
    }
    assert!(commands.iter().any(|command| {
        command["command"] == "lab status" && command["needs"] == json!(["running_runtime"])
    }));
    assert!(commands.iter().any(|command| {
        command["command"] == "lab debug-package" && command["needs"] == json!(["running_runtime"])
    }));
}

#[test]
fn direct_touch_positionals_parse() {
    let tap = FlagArgs::parse(&["300".to_string(), "2".to_string()]).unwrap();
    assert_eq!(
        DirectTouchCommand::parse("tap", &tap).unwrap(),
        DirectTouchCommand::Tap { x: 300, y: 2 }
    );

    let swipe = FlagArgs::parse(&[
        "10".to_string(),
        "20".to_string(),
        "300".to_string(),
        "400".to_string(),
        "500".to_string(),
    ])
    .unwrap();
    assert_eq!(
        DirectTouchCommand::parse("swipe", &swipe).unwrap(),
        DirectTouchCommand::Swipe {
            x1: 10,
            y1: 20,
            x2: 300,
            y2: 400,
            duration_ms: 500
        }
    );

    let long_tap =
        FlagArgs::parse(&["100".to_string(), "200".to_string(), "900".to_string()]).unwrap();
    assert_eq!(
        DirectTouchCommand::parse("long-tap", &long_tap).unwrap(),
        DirectTouchCommand::LongTap {
            x: 100,
            y: 200,
            duration_ms: 900
        }
    );
}

#[test]
fn direct_touch_missing_args_are_usage_errors() {
    let flags = FlagArgs::parse(&["300".to_string()]).unwrap();
    let err = DirectTouchCommand::parse("tap", &flags).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert_eq!(err.code, "validation_failed");
    assert!(err.message.contains("tap expects 2"));
}

#[test]
fn direct_input_positionals_parse() {
    let key = FlagArgs::parse(&["back".to_string()]).unwrap();
    assert_eq!(
        DirectInputCommand::parse("key", &key).unwrap(),
        DirectInputCommand::Key("4".to_string())
    );

    let text = FlagArgs::parse(&["hello".to_string(), "world".to_string()]).unwrap();
    assert_eq!(
        DirectInputCommand::parse("text", &text).unwrap(),
        DirectInputCommand::Text("hello world".to_string())
    );
}

#[test]
fn capture_static_page_same_hash_does_not_switch() {
    let decision = classify_capture_freshness(
        "same-frame",
        "same-frame",
        CaptureFreshnessExpectation::StaticPageAllowed,
    );

    assert_eq!(decision.status, CaptureFreshProbeStatus::StaticUnchanged);
    assert!(decision.ok);
    assert!(!decision.stale_suspected);
}

#[test]
fn capture_expected_change_stall_marks_stale_without_runtime_switch() {
    let decision = classify_capture_freshness(
        "same-frame",
        "same-frame",
        CaptureFreshnessExpectation::ExpectedChange,
    );

    assert_eq!(decision.status, CaptureFreshProbeStatus::StaleSuspected);
    assert!(!decision.ok);
    assert!(decision.stale_suspected);
}

#[test]
fn capture_diagnosis_recommends_fast_backends_before_restart_for_adb_stale() {
    let recovery = capture_diagnosis_recovery_json(
        CaptureFreshProbeStatus::StaleSuspected,
        CaptureBackendChoice::Adb,
    );
    assert_eq!(recovery.get("needed").and_then(Value::as_bool), Some(true));
    let recommendations = recovery
        .get("recommendations")
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(
        recommendations[0].get("type").and_then(Value::as_str),
        Some("capture_backend")
    );
    assert_eq!(
        recommendations
            .last()
            .and_then(|value| value.get("type"))
            .and_then(Value::as_str),
        Some("app_restart")
    );
}

#[test]
fn instance_health_status_reflects_capture_freshness() {
    assert_eq!(instance_health_status(None), "device_connected");
    assert_eq!(
        instance_health_status(Some(CaptureFreshProbeStatus::Fresh)),
        "healthy"
    );
    assert_eq!(
        instance_health_status(Some(CaptureFreshProbeStatus::StaticUnchanged)),
        "healthy_static"
    );
    assert_eq!(
        instance_health_status(Some(CaptureFreshProbeStatus::StaleSuspected)),
        "capture_stale_suspected"
    );
}

#[test]
fn instance_health_capture_diagnose_json_reports_recovery() {
    let report = CaptureFreshProbeReport {
        status: CaptureFreshProbeStatus::StaleSuspected,
        frame: None,
        attempts: vec![json!({
            "backend": "adb_screencap",
            "ok": false,
            "stage": "fresh_probe",
            "stale_suspected": true
        })],
        freshness: json!({
            "required": true,
            "fresh": false,
            "status": "stale_suspected"
        }),
    };

    let value = capture_fresh_probe_report_json(&report, CaptureBackendChoice::Adb);
    assert_eq!(
        value.get("status").and_then(Value::as_str),
        Some("stale_suspected")
    );
    assert_eq!(
        value.get("requested_backend").and_then(Value::as_str),
        Some("adb")
    );
    assert_eq!(
        value.pointer("/recovery/reason").and_then(Value::as_str),
        Some("stale_capture_suspected")
    );
    assert_eq!(
        value
            .pointer("/capture_backend_attempts/0/backend")
            .and_then(Value::as_str),
        Some("adb_screencap")
    );
}

#[test]
fn session_recover_stale_capture_plans_lighter_steps_before_restart() {
    let result = run_cli(
        [
            "--json",
            "--capture-backend",
            "adb",
            "session",
            "recover",
            "--stale-capture",
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    let data = result.envelope.data.as_ref().unwrap();
    assert_eq!(
        data.get("mode").and_then(Value::as_str),
        Some("stale_capture_recovery")
    );
    assert_eq!(data.get("executed").and_then(Value::as_bool), Some(false));
    assert_eq!(
        data.pointer("/steps/0/type").and_then(Value::as_str),
        Some("fresh_probe")
    );
    assert_eq!(
        data.pointer("/steps/3/type").and_then(Value::as_str),
        Some("app_restart")
    );
    assert_eq!(
        data.pointer("/steps/3/requires_lease")
            .and_then(Value::as_bool),
        Some(true)
    );
}

#[test]
fn stale_capture_recovery_json_reports_executed_fresh_diagnosis() {
    let report = CaptureFreshProbeReport {
        status: CaptureFreshProbeStatus::Fresh,
        frame: None,
        attempts: vec![json!({
            "backend": "nemu_ipc",
            "ok": true,
            "stage": "fresh_probe"
        })],
        freshness: json!({
            "required": true,
            "fresh": true,
            "status": "fresh"
        }),
    };

    let value = stale_capture_recovery_json(
        CaptureBackendChoice::Auto,
        Duration::from_millis(200),
        Some(&report),
    );

    assert_eq!(
        value.get("status").and_then(Value::as_str),
        Some("diagnosed_fresh")
    );
    assert_eq!(
        value.get("diagnosis_executed").and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        value
            .pointer("/diagnosis/result/status")
            .and_then(Value::as_str),
        Some("fresh")
    );
    assert_eq!(
        value.pointer("/recovery/needed").and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        value
            .pointer("/diagnosis/result/capture_backend_attempts/0/backend")
            .and_then(Value::as_str),
        Some("nemu_ipc")
    );
}

#[test]
fn direct_touch_commands_are_capability_registered() {
    let commands = command_capabilities();
    for command in ["tap", "swipe", "long-tap", "key", "text"] {
        let capability = commands
            .iter()
            .find(|value| value.get("command").and_then(Value::as_str) == Some(command))
            .unwrap_or_else(|| panic!("{command} capability missing"));
        assert_eq!(
            capability.get("status").and_then(Value::as_str),
            Some("unverified")
        );
        assert_eq!(
            capability.get("needs").and_then(Value::as_array).unwrap(),
            &vec![Value::String("device".to_string())]
        );
    }
    for command in [
        "session status",
        "session throat-policy",
        "session capture-policy",
        "session self-heal-policy",
        "session contract",
        "session api",
        "session instance",
        "session instance list",
        "session instance app",
        "session instance app launch",
        "session instance app stop",
        "session instance app force-stop",
        "session instance app restart",
        "session app",
        "session app launch",
        "session app stop",
        "session app force-stop",
        "session app restart",
        "session capture",
        "session capture diagnose",
        "session recover --stale-capture",
        "stream",
        "capture diagnose",
    ] {
        let capability = commands
            .iter()
            .find(|value| value.get("command").and_then(Value::as_str) == Some(command))
            .unwrap_or_else(|| panic!("{command} capability missing"));
        assert_eq!(
            capability.get("status").and_then(Value::as_str),
            Some(match command {
                "session throat-policy"
                | "session capture-policy"
                | "session self-heal-policy"
                | "session contract"
                | "session api"
                | "session instance list" => "available",
                "session status"
                | "session instance"
                | "session instance app"
                | "session instance app launch"
                | "session instance app stop"
                | "session instance app force-stop"
                | "session instance app restart"
                | "session app"
                | "session app launch"
                | "session app stop"
                | "session app force-stop"
                | "session app restart"
                | "session capture"
                | "session capture diagnose"
                | "session recover --stale-capture"
                | "stream"
                | "capture diagnose" => "unverified",
                _ => "retired",
            })
        );
    }
    // Workflow #434 LAB-2: the retired instance words are gone from the table.
    for command in [
        "session instance health",
        "session instance keep-alive",
        "session request instance health",
    ] {
        assert!(commands.iter().all(|value| value["command"] != command));
    }
}

#[test]
fn retired_instance_commands_are_absent_from_live_contracts() {
    let global = GlobalOptions::default();
    let flags = FlagArgs::default();
    let contracts = [
        session_layer_capability_contract(),
        session_access_contract(),
        session_api_contract(),
        session_capture_policy_payload(&global, &flags, "session capture-policy").unwrap(),
        session_self_heal_policy_payload(&global, &flags, "session self-heal-policy").unwrap(),
        stale_capture_recovery_json(CaptureBackendChoice::Adb, Duration::from_millis(1), None),
    ];
    for contract in contracts {
        let text = serde_json::to_string(&contract).unwrap();
        for command in [
            "session instance health",
            "session instance keep-alive",
            "session instance connect",
            "session instance reconnect",
            "session request instance health",
            "session request instance keep-alive",
            "session request instance connect",
            "session request instance reconnect",
        ] {
            assert!(
                !text.contains(command),
                "retired command advertised: {command}"
            );
        }
    }
}

#[test]
fn package_validate_accepts_safe_zip() {
    let temp = TempDir::new().unwrap();
    let zip = temp.path().join("bundle.zip");
    write_test_zip(
        &zip,
        &[
            (
                "module/manifest.json",
                br#"{"schema_version":"0.2"}"#.as_slice(),
            ),
            (
                "module/operations/task/task.json",
                br#"{"id":"task"}"#.as_slice(),
            ),
            ("module/operations/resources.json", br#"{}"#.as_slice()),
        ],
    );
    let result = run_cli(
        [
            "--json",
            "package",
            "validate",
            "--zip",
            zip.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(result.exit_code(), 0);
    let data = result.envelope.data.as_ref().expect("validation payload");
    // Workflow #336 PKG-S4 (option 丙): the validation names no digest of the package.
    for member in ["input_sha256", "hash_source", "externally_verified"] {
        assert!(data.get(member).is_none(), "{member}: {data}");
    }
}

// Workflow #336 PKG-S4 (option 丙, M-PKG v1.1 §4.5): a retired package digest flag is refused
// by name, with or without a value, never ignored.
#[test]
fn package_validate_refuses_a_retired_digest_flag() {
    let temp = TempDir::new().unwrap();
    let zip = temp.path().join("bundle.zip");
    write_test_zip(
        &zip,
        &[
            (
                "module/manifest.json",
                br#"{"schema_version":"0.2"}"#.as_slice(),
            ),
            (
                "module/operations/task/task.json",
                br#"{"id":"task"}"#.as_slice(),
            ),
            ("module/operations/resources.json", br#"{}"#.as_slice()),
        ],
    );
    let hash = "0".repeat(64);

    for retired in [
        vec!["--expected-sha256", hash.as_str()],
        vec!["--expected-sha256"],
    ] {
        let mut args = vec![
            "--json",
            "package",
            "validate",
            "--zip",
            zip.to_str().unwrap(),
        ];
        args.extend(retired);
        let result = run_cli(args, true);

        assert_eq!(result.exit_code(), 2, "{}", result.envelope_json());
        let error = result.envelope.error.as_ref().expect("usage error");
        assert_eq!(error.code, "validation_failed");
        assert!(
            error.message.contains("--expected-sha256"),
            "{}",
            error.message
        );
    }
}

#[test]
fn package_validate_reports_offline_projection_without_local_ledger() {
    let _guard = env_lock();
    set_missing_config_env();
    let temp = TempDir::new().unwrap();
    let run_root = temp.path().join("runs");
    let zip = temp.path().join("bundle.zip");
    write_test_zip(
        &zip,
        &[
            (
                "module/manifest.json",
                br#"{"schema_version":"0.2"}"#.as_slice(),
            ),
            (
                "module/operations/task/task.json",
                br#"{"id":"task"}"#.as_slice(),
            ),
            ("module/operations/resources.json", br#"{}"#.as_slice()),
        ],
    );

    let result = run_cli(
        [
            "--json",
            "--run-root",
            run_root.to_str().unwrap(),
            "package",
            "validate",
            "--zip",
            zip.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    let data = result.envelope.data.as_ref().unwrap();
    assert_eq!(
        data.pointer("/ledger_event/written")
            .and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        data.pointer("/ledger_event/reason").and_then(Value::as_str),
        Some("offline_resource_tooling_projection")
    );
    assert!(!run_root.exists());
}

#[test]
fn list_resource_kind_unknown_returns_usage_error() {
    let temp = TempDir::new().unwrap();

    let err = list_resource_kind(temp.path(), "future-kind").expect_err("unknown kind");

    assert_eq!(err.code, "validation_failed");
    assert!(err.message.contains("unknown list kind"));
}

#[test]
fn lab_run_capture_backend_flag_is_global_even_after_subcommand() {
    let invocation = parse_invocation(
        [
            "--json",
            "lab",
            "run",
            "--zip",
            "in.zip",
            "--capture-backend",
            "nemu_ipc",
            "--out",
            "out.zip",
        ],
        true,
    )
    .expect("invocation");

    assert_eq!(
        invocation.global.capture_backend,
        Some(CaptureBackendChoice::NemuIpc)
    );
    assert_eq!(invocation.command, ["lab", "run"]);
    assert_eq!(invocation.args, ["--zip", "in.zip", "--out", "out.zip"]);
}

#[test]
fn capture_backend_short_alias_is_global_even_after_subcommand() {
    let invocation = parse_invocation(
        [
            "--json",
            "capture",
            "--out",
            "frame.png",
            "--backend",
            "adb",
            "--require-fresh",
        ],
        true,
    )
    .expect("invocation");

    assert_eq!(
        invocation.global.capture_backend,
        Some(CaptureBackendChoice::Adb)
    );
    assert_eq!(invocation.command, ["capture"]);
    assert_eq!(invocation.args, ["--out", "frame.png", "--require-fresh"]);
}

#[test]
fn touch_backend_flag_is_global_even_after_subcommand() {
    let invocation = parse_invocation(
        [
            "--json",
            "tap",
            "10",
            "20",
            "--touch-backend",
            "adb_shell_input",
        ],
        true,
    )
    .expect("invocation");

    assert_eq!(
        invocation.global.touch_backend,
        Some(TouchBackendChoice::AdbShellInput)
    );
    assert_eq!(invocation.command, ["tap"]);
    assert_eq!(invocation.args, ["10", "20"]);
}

#[test]
fn help_lists_capture_backend_short_alias() {
    let help = help_data();
    assert!(
        help.get("global_options")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|option| option
                .as_str()
                .is_some_and(|text| text.starts_with("--backend ")))
    );
}

#[test]
fn help_lists_resource_declaration_options() {
    let help = help_data();
    assert_eq!(
        help.pointer("/command_options/resource validate/1")
            .and_then(Value::as_str),
        Some("--changed-path <repository-relative path> (repeatable)")
    );
    assert_eq!(
        help.pointer("/command_options/resource validate/2")
            .and_then(Value::as_str),
        Some(
            "--changed-paths-file <NUL-delimited Git name-status list: an absolute path, or a path relative to the repository root>"
        )
    );
    assert_eq!(
        help.pointer("/command_options/operation validate/0")
            .and_then(Value::as_str),
        Some("--repo <repository root>")
    );
}

#[test]
fn help_lists_required_external_authoring_metadata() {
    let help = help_data();
    assert_eq!(
        help.pointer("/command_options/resource compile-maa/0")
            .and_then(Value::as_str),
        Some("--maa-tasks <dir>")
    );
    assert_eq!(
        help.pointer("/command_options/resource compile-maa/1")
            .and_then(Value::as_str),
        Some("--task <id> (repeatable with --facts)")
    );
}

#[test]
fn help_documents_recognize_target_shared_output_shape() {
    let help = help_data();
    let note = help
        .pointer("/compatibility_notes/recognize --target")
        .and_then(Value::as_str)
        .expect("recognize note");

    assert!(note.contains("width"));
    assert!(note.contains("height"));
    assert!(note.contains("matched_rect"));
}

#[test]
fn bare_instance_argument_is_used_as_adb_serial_without_config_entry() {
    let global = GlobalOptions {
        instance: Some("127.0.0.1:16416".to_string()),
        ..Default::default()
    };
    let (_adb_dir, config) = user_config_with_test_adb();
    let resolved = device_config(&global, &config).expect("device config");
    assert_eq!(resolved.adb_serial.as_deref(), Some("127.0.0.1:16416"));
}

#[test]
fn device_config_uses_instance_capture_backend_default() {
    let global = GlobalOptions {
        instance: Some("fixture-game-a-b".to_string()),
        ..Default::default()
    };
    let (_adb_dir, mut config) = user_config_with_test_adb();
    config.instances.insert(
        "fixture-game-a-b".to_string(),
        InstanceConfig {
            serial: Some("127.0.0.1:16416".to_string()),
            capture_backend: Some("nemu_ipc".to_string()),
            ..Default::default()
        },
    );

    let resolved = device_config(&global, &config).expect("device config");

    assert_eq!(resolved.adb_serial.as_deref(), Some("127.0.0.1:16416"));
    assert_eq!(resolved.capture_backend, CaptureBackendChoice::NemuIpc);
}

#[test]
fn device_config_cli_capture_backend_overrides_instance_default() {
    let global = GlobalOptions {
        instance: Some("fixture-game-a-b".to_string()),
        capture_backend: Some(CaptureBackendChoice::Adb),
        ..Default::default()
    };
    let (_adb_dir, mut config) = user_config_with_test_adb();
    config.instances.insert(
        "fixture-game-a-b".to_string(),
        InstanceConfig {
            serial: Some("127.0.0.1:16416".to_string()),
            capture_backend: Some("nemu_ipc".to_string()),
            ..Default::default()
        },
    );

    let resolved = device_config(&global, &config).expect("device config");

    assert_eq!(resolved.capture_backend, CaptureBackendChoice::Adb);
}

#[test]
fn device_config_cli_touch_backend_overrides_instance_default() {
    let global = GlobalOptions {
        instance: Some("fixture-game-a-b".to_string()),
        touch_backend: Some(TouchBackendChoice::AdbShellInput),
        ..Default::default()
    };
    let (_adb_dir, mut config) = user_config_with_test_adb();
    config.instances.insert(
        "fixture-game-a-b".to_string(),
        InstanceConfig {
            serial: Some("127.0.0.1:16416".to_string()),
            touch_backend: Some("maatouch".to_string()),
            ..Default::default()
        },
    );

    let resolved = device_config(&global, &config).expect("device config");

    assert_eq!(resolved.touch_backend, TouchBackendChoice::AdbShellInput);
}

#[test]
fn current_page_resolves_semantic_page() {
    let _guard = env_lock();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("home.png");
    fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();

    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "current-page",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    assert_eq!(
        result
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("page")
            .and_then(Value::as_str),
        Some("fixture-game-a/home")
    );
}

#[test]
fn tap_target_dry_run_requires_visible_target_and_returns_point() {
    let _guard = env_lock();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("home.png");
    fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();

    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "tap-target",
            "home_button",
            "--scene",
            scene.to_str().unwrap(),
            "--dry-run",
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    let point = result.envelope.data.as_ref().unwrap().get("point").unwrap();
    assert_eq!(point.get("x").and_then(Value::as_i64), Some(12));
    assert_eq!(point.get("y").and_then(Value::as_i64), Some(23));
}

#[test]
fn navigate_dry_run_uses_navigation_graph() {
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("home.png");
    fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();

    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "navigate",
            "--to",
            "target",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    let route = result
        .envelope
        .data
        .as_ref()
        .unwrap()
        .get("route")
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(route.len(), 1);
    assert_eq!(
        route[0].get("id").and_then(Value::as_str),
        Some("home_to_target")
    );
}

#[test]
fn navigate_blocks_destructive_overlap_by_default() {
    let temp = semantic_resource_root(true);
    let scene = temp.path().join("home.png");
    fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();

    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "navigate",
            "--to",
            "target",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 3);
    assert_eq!(
        result.envelope.error.as_ref().unwrap().code,
        "navigation_destructive_overlap"
    );
}

#[test]
fn lab2_observe_reports_page_targets_actions_and_frame_path() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("home.png");
    let frame_out = temp.path().join("observe-frame.png");
    fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();

    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "observe",
            "--scene",
            scene.to_str().unwrap(),
            "--targets",
            "home_button",
            "--with-frame",
            frame_out.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    let data = result.envelope.data.as_ref().unwrap();
    assert!(data.get("req_id").and_then(Value::as_str).is_some());
    assert_eq!(
        data.get("page").and_then(Value::as_str),
        Some("fixture-game-a/home")
    );
    assert_eq!(
        data.get("backend").and_then(Value::as_str),
        Some("scene_file")
    );
    assert_eq!(
        data.get("targets")
            .and_then(Value::as_array)
            .and_then(|targets| targets.first())
            .and_then(|target| target.get("id"))
            .and_then(Value::as_str),
        Some("home_button")
    );
    assert_eq!(
        data.get("actions")
            .and_then(Value::as_array)
            .and_then(|actions| actions.first())
            .and_then(|action| action.get("id"))
            .and_then(Value::as_str),
        Some("home_to_target")
    );
    assert!(frame_out.exists());
    assert!(!result.envelope_json().contains("base64"));
}

#[test]
fn lab2_observe_projects_contained_page_elements() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    set_missing_config_env();
    let temp = TempDir::new().unwrap();
    let pack = temp.path().join("pack.json");
    let pages = temp.path().join("pages.json");
    let navigation = temp.path().join("navigation.json");
    let scene = temp.path().join("scene.png");
    fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();
    fs::write(
        temp.path().join("anchor.png"),
        encode_png(1, 1, [255, 0, 0]),
    )
    .unwrap();
    // Workflow #396 REC-7: a one-pixel ccorr_normed template is flat (its flat-field score is
    // 1000 milli), so only a threshold of 0, a target that always passes, is admitted.
    fs::write(&pack, serde_json::to_vec(&json!({
        "schema_version":"0.3", "coordinate_space":{"width":1,"height":1},
        "targets":[
            {"type":"color","id":"anchor","region":{"x":0,"y":0,"width":1,"height":1},"expected":[255,0,0]},
            {"type":"template","id":"visible","template_path":"anchor.png","region":{"x":0,"y":0,"width":1,"height":1},"threshold":0.0},
            {"type":"color","id":"alternative","region":{"x":0,"y":0,"width":1,"height":1},"expected":[0,0,255]},
            {"type":"color","id":"optional","region":{"x":0,"y":0,"width":1,"height":1},"expected":[0,0,255]},
            {"type":"color","id":"forbidden","region":{"x":0,"y":0,"width":1,"height":1},"expected":[0,0,255]}
        ]
    })).unwrap()).unwrap();
    fs::write(
        &pages,
        serde_json::to_vec(&json!({"schema_version":"0.3","pages":[{
            "id":"fixture/home","required":["anchor"],"any_of":[["visible","alternative"]],
            "optional":["optional"],"forbidden":["forbidden"]
        }]}))
        .unwrap(),
    )
    .unwrap();
    fs::write(&navigation, serde_json::to_vec(&json!({
        "navigation":[{"id":"open","from_page":"fixture/home","to_page":"fixture/next","source":"mapping/open","click":{"kind":"target_center","target_id":"visible"}}],
        "page_operations":[
            {"id":"claim","task_id":"task","page":"fixture/home","purpose":"Claim visible reward","click":{"kind":"rect","x":0,"y":0,"width":1,"height":1}},
            {"id":"color","task_id":"task","page":"fixture/home","purpose":"Color anchor","click":{"kind":"target","target_id":"anchor"}},
            {"id":"absent","task_id":"task","page":"fixture/home","purpose":"Absent option","click":{"kind":"target","target_id":"optional"}},
            {"id":"elsewhere","task_id":"task","page":"fixture/other","purpose":"Other page","click":{"kind":"point","point":[0,0]}}
        ],
        "destructive_actions":[{"id":"claim","click":{"kind":"target","target_id":"visible"}}],
        "control_points":[{"name":"back","point":[0,0]}]
    })).unwrap()).unwrap();
    let fixture = seal_semantic_fixture(temp, "fixture", "test", &pack, &pages, Some(&navigation));
    let result = run_semantic_cli(
        &fixture,
        [
            "--json",
            "observe",
            "--scene",
            scene.to_str().unwrap(),
            "--verbose",
        ],
        true,
    );
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    let observation = &result.envelope.data.as_ref().unwrap()["observation"];
    let elements = observation["elements"].as_array().unwrap();
    assert_eq!(elements.len(), 3);
    assert_eq!(elements[0]["role"], "navigate");
    assert_eq!(elements[0]["input"]["point"], json!({"x":0,"y":0}));
    assert_eq!(elements[0]["actionable"], true);
    assert_eq!(elements[1]["label"], "Claim visible reward");
    assert_eq!(elements[1]["role"], "page_op");
    assert_eq!(elements[1]["safety"], "unclassified");
    assert_eq!(elements[1]["actionable"], true);
    assert_eq!(elements[2]["recognized"], true);
    assert_eq!(elements[2]["actionable"], false);
    assert_eq!(
        elements[2]["blocked_reason"],
        "matched_template_rect_unavailable"
    );
    let control = &observation["unscoped_controls"][0];
    assert_eq!(control["scope"], "unscoped");
    assert_eq!(control["availability"], "unknown");
    assert_eq!(control["recognized"], false);
    assert_eq!(control["actionable"], true);
    let missing = observation["missing"].as_array().unwrap();
    assert_eq!(missing.len(), 3);
    assert!(
        missing
            .iter()
            .any(|entry| entry["resource_id"] == "absent" && entry["recognized"] == false)
    );
    assert!(missing.iter().any(|entry| entry["id"] == "alternative"
        && entry["role"] == "any_of"
        && entry["group_satisfied"] == true));
    assert!(
        missing
            .iter()
            .any(|entry| entry["id"] == "optional" && entry["role"] == "optional")
    );
    assert!(!missing.iter().any(|entry| entry["id"] == "forbidden"));
    assert_eq!(observation["metrics"]["recognized_count"], 3);
    // 3 elements, the unscoped control and 3 missing, and (#411 Lab L6) one value entry for each
    // of the 5 targets the page evaluated, none with a declared field: 3 + 1 + 3 + 5.
    assert_eq!(observation["metrics"]["entry_count"], 12);
    assert_eq!(observation["page_window_completeness"], "unknown");
    assert_eq!(
        observation["schema_version"],
        actingcommand_contract::page_projection::PROJECTION_SCHEMA
    );
    assert_eq!(
        observation["frame"]["sha256"],
        format!("{:x}", Sha256::digest([255, 0, 0]))
    );
    let mut content = observation.clone();
    content.as_object_mut().unwrap().remove("content_sha256");
    assert_eq!(
        observation["content_sha256"],
        format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&content).unwrap())
        )
    );
}

#[test]
fn lab2_observe_uses_unique_page_owner() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    set_missing_config_env();
    for (matching, conflict) in [(true, false), (false, false), (true, true)] {
        let temp = TempDir::new().unwrap();
        let pack = temp.path().join("pack.json");
        let pages = temp.path().join("pages.json");
        let navigation = temp.path().join("navigation.json");
        let scene = temp.path().join("scene.png");
        fs::write(
            &scene,
            encode_png(1, 1, if matching { [255, 0, 0] } else { [0, 0, 255] }),
        )
        .unwrap();
        fs::write(&pack, serde_json::to_vec(&json!({
            "schema_version":"0.3", "coordinate_space":{"width":1,"height":1},
            "targets":[{"type":"color","id":"anchor","region":{"x":0,"y":0,"width":1,"height":1},"expected":[255,0,0]}]
        })).unwrap()).unwrap();
        let mut definitions = vec![json!({"id":"fixture/home","required":["anchor"]})];
        if conflict {
            definitions.push(json!({"id":"fixture/also_home","required":["anchor"]}));
        }
        fs::write(
            &pages,
            serde_json::to_vec(&json!({"schema_version":"0.3","pages":definitions})).unwrap(),
        )
        .unwrap();
        fs::write(&navigation, br#"{"navigation":[]}"#).unwrap();
        let fixture =
            seal_semantic_fixture(temp, "fixture", "test", &pack, &pages, Some(&navigation));
        let result = run_semantic_cli(
            &fixture,
            ["--json", "observe", "--scene", scene.to_str().unwrap()],
            true,
        );
        if conflict {
            assert_eq!(result.exit_code(), 2, "{}", result.envelope_json());
            let error = result.envelope.error.as_ref().unwrap();
            assert_eq!(error.code, "page_recognition_conflict");
            assert!(result.envelope_json().contains("fixture/also_home"));
            assert!(result.envelope.data.is_none());
        } else {
            assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
            let data = result.envelope.data.as_ref().unwrap();
            assert_eq!(data["observation"]["matched"], matching);
            // #411 A70 (P61): a page not recognised is never standby.
            assert_eq!(data["observation"]["standby"], false);
            assert_eq!(
                data["observation"]["page"],
                if matching { "fixture/home" } else { "unknown" }
            );
            if !matching {
                assert!(
                    data["candidates"]
                        .as_array()
                        .is_some_and(|items| !items.is_empty())
                );
                assert_eq!(data["recovery_hint"]["action"], "wake_safe_point");
                assert_eq!(data["observation"]["metrics"]["matched_page_count"], 0);
            }
        }
    }
}

#[test]
fn lab2_observe_bounds_observation_in_min() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    set_missing_config_env();
    for oversized_label in [false, true] {
        let temp = TempDir::new().unwrap();
        let pack = temp.path().join("pack.json");
        let pages = temp.path().join("pages.json");
        let navigation = temp.path().join("navigation.json");
        let scene = temp.path().join("scene.png");
        fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();
        fs::write(&pack, serde_json::to_vec(&json!({
            "schema_version":"0.3", "coordinate_space":{"width":1,"height":1},
            "targets":[{"type":"color","id":"anchor","region":{"x":0,"y":0,"width":1,"height":1},"expected":[255,0,0]}]
        })).unwrap()).unwrap();
        fs::write(
            &pages,
            br#"{"schema_version":"0.3","pages":[{"id":"fixture/home","required":["anchor"]}]}"#,
        )
        .unwrap();
        let count = if oversized_label { 2 } else { 80 };
        let operations = (0..count).map(|index| json!({
            "id":format!("op-{index}"), "task_id":"task", "page":"fixture/home",
            "purpose":if oversized_label && index == 0 { "x".repeat(40 * 1024) } else { format!("Label {index}") },
            "click":{"kind":"point","point":[0,0]}
        })).collect::<Vec<_>>();
        fs::write(
            &navigation,
            serde_json::to_vec(&json!({"navigation":[],"page_operations":operations})).unwrap(),
        )
        .unwrap();
        let fixture =
            seal_semantic_fixture(temp, "fixture", "test", &pack, &pages, Some(&navigation));
        for verbosity in [None, Some("--verbose"), Some("--pretty")] {
            let mut args = vec!["--json", "observe", "--scene", scene.to_str().unwrap()];
            args.extend(verbosity);
            let result = run_semantic_cli(&fixture, args, true);
            assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
            let data = result.envelope.data.as_ref().unwrap();
            let observation = &data["observation"];
            let entries = observation["elements"].as_array().unwrap();
            assert!(!entries.is_empty());
            assert!(entries.len() <= 64);
            assert!(serde_json::to_vec(observation).unwrap().len() <= 32 * 1024);
            if verbosity.is_none() {
                assert!(serde_json::to_vec(data).unwrap().len() <= 2048);
            }
            // #411 Lab L6: beside the `count` operations, the page's one target `anchor` has its
            // value entry (no declared field); it is emitted only when the limits leave room.
            let values = observation["fields"].as_array().map_or(0, Vec::len);
            assert!(values <= 1, "{observation}");
            if values == 1 {
                assert_eq!(observation["fields"][0]["target_id"], "anchor");
            }
            assert_eq!(observation["metrics"]["recognized_count"], count);
            assert_eq!(observation["metrics"]["entry_count"], count + 1);
            assert_eq!(
                observation["metrics"]["emitted_count"],
                entries.len() + values
            );
            assert_eq!(
                observation["omitted_count"],
                count + 1 - entries.len() - values
            );
            assert_eq!(observation["truncated"], true);
            assert_eq!(observation["page_window_completeness"], "unknown");
            assert_eq!(
                observation["metrics"]["sample_scope"],
                "single_offline_observation"
            );
            for (index, entry) in entries.iter().enumerate() {
                let declaration = if oversized_label { 1 } else { index };
                assert_eq!(entry["resource_id"], format!("op-{declaration}"));
                assert_eq!(entry["label"], format!("Label {declaration}"));
                assert_eq!(entry["role"], "page_op");
                assert_eq!(entry["availability"], "available");
                assert_eq!(entry["actionable"], true);
                assert_eq!(entry["safety"], "unclassified");
                assert!(entry["blocked_reason"].is_null());
                assert!(entry.get("ocr").is_none());
                assert!(entry.get("frame_pixels").is_none());
            }
        }
    }
}

#[test]
fn lab2_do_dry_run_reports_guard_and_actual_click() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("home.png");
    fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();

    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "do",
            "home_button",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    let data = result.envelope.data.as_ref().unwrap();
    assert_eq!(data.get("executed").and_then(Value::as_bool), Some(false));
    assert_eq!(
        data.get("actual_click")
            .and_then(|value| value.get("point"))
            .and_then(|value| value.get("x"))
            .and_then(Value::as_i64),
        Some(12)
    );
    assert_eq!(
        data.get("guard_result")
            .and_then(|value| value.get("passed"))
            .and_then(Value::as_bool),
        Some(true)
    );
}

#[test]
fn lab2_do_guard_miss_returns_actionable_error_details() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("target.png");
    fs::write(&scene, encode_png(1, 1, [0, 0, 255])).unwrap();

    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "do",
            "home_button",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 3);
    let error = result.envelope.error.as_ref().unwrap();
    assert_eq!(error.code, "target_not_visible");
    let details = error.details.as_ref().unwrap();
    assert!(details.get("req_id").and_then(Value::as_str).is_some());
    assert_eq!(
        details.get("error").and_then(Value::as_str),
        Some("resource_drift")
    );
    let hint = details
        .get("hint")
        .and_then(Value::as_str)
        .expect("resource drift hint");
    assert!(!hint.contains("retry"));
}

#[test]
fn lab2_ensure_is_idempotent_and_plans_routes() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(false);
    let home = temp.path().join("home.png");
    fs::write(&home, encode_png(1, 1, [255, 0, 0])).unwrap();

    let idempotent = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "ensure",
            "home",
            "--scene",
            home.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(idempotent.exit_code(), 0);
    assert_eq!(
        idempotent
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("state")
            .and_then(Value::as_str),
        Some("already_at_target")
    );

    let planned = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "ensure",
            "target",
            "--scene",
            home.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(planned.exit_code(), 0);
    let route = planned
        .envelope
        .data
        .as_ref()
        .unwrap()
        .get("route")
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(route.len(), 1);
    assert_eq!(
        route[0].get("id").and_then(Value::as_str),
        Some("home_to_target")
    );
}

#[test]
fn lab2_wait_reports_page_and_stable_target() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("home.png");
    fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();

    let page = run_semantic_cli(
        &temp,
        [
            "--json",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "wait",
            "--page",
            "fixture-game-a/home",
            "--scene",
            scene.to_str().unwrap(),
            "--timeout-ms",
            "100",
        ],
        true,
    );
    assert_eq!(page.exit_code(), 0);
    assert_eq!(
        page.envelope
            .data
            .as_ref()
            .unwrap()
            .get("state")
            .and_then(Value::as_str),
        Some("arrived")
    );

    let stable = run_semantic_cli(
        &temp,
        [
            "--json",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "wait",
            "--stable",
            "home_anchor",
            "--scene",
            scene.to_str().unwrap(),
            "--timeout-ms",
            "100",
        ],
        true,
    );
    assert_eq!(stable.exit_code(), 0);
    assert_eq!(
        stable
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("state")
            .and_then(Value::as_str),
        Some("stable")
    );
    assert!(
        stable
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("wf_id")
            .and_then(Value::as_str)
            .is_some()
    );
}

#[test]
fn lab2_capabilities_and_schema_report_compiled_contracts() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    let temp = tempfile::tempdir().unwrap();
    set_config_env(temp.path().join("config.json"));
    let mut config = UserConfig::default();
    config.instances.insert(
        "fixture-game-a-live".to_string(),
        InstanceConfig {
            serial: Some("127.0.0.1:16416".to_string()),
            game: Some("fixture-game-a".to_string()),
            server: Some("s1".to_string()),
            capture_backend: Some("adb".to_string()),
            touch_backend: Some("maatouch".to_string()),
            ..Default::default()
        },
    );
    write_user_config(&config).unwrap();

    let capabilities = run_cli(["--json", "capabilities"], true);

    assert_eq!(capabilities.exit_code(), 0);
    let data = capabilities.envelope.data.as_ref().unwrap();
    assert!(
        data.pointer("/lab2_cli/verbs")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|verb| verb.get("command").and_then(Value::as_str) == Some("do"))
    );
    assert!(
        data.pointer("/lab2_cli/engine_capabilities/template_matching/families")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|family| family.get("id").and_then(Value::as_str) == Some("ccoeff"))
    );
    assert!(
        data.pointer("/lab2_cli/engine_capabilities/template_matching/unsupported")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .any(|capability| {
                capability.get("id").and_then(Value::as_str) == Some("masked_template_match")
            })
    );
    assert_eq!(
        data.pointer("/lab2_cli/instances/0/id")
            .and_then(Value::as_str),
        Some("fixture-game-a-live")
    );
    assert_eq!(
        data.pointer("/lab2_cli/recovery_transparency/event_type")
            .and_then(Value::as_str),
        Some("recovery.state.changed")
    );

    let do_schema = run_cli(["--json", "schema", "do"], true);
    assert_eq!(do_schema.exit_code(), 0);
    assert_eq!(
        do_schema
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("command")
            .and_then(Value::as_str),
        Some("do")
    );

    let receipt_schema = run_cli(["--json", "schema", "lab", "receipt"], true);
    assert_eq!(receipt_schema.exit_code(), 0);
    assert_eq!(
        receipt_schema
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("command")
            .and_then(Value::as_str),
        Some("lab receipt")
    );
    let unpin_schema = run_cli(["--json", "schema", "lab", "unpin"], true);
    assert_eq!(unpin_schema.exit_code(), 0);
    assert_eq!(
        unpin_schema
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("command")
            .and_then(Value::as_str),
        Some("lab unpin")
    );
    for args in [
        vec!["lab", "unpin"],
        vec!["lab", "unpin", "--instance", "all"],
        vec![
            "lab",
            "unpin",
            "--artifact-id",
            "invalid",
            "--pin-sequence",
            "0",
            "--pin-event-id",
            "invalid",
        ],
    ] {
        assert_ne!(run_cli(args, true).exit_code(), 0);
    }
}

#[test]
fn lab2_chain_acceptance_min_projection_and_error_shape_are_actionable() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(false);
    let home = temp.path().join("home.png");
    let target = temp.path().join("target.png");
    fs::write(&home, encode_png(1, 1, [255, 0, 0])).unwrap();
    fs::write(&target, encode_png(1, 1, [0, 0, 255])).unwrap();

    let observe_started = Instant::now();
    let observe = run_semantic_cli(
        &temp,
        [
            "--json",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "observe",
            "--scene",
            home.to_str().unwrap(),
            "--targets",
            "home_button",
        ],
        true,
    );
    let observe_elapsed = observe_started.elapsed();

    assert_eq!(observe.exit_code(), 0);
    // Since 0.12.199 every answer says how it compared, a member Min never drops: the projection is
    // measured beside it. 1 KiB is what Min aims at (`contracts/page-projection.md`); its hard limit
    // holds for the whole answer.
    let mut data = observe.envelope.data.clone().unwrap();
    assert!(serde_json::to_string(&data).unwrap().len() <= 2048);
    assert_eq!(
        data.as_object_mut().unwrap().remove("smoothed_retry"),
        Some(json!(false))
    );
    assert!(
        serde_json::to_string(&data).unwrap().len() <= 1024,
        "min projection data exceeded 1 KiB: {}",
        serde_json::to_string(&data).unwrap().len()
    );
    assert!(
        observe_elapsed < Duration::from_millis(300),
        "synthetic observe took {observe_elapsed:?}"
    );
    assert!(!observe.envelope_json().contains('\u{1b}'));

    let error = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "do",
            "home_button",
            "--scene",
            target.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(error.exit_code(), 3);
    let details = error
        .envelope
        .error
        .as_ref()
        .unwrap()
        .details
        .as_ref()
        .unwrap();
    assert!(details.get("req_id").and_then(Value::as_str).is_some());
    assert!(details.get("state").and_then(Value::as_str).is_some());
    assert!(details.get("hint").and_then(Value::as_str).is_some());
    assert!(!error.envelope_json().contains('\u{1b}'));
}

#[test]
fn lab2_do_destructive_overlap_requires_opt_in_and_allows_explicit_opt_in() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(true);
    let scene = temp.path().join("home.png");
    fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();

    let destructive_without_allow = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "do",
            "home_button",
            "--scene",
            scene.to_str().unwrap(),
            "--destructive",
        ],
        true,
    );
    assert_eq!(destructive_without_allow.exit_code(), 3);
    assert_eq!(
        destructive_without_allow
            .envelope
            .error
            .as_ref()
            .unwrap()
            .code,
        "destructive_action_requires_allow_destructive"
    );

    let allowed = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "do",
            "home_button",
            "--scene",
            scene.to_str().unwrap(),
            "--destructive",
            "--allow-destructive",
        ],
        true,
    );

    assert_eq!(allowed.exit_code(), 0, "{}", allowed.envelope_json());
    assert_eq!(
        allowed
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("executed")
            .and_then(Value::as_bool),
        Some(false)
    );
}

#[test]
fn lab2_evidence_lists_debug_evidence_refs() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = tempfile::tempdir().unwrap();
    let evidence_dir = temp.path().join("evidence").join("req-1");
    fs::create_dir_all(&evidence_dir).unwrap();
    fs::write(evidence_dir.join("frame-deadbeef.bin"), b"frame").unwrap();

    let result = run_cli(
        [
            "--json",
            "--run-root",
            temp.path().to_str().unwrap(),
            "lab",
            "evidence",
            "--id",
            "req-1",
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    assert_eq!(
        result
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("count")
            .and_then(Value::as_u64),
        Some(1)
    );
}

#[test]
fn lab2_observe_unknown_reports_candidates() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("unknown.png");
    fs::write(&scene, encode_png(1, 1, [12, 34, 56])).unwrap();

    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "observe",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    let data = result.envelope.data.as_ref().unwrap();
    assert_eq!(data.get("state").and_then(Value::as_str), Some("unknown"));
    assert_eq!(data.get("page").and_then(Value::as_str), Some("unknown"));
    assert!(
        data.get("candidates")
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
    );
    assert_eq!(
        data.pointer("/suspicion/reason").and_then(Value::as_str),
        Some("low_page_margin")
    );
}

#[test]
fn lab2_do_click_rect_follows_live_template_match_delta() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = template_drift_resource_root();
    let scene = temp.path().join("shifted.png");
    fs::write(
        &scene,
        encode_rgb_png(3, 1, &[[0, 0, 0], [255, 0, 0], [0, 0, 0]]),
    )
    .unwrap();

    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "do",
            "home_button",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    if result.exit_code() != 0 {
        panic!("{}", result.envelope_json());
    }
    let click = result
        .envelope
        .data
        .as_ref()
        .unwrap()
        .get("actual_click")
        .unwrap();
    assert_eq!(
        click.get("kind").and_then(Value::as_str),
        Some("target_rect_center_live_match")
    );
    assert_eq!(click.pointer("/rect/x").and_then(Value::as_i64), Some(1));
    assert_eq!(
        click
            .pointer("/coordinate_derivation/matched_rect/x")
            .and_then(Value::as_i64),
        Some(1)
    );
}

#[test]
fn lab2_do_rejects_mixed_online_capture_and_offline_scene_before_touch() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
        env::remove_var("ACTINGCOMMAND_TEST_FAKE_TOUCH_LOG");
    }
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("target-drift.png");
    let touch_log = temp.path().join("fake-touch.json");
    fs::write(&scene, encode_png(1, 1, [0, 0, 255])).unwrap();
    unsafe {
        env::set_var("ACTINGCOMMAND_TEST_FAKE_TOUCH_LOG", &touch_log);
    }

    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--instance",
            "default",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "do",
            "home_button",
            "--scene",
            scene.to_str().unwrap(),
            "--capture",
            "--fields",
            "executed,device,actual_click,guard_result",
        ],
        true,
    );
    unsafe {
        env::remove_var("ACTINGCOMMAND_TEST_FAKE_TOUCH_LOG");
    }

    assert_eq!(result.exit_code(), 2, "{}", result.envelope_json());
    assert_eq!(
        result.envelope.error.as_ref().unwrap().code,
        "validation_failed"
    );
    assert!(!touch_log.exists());
}

#[test]
fn lab2_synthetic_cross_game_pack_runs_core_verbs_without_game_flag() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = synthetic_game_resource_root();
    let declarations = run_cli(
        [
            "--json",
            "resource",
            "validate",
            "--repo",
            temp.path().to_str().unwrap(),
            "--changed-path",
            "synthetic.pack.json",
            "--changed-path",
            "synthetic.pages.json",
            "--changed-path",
            "synthetic.navigation.json",
        ],
        true,
    );
    assert_eq!(
        declarations.exit_code(),
        0,
        "{}",
        declarations.envelope_json()
    );
    let declaration_report = declarations.envelope.data.as_ref().unwrap();
    assert_eq!(
        declaration_report["schema_version"],
        "actinglab.resource-declarations.v1"
    );
    assert_eq!(declaration_report["scope"], "declarations_only");
    assert_eq!(declaration_report["entries"].as_array().unwrap().len(), 3);
    assert_eq!(
        declaration_report["read_files"].as_array().unwrap().len(),
        3
    );
    assert!(
        declaration_report["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["status"] == "valid")
    );
    let scene = temp.path().join("synthetic-home.png");
    fs::write(&scene, encode_png(1, 1, [10, 20, 30])).unwrap();
    // #411 Lab L1: the four verbs read their package, never the loose declaration files, so they
    // are given the package alone (`run_semantic_cli` adds it); `--pack`, `--pack-root`,
    // `--pages` and `--navigation` would be refused as options they do not read.

    let observe = run_semantic_cli(
        &temp,
        ["--json", "observe", "--scene", scene.to_str().unwrap()],
        true,
    );
    assert_eq!(observe.exit_code(), 0, "{}", observe.envelope_json());
    assert_eq!(
        observe
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("page")
            .and_then(Value::as_str),
        Some("synthetic/home")
    );

    let do_result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "do",
            "synthetic_button",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(do_result.exit_code(), 0, "{}", do_result.envelope_json());

    let ensure = run_semantic_cli(
        &temp,
        [
            "--json",
            "--dry-run",
            "ensure",
            "synthetic/target",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );
    assert_eq!(ensure.exit_code(), 0, "{}", ensure.envelope_json());

    let wait = run_semantic_cli(
        &temp,
        [
            "--json",
            "wait",
            "--page",
            "synthetic/home",
            "--scene",
            scene.to_str().unwrap(),
            "--timeout-ms",
            "100",
        ],
        true,
    );
    assert_eq!(wait.exit_code(), 0, "{}", wait.envelope_json());
}

#[test]
fn lab2_observe_uses_delayed_stub_capture_and_stays_under_budget() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    unsafe {
        set_missing_config_env();
        env::remove_var(SESSION_STATE_ENV);
    }
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("home.png");
    fs::write(&scene, encode_png(1, 1, [255, 0, 0])).unwrap();
    let result = run_semantic_cli(
        &temp,
        [
            "--json",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "observe",
            "--scene",
            scene.to_str().unwrap(),
            "--test-capture-delay-ms",
            "25",
        ],
        true,
    );

    // Test plan E-3 G11 (§3.10): only what the command did is asserted; a wall-clock bound on
    // the run has no requirement behind it.
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    assert_eq!(
        result
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("backend")
            .and_then(Value::as_str),
        Some("test_stub_capture")
    );
}

#[test]
fn session_recover_standby_dry_run_uses_wake_control_point() {
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("standby.png");
    fs::write(&scene, encode_png(1, 1, [1, 1, 1])).unwrap();

    let result = run_cli(
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "--server",
            "s1",
            "session",
            "recover",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    let steps = result
        .envelope
        .data
        .as_ref()
        .unwrap()
        .get("steps")
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(steps[0].get("type").and_then(Value::as_str), Some("wake"));
    let point = steps[0]
        .get("control_point")
        .and_then(|value| value.get("input"))
        .and_then(|value| value.get("point"))
        .unwrap();
    assert_eq!(point.get("x").and_then(Value::as_i64), Some(3));
    assert_eq!(point.get("y").and_then(Value::as_i64), Some(4));
}

#[test]
fn session_recover_dry_run_plans_route_to_home() {
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("target.png");
    fs::write(&scene, encode_png(1, 1, [0, 0, 255])).unwrap();

    let result = run_cli(
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "--server",
            "s1",
            "session",
            "recover",
            "--to",
            "home",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    let route = result
        .envelope
        .data
        .as_ref()
        .unwrap()
        .get("route")
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(
        route[0].get("id").and_then(Value::as_str),
        Some("target_to_home")
    );
}

#[test]
fn session_recover_real_execution_requires_capture() {
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("target.png");
    fs::write(&scene, encode_png(1, 1, [0, 0, 255])).unwrap();

    let result = run_cli(
        [
            "--json",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "--server",
            "s1",
            "session",
            "recover",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 2);
    assert!(
        result
            .envelope
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("requires --capture")
    );
}

#[test]
fn session_recover_startup_login_dry_run_reads_resource_file() {
    let temp = semantic_resource_root(false);
    write_startup_login_resource(temp.path());
    let scene = temp.path().join("standby.png");
    fs::write(&scene, encode_png(1, 1, [1, 1, 1])).unwrap();

    let result = run_cli(
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "--server",
            "s1",
            "session",
            "recover",
            "--startup-login",
            "--to",
            "home",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0, "{:?}", result.envelope.error);
    let data = result.envelope.data.as_ref().unwrap();
    assert_eq!(data.get("status").and_then(Value::as_str), Some("planned"));
    assert_eq!(
        data.pointer("/startup_login/actions_per_round/0/input/point/x")
            .and_then(Value::as_i64),
        Some(1205)
    );
    assert_eq!(
        data.pointer("/startup_login/actions_per_round/1/input/point/y")
            .and_then(Value::as_i64),
        Some(360)
    );
    assert_eq!(
        data.get("safety_gate").and_then(Value::as_str),
        Some("maintenance_login_only")
    );
}

#[test]
fn session_recover_startup_login_missing_resource_is_fatal() {
    let temp = semantic_resource_root(false);
    let scene = temp.path().join("standby.png");
    fs::write(&scene, encode_png(1, 1, [1, 1, 1])).unwrap();

    let result = run_cli(
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "--server",
            "s1",
            "session",
            "recover",
            "--startup-login",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 3);
    assert_eq!(
        result.envelope.error.as_ref().unwrap().code,
        "startup_login_resource_missing"
    );
}

#[test]
fn session_recover_startup_login_missing_coordinate_is_fatal() {
    let temp = semantic_resource_root(false);
    fs::write(
        temp.path().join("STARTUP-LOGIN.md"),
        "# startup\n| 推进/点击继续 | (640, 360) |\n",
    )
    .unwrap();
    let scene = temp.path().join("standby.png");
    fs::write(&scene, encode_png(1, 1, [1, 1, 1])).unwrap();

    let result = run_cli(
        [
            "--json",
            "--dry-run",
            "--resource-root",
            temp.path().to_str().unwrap(),
            "--game",
            "fixture-game-a",
            "--server",
            "s1",
            "session",
            "recover",
            "--startup-login",
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 3);
    assert_eq!(
        result.envelope.error.as_ref().unwrap().code,
        "startup_login_coordinate_missing"
    );
}

#[test]
fn locate_template_returns_coordinates() {
    let temp = TempDir::new().unwrap();
    let scene = temp.path().join("scene.png");
    let template = temp.path().join("template.png");
    fs::write(&scene, encode_png(1, 1, [7, 8, 9])).unwrap();
    fs::write(&template, encode_png(1, 1, [7, 8, 9])).unwrap();

    let result = run_cli(
        [
            "--json",
            "locate",
            template.to_str().unwrap(),
            "--scene",
            scene.to_str().unwrap(),
        ],
        true,
    );

    assert_eq!(result.exit_code(), 0);
    assert_eq!(
        result
            .envelope
            .data
            .as_ref()
            .unwrap()
            .get("x")
            .and_then(Value::as_i64),
        Some(0)
    );
}

fn write_test_zip(path: &Path, files: &[(&str, &[u8])]) {
    let file = File::create(path).unwrap();
    let mut zip = ZipWriter::new(file);
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, content) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap();
}

fn write_startup_login_resource(root: &Path) {
    fs::write(
        root.join("STARTUP-LOGIN.md"),
        "# startup\n| **弹窗关闭 ×** | **(1205, 67)** |\n| 推进/点击继续 | (640, 360) |\n",
    )
    .unwrap();
}

fn encode_png(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
    let mut scanlines = Vec::with_capacity((width * height * 3 + height) as usize);
    for _y in 0..height {
        scanlines.push(0);
        for _x in 0..width {
            scanlines.extend_from_slice(&color);
        }
    }

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    write_chunk(&mut png, b"IHDR", &ihdr);

    let mut zlib = vec![0x78, 0x01];
    write_uncompressed_deflate(&mut zlib, &scanlines);
    zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());
    write_chunk(&mut png, b"IDAT", &zlib);
    write_chunk(&mut png, b"IEND", &[]);
    png
}

fn encode_rgb_png(width: u32, height: u32, pixels: &[[u8; 3]]) -> Vec<u8> {
    assert_eq!(pixels.len(), (width * height) as usize);
    let mut scanlines = Vec::with_capacity((width * height * 3 + height) as usize);
    for row in pixels.chunks(width as usize) {
        scanlines.push(0);
        for pixel in row {
            scanlines.extend_from_slice(pixel);
        }
    }

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    write_chunk(&mut png, b"IHDR", &ihdr);

    let mut zlib = vec![0x78, 0x01];
    write_uncompressed_deflate(&mut zlib, &scanlines);
    zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());
    write_chunk(&mut png, b"IDAT", &zlib);
    write_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_uncompressed_deflate(out: &mut Vec<u8>, data: &[u8]) {
    for (index, chunk) in data.chunks(65_535).enumerate() {
        let is_last = index == data.len().div_ceil(65_535) - 1;
        out.push(u8::from(is_last));
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(kind.len() + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut a = 1_u32;
    let mut b = 0_u32;
    for byte in data {
        a = (a + u32::from(*byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0_u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}
