// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #464 P2 (`contracts/resource-verify.md`, "`standard-pack build`", "The `package`
//! revision"): the `package` revision a standard-pack bundle declares, computed from its content.
//! `contracts/component-interfaces.md` says it: "A bundle writes `package`: its `max` is the
//! revision its packs need. Give `min` the same value." [`content_revision`] is the highest
//! revision any entry of the zip needs, and 3, the bundle formats of Runtime v0.12.0, when none
//! needs a later one.
//!
//! Fix round 1 (the independent review): the table holds every member, file and value that a row
//! of the `package` table of `component-interfaces.md` names, and every one the register sections
//! it cites, and the B train's sections, put into a `package` revision, each where it stands and
//! under the condition it needs it:
//!
//! - **The root**: the notices directory, 10 (Workflow #444); `goals.json`, 14 (Workflow #455
//!   G-R1 brought it at 12; Workflow #463 V1 fix round 3, the row 14, brought version 2, the one
//!   version the Tools read; 28 since Workflow #455 RR1, the row 28, which brought version 3):
//!   by its presence, as the installer's `place` reads it, whatever version it holds (a version 1
//!   or 2 file is the check's `goal_version_retired`, not the table's); `goal-tables.json`, 28
//!   (Workflow #455 RR1), by its presence the same way, and 32 (Workflow #455 RR4a, register
//!   §1.546) when its document writes the member `names`, read from its bytes by the contract
//!   crate's `goal_tables_package_revision`, as `pack-catalog.json`'s version is;
//!   `interrupts.json`'s `limit_cause` and `result`, 6 (Workflow #411 B43, UPD-1a), an entry
//!   without handlers or with the `result` `environment_reset`, 19 (Workflow #463 INT-1), and an
//!   entry with the `result` `person_required`, 41 (#479 PERSON), and an entry with the `result`
//!   `maintenance`, 44 (MAINT-HOLD);
//!   `pack-catalog.json`, 16 (Workflow #477 PC-1 fix round 1), by its presence, and 24 when it is
//!   of version 2 (Workflow #477 CV-1, register §1.507: the contract crate's
//!   `catalog_package_revision`). The game root's tables need none (row 6: no member of a pack
//!   reads them).
//! - **A pack's loading copy** (`resources/loading.json`, `resources/loading/`), 6 (Workflow #407
//!   LOAD-1).
//! - **A member of a pack's file** ([`ROWS`]), read as JSON: of `control.json`, of a task file
//!   (`resources/operations/<task>/task.json`), of a selection-policy document
//!   (`resources/operations/<task>/policies/<name>.json`) or of the navigation projection
//!   (`resources/navigation/`), by its name, the member that holds it and, where the row says,
//!   the value it holds, the task schema of its file or the pack's execution mode; and a
//!   `repeated_anchor` layout whose anchor is a template target of its pack that declares a mask
//!   or scales, an `anchors[]` or `verify_templates[]` entry of any task file of the pack, as the
//!   parser resolves the anchor (fix round 2: [`masked_templates`], [`layout_anchor_masked`]).
//!   Revisions 13 and 14 (Workflow #463 K1 and V1, after the train 0.12.61a): an operation's
//!   `select` in a `linear_steps` pack, 13, read where the kernel's admission reads it; a pack's
//!   `control.json` `variables`, 14, read as `place` reads it. Revision 17 (Workflow #463 KP-1
//!   fix round 1): an operation's `key` in a `linear_steps` pack, a key step, read where the
//!   kernel's admission reads it.
//! - **A `linear_steps` package's ending page**, 15 (Workflow #463 K2, after the train 0.12.61c;
//!   Workflow #464 P2b): a terminal page of the `scheduling_outcome` of the pack's entry task that
//!   is none of its target pages and none of its `on_empty` pages, read from the pack's
//!   `control.json` and its entry task file together, as the kernel's `declares_linear_endings`
//!   reads the admitted package ([`declares_linear_ending`]).
//! - **A select step's scan without an end**, 18 (Workflow #463 K-c, register §1.454; S2-9b,
//!   §1.458): a member left out, which no row of [`ROWS`] can find, so read on its own
//!   ([`scan_without_end`]).
//! - **A `repeated_anchor` layout's shared read**, 20 (Workflow #463 SEL-2L, register §1.480): a
//!   task file's candidate layout of the kind `repeated_anchor` that declares `shared_ocr`, a
//!   member a row finds only beside its layout's `kind`, so read on its own
//!   ([`anchored_shared_read`]).
//! - **The lines of a shared read's name boxes**, 21 (Workflow #463 SEL-GRID G2, register §1.491):
//!   a task file's `shared_ocr` that declares `lines`, of a layout of either kind, a row of
//!   [`ROWS`].
//! - **A `linear_steps` task's list reading**, 22 (Workflow #428 S168-LK, register §1.500): an
//!   operation's `read_list` in a `linear_steps` pack, read where the kernel's admission reads it,
//!   as revisions 13 and 17 read a select step and a key step; a page-graph list reading keeps
//!   revision 8.
//! - **Variables beside an irreversible capability**, 23 (Workflow #455 G-SLx, register §1.501):
//!   a pack's `control.json` that declares `variables` beside a `provides` entry marking its
//!   capability irreversible, two members of one file, so read on its own
//!   ([`variables_beside_irreversible`]).
//! - **A `linear_steps` press step's count**, 25 (Workflow #477 LR-1, register §1.513): an
//!   operation's `presses` in a `linear_steps` pack, read where the kernel's admission reads it,
//!   as revisions 13, 17 and 22 read a select step, a key step and a list reading, a row of
//!   [`ROWS`].
//! - **A variable a rule gives**, 26 (Workflow #455 TK-1, register §1.532): the member `given_by`
//!   of an entry of a pack's `control.json` `variables`, whatever it holds, a row of [`ROWS`].
//! - **A list reading of the wanted keys only**, 27 (Workflow #503 LIST-A, register §1.533): the
//!   member `others` of an operation's `read_list`, in a pack of either mode, a row of [`ROWS`].
//! - **A `repeated_anchor` layout's picture pool**, 29 (Workflow #503 LIST-B, register §1.536):
//!   the member `identity_templates` of a candidate layout and the member `region` of a layout's
//!   feature, whatever they hold, in a pack of either mode, two rows of [`ROWS`].
//! - **A scan's end that must also be stationary**, 30 (Workflow #503 LIST-C, register §1.541):
//!   the member `require_stationary` of a scan's `end`, of a select step or of a list reading,
//!   whatever it holds, in a pack of either mode, a row of [`ROWS`].
//! - **A layout's own budget of evaluations**, 31 (Workflow #503 LIST-D, register §1.544): the
//!   member `provider_evaluations` of a candidate layout of either kind, whatever it holds, in a
//!   pack of either mode, a row of [`ROWS`].
//! - **A `linear_steps` task's loop**, 33 (Workflow #506 S1, register §1.564): the member `loop`
//!   of a task file, whatever it holds, in a `linear_steps` pack, read where the kernel's admission
//!   reads it, a row of [`ROWS`].
//! - **The readings of a loop's round**, 34 (Workflow #506 S2, register §1.570): the member `reads`
//!   of a task file's `loop`, whatever it holds, in a `linear_steps` pack, a row of [`ROWS`].
//! - **What stands for a reading's number**, 35 (Workflow #506 S5, register §1.571): the member
//!   `words` of a dictionary, `dictionary` of a feature's `integer`, and `when_seen` of a reading
//!   mark and of a feature's `integer`, whatever they hold, in a pack of either mode, four rows of
//!   [`ROWS`].
//! - **A press of a dialog's maximum**, 36 (Workflow #506 S4, register §1.572): the member
//!   `maximum` of an operation's `presses`, whatever it holds, in a `linear_steps` pack, a row of
//!   [`ROWS`].
//! - **A scan that seeks its page**, 37 (Workflow #500 SEEK): the member `seek` of a scan's
//!   `page_order`, whatever it holds, in a pack of either mode, a row of [`ROWS`].
//! - **A select step that passes over a name out of its dictionary**, 38 (Workflow #482 K1-S1):
//!   the member `others` of an operation's `select`, whatever it holds, in a pack of either mode, a
//!   row of [`ROWS`].
//! - **A list reading that writes how many it passed over, or must be read whole**, 39 (Workflow
//!   #482 K1-L and 6b): the members `passed_over_fact_key` and `on_unresolved` of an operation's
//!   `read_list`, whatever they hold, in a pack of either mode, two rows of [`ROWS`].
//! - **A second key for a passed-over end**, 39 (Workflow #482 K1-S2): the member
//!   `passed_over_key` of a select step's `on_empty` and the member `uncertain` of a
//!   `scheduling_outcome` mapping, whatever they hold, in a pack of either mode, two rows of
//!   [`ROWS`].
//! - **A loop's select `first` that declares `on_empty`**, 40 (Workflow #482 LOOP-EMPTY): the
//!   `on_empty` of the `select` of the operation a task file's `loop` names as its `first`, in a
//!   `linear_steps` pack, members of an existing select step that no row of [`ROWS`] can tell
//!   apart, so read on its own ([`loop_opens_with_on_empty`]).
//! - **A server's application per device system**, 41 (Workflow #479 APP-SYS): the root's
//!   `applications.json` whose entry of a server writes `system_application_ids`, whatever it
//!   holds, read from its bytes by the contract crate's `applications_write_system_ids`, as
//!   `pack-catalog.json`'s version is; a table without the member needs nothing.
//! - **A seek's drag within its sought page**, 42: the member `within_page` of a scan's `seek`,
//!   whatever it holds, in a pack of either mode, a row of [`ROWS`].
//! - **A band of one line of a shared read's name boxes**, 42 (OCR-BAND): the member `band_height`
//!   of a `shared_ocr`'s `lines`, whatever it holds, in a pack of either mode, a row of [`ROWS`];
//!   lines without it keep row 21's revision.
//! - **A select step's own `expect_identity` in a step plan**, 43 (LINEAR-IDENTITY): an operation
//!   of a task file whose `select` holds an object and whose `expect_after.expect_identity` names
//!   the operation itself (`choice_of` its `id`), in a `linear_steps` pack, members of a page
//!   graph's `expect_identity` that no row of [`ROWS`] can tell apart, so read on its own
//!   ([`select_reads_its_own_identity`]); one on any other step, and a page-graph pack's, keep
//!   their revision.
//! - **A `linear_steps` task's block gone through again**, 45 (LINEAR-AGAIN): the member `again`
//!   of a task file, whatever it holds, in a `linear_steps` pack, read where the kernel's admission
//!   reads it, a row of [`ROWS`].
//! - **A list that only warns when it gives no reading**, 46 (READ-LOUD): the word `warn` of a list
//!   reading's `on_unresolved`, and a field list's `on_unresolved`, whatever it holds, in a pack of
//!   either mode, two rows of [`ROWS`].
//! - **A `linear_steps` external step**, 47 (Workflow #501 S3): the member `external` of an
//!   operation, whatever it holds, in a `linear_steps` pack, read where the kernel's admission
//!   reads it, as revisions 17 and 22 read a key step and a list reading, a row of [`ROWS`].
//! - **An OCR region between two templates**, 48: the word `between_templates` of a region's
//!   `mode`, in a pack of either mode, a row of [`ROWS`]; a region of another mode keeps its
//!   revision.
//! - **A box's display anchor**, 49 (Workflow #522 S4b): the member `display_anchor` anywhere in a
//!   task file (a recognition target's or its colour check's), whatever it holds, in a pack of
//!   either mode, a row of [`ROWS`]; a task file without it keeps its revision.
//! - **A select step that stays on its page in a step plan**, 50 (Workflow #463 SELECT-STAY): an
//!   operation of a task file whose `select` holds an object and whose every declared destination
//!   (`to`, `expect_after.page_id`) names its `from`, in a `linear_steps` pack, members of any
//!   select step that no row of [`ROWS`] can tell apart, so read on its own
//!   ([`select_stays_on_its_page`]); a select step that leads to another page, and a page-graph
//!   pack's, keep their revision.
//! - **An input's own display anchor**, 51 (Workflow #522 S4d): the member `display_anchor` of a
//!   click (a task operation's, a navigation edge's, a page operation's or a control point's), and
//!   the member `click_display_anchor` anywhere in a task file (a recognition target's), whatever
//!   they hold, in a pack of either mode, two rows of [`ROWS`]; a pack without them keeps its
//!   revision.
//! - **A drag's pause written as a range**, 52 (the coordinator's work order of 12-20): the member
//!   `pause_ms` of a scan's `advance`, `reposition` or a seek's `within_page` holding an object, in
//!   a pack of either mode, three rows of [`ROWS`]; a pause written as a whole number keeps its
//!   revision.
//! - **The game's realtime declaration**, 53 (Realtime S1): `realtime.json` at the root, by its
//!   presence, as the installer's `place` reads it, whatever it holds (what it declares is `package
//!   bundle --realtime`'s check, not the table's).
//! - **A task's bookings**, 54 (Workflow #522 BOOK-B2): the member `resource_bookings` of a task
//!   file, whatever it holds, in a pack of either mode, a row of [`ROWS`]; a task file without it
//!   keeps its revision.
//! - **A candidate layout's display anchor**, 55 (Workflow #522 S4e): the member `display_anchor` of
//!   an element of a task file's `candidate_layouts`, whatever it holds, in a pack of either mode,
//!   a row of [`ROWS`] (row 49's, which counts the name anywhere in a task file, gives it 49
//!   alone); a pack without it keeps its revision.
//! - **The game's calibration declaration**, 56 (Workflow #522 C2a; revision 55 is another
//!   slice's): `display-calibration.json` at the root, by its presence, as the installer's `place`
//!   reads it, whatever it holds (what it declares is `package bundle --display-calibration`'s
//!   check, not the table's).
//! - **What a run may do on a screen no page is recognised on**, 57 (the owner's direction of
//!   12-25): the member `unknown_screen` of the root's `interrupts.json` itself, whatever it holds, a
//!   row of [`ROWS`]; a file without it keeps its revision.
//! - **The share of an area's pixels near a few colors**, 58 (the coordinator's rulings of 12-26):
//!   the member `share` of an entry of a task file's `color_probes`, whatever it holds, in a pack of
//!   either mode, a row of [`ROWS`]; a pack without it keeps its revision.
//! - **A standby package**, 59 (Workflow #526 standby): the use `standby` of a `maintenance` entry of
//!   the root's `bundle.json`, read from its bytes by the contract crate's one reading
//!   ([`bundle_names_standby`]); a bundle that registers none keeps its revision.
//! - **The suppression of a layout's instance rectangles**, 60 (since 0.12.206): the member
//!   `instance_suppress_iou_milli` of an element of a task file's `candidate_layouts`, whatever it
//!   holds, in a pack of either mode, a row of [`ROWS`]; a pack without it keeps its revision.
//!
//! Any other file needs nothing here, and so does a JSON file that does not read (the format step
//! refuses it). A feature that adds a `package` revision adds its row here, in its own slice.

use super::bundle::PACKAGE_REVISION;
use actingcommand_contract::{
    DISPLAY_CALIBRATION_PACKAGE_REVISION, GIVEN_BY_MEMBER, GIVEN_BY_PACKAGE_REVISION,
    GOALS_PACKAGE_REVISION, NOTICES_PACKAGE_REVISION, REALTIME_PACKAGE_REVISION,
    STANDARD_PACK_APPLICATIONS_FILE, STANDARD_PACK_BUNDLE_FILE, STANDARD_PACK_CATALOG_FILE,
    STANDARD_PACK_DISPLAY_CALIBRATION_FILE, STANDARD_PACK_GOAL_TABLES_FILE,
    STANDARD_PACK_GOALS_FILE, STANDARD_PACK_INTERRUPTS_FILE, STANDARD_PACK_REALTIME_FILE,
    STANDBY_PACKAGE_REVISION, SYSTEM_APPLICATION_IDS_PACKAGE_REVISION, TaskSchema,
    VARIABLES_PACKAGE_REVISION, applications_write_system_ids, bundle_names_standby,
    catalog_package_revision, goal_tables_package_revision, notice_relative_path,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The directory of a bundle's packs, `packs/<package_id>/`.
const PACKS_PREFIX: &str = "packs/";
/// A pack's control file.
const CONTROL_FILE: &str = "control.json";
/// Workflow #407 LOAD-1: a pack's loading copy, its file and the directory of its templates.
const LOADING_COPY_FILE: &str = "resources/loading.json";
const LOADING_COPY_PREFIX: &str = "resources/loading/";
/// A pack's task directories, `resources/operations/<task>/`, each with its `task.json` and its
/// task-local selection-policy documents `policies/<name>.json`.
const OPERATIONS_PREFIX: &str = "resources/operations/";
const TASK_FILE: &str = "task.json";
const POLICIES_PREFIX: &str = "policies/";
/// A pack's navigation projection, `resources/navigation/<game>.<server>.projection.json`.
const NAVIGATION_PREFIX: &str = "resources/navigation/";
const JSON_SUFFIX: &str = ".json";
/// The member of a task file that names its task schema.
const SCHEMA_VERSION: &str = "schema_version";
/// The member of a value that names its type.
const TYPE_MEMBER: &str = "type";
/// The member of `control.json` that names the pack's execution mode, and the mode of a
/// `linear_steps` pack.
const EXECUTION_MODE: &str = "execution_mode";
const LINEAR_STEPS: &str = "linear_steps";
/// Revision 6: a pack's loading copy (Workflow #407 LOAD-1).
const LOADING_COPY_REVISION: u64 = 6;
/// Revision 7: a `repeated_anchor` layout whose anchor declares a mask or scales (Workflow #404
/// FS-1).
const LAYOUT_ANCHOR_REVISION: u64 = 7;
/// The members of an `anchors[]` or `verify_templates[]` entry that declare a mask (`maskRange` is
/// the template's other spelling of `mask`) or scales.
const ANCHOR_MASK_MEMBERS: [&str; 3] = ["mask", "maskRange", "scales"];
/// Fix round 2: the lists of a task file whose entries derive the pack's template targets, each
/// with the prefix of the target id an entry derives from its `id`: an `anchors[]` entry derives
/// `page/<id>` (pack-containment's `anchor_target_id`), a `verify_templates[]` entry `<id>`.
const TEMPLATE_LISTS: [(&str, &str); 2] = [("anchors", "page/"), ("verify_templates", "")];
const BYTE_ORDER_MARK: &[u8] = b"\xEF\xBB\xBF";
/// Revision 15: a `linear_steps` package's ending page (Workflow #463 K2).
const LINEAR_ENDINGS_REVISION: u64 = 15;
/// The members revision 15 reads: of `control.json`, the game and the entry task; of the entry
/// task file, its target page, its operations with the `from` page and the `select` with its
/// `on_empty`, and its scheduling outcome's mappings with their terminal pages.
const GAME: &str = "game";
const ENTRY_TASK_ID: &str = "entry_task_id";
const TARGET_PAGE: &str = "target_page";
const OPERATIONS: &str = "operations";
const FROM: &str = "from";
const SELECT: &str = "select";
const ON_EMPTY: &str = "on_empty";
const SCHEDULING_OUTCOME: &str = "scheduling_outcome";
const MAPPINGS: &str = "mappings";
const TERMINAL_PAGES: &str = "terminal_pages";
/// Revision 18: a select step's scan that declares no end (Workflow #463 K-c, S2-9b), and the
/// members it reads: an operation's `select`, its `scan`, the scan's `end`.
const SCAN_WITHOUT_END_REVISION: u64 = 18;
const SCAN: &str = "scan";
const END: &str = "end";
/// Revision 20: a `repeated_anchor` layout's shared read (Workflow #463 SEL-2L), and the members
/// it reads: a task file's `candidate_layouts`, a layout's `kind` with the value
/// `repeated_anchor`, and its `shared_ocr`; revision 7's masked anchor ([`layout_anchor_masked`])
/// reads `candidate_layouts`, `kind` and the value `repeated_anchor` by the same constants, and
/// not `shared_ocr`.
const ANCHORED_SHARED_READ_REVISION: u64 = 20;
/// Revision 21: the lines of a shared read's name boxes (Workflow #463 SEL-GRID G2), the member
/// `lines` of a `shared_ocr` (a row of [`ROWS`]).
const SHARED_LINES_REVISION: u64 = 21;
/// Revision 23: a pack's variables beside a capability its own `provides` marks irreversible
/// (Workflow #455 G-SLx), and the members it reads: `control.json`'s `variables` and `provides`,
/// and a `provides` entry's `irreversible`.
const IRREVERSIBLE_VARIABLES_REVISION: u64 = 23;
/// Revision 25: a `linear_steps` press step's count (Workflow #477 LR-1), the member `presses` of
/// an operation (a row of [`ROWS`]).
const PRESSES_REVISION: u64 = 25;
/// Revision 27: a list reading that wants only its declared keys (Workflow #503 LIST-A), the
/// member `others` of an operation's `read_list` (a row of [`ROWS`]).
const LIST_OTHERS_REVISION: u64 = 27;
/// Revision 29: a `repeated_anchor` layout's picture pool (Workflow #503 LIST-B), the members
/// `identity_templates` of a candidate layout and `region` of a layout's feature (two rows of
/// [`ROWS`]).
const LAYOUT_POOL_REVISION: u64 = 29;
/// Revision 30: a scan's end that must also be stationary (Workflow #503 LIST-C), the member
/// `require_stationary` of a scan's `end` (a row of [`ROWS`]).
const STATIONARY_END_REVISION: u64 = 30;
/// Revision 31: a layout's own budget of OCR and NN evaluations (Workflow #503 LIST-D), the member
/// `provider_evaluations` of a candidate layout (a row of [`ROWS`]).
const LAYOUT_EVALUATIONS_REVISION: u64 = 31;
/// Revision 33: a `linear_steps` task's bounded loop (Workflow #506 S1), the member `loop` of a
/// task file (a row of [`ROWS`]).
const LOOP_REVISION: u64 = 33;
/// Revision 34: the readings a loop's round reads for the selects of its body (Workflow #506 S2),
/// the member `reads` of a task file's `loop` (a row of [`ROWS`]).
const LOOP_READS_REVISION: u64 = 34;
/// Revision 35: what stands for a reading's number (Workflow #506 S5), the members `words` of a
/// dictionary, `dictionary` of a layout feature's `integer`, and `when_seen` of a reading mark and
/// of a feature's `integer` (four rows of [`ROWS`]).
const STAND_IN_REVISION: u64 = 35;
/// Revision 36: a press step that presses a dialog's maximum (Workflow #506 S4), the member
/// `maximum` of an operation's `presses` (a row of [`ROWS`]).
const MAXIMUM_PRESS_REVISION: u64 = 36;
/// Revision 37: a select step's scan that seeks its page by a variable (Workflow #500 SEEK), the
/// member `seek` of a page-flip advance's `page_order` (a row of [`ROWS`]).
const SEEK_REVISION: u64 = 37;
/// Revision 38: a select step that passes over a name out of its dictionary (Workflow #482
/// K1-S1), the member `others` of an operation's `select` (a row of [`ROWS`]).
const SELECT_OTHERS_REVISION: u64 = 38;
/// Revision 39: a list reading that writes how many positions it passed over, or whose list must
/// be read whole (Workflow #482 K1-L and 6b), the members `passed_over_fact_key` and
/// `on_unresolved` of an operation's `read_list` (two rows of [`ROWS`]).
const LIST_PASSED_OVER_REVISION: u64 = 39;
/// Revision 39: a select step's second key for a passed-over end (Workflow #482 K1-S2), the member
/// `passed_over_key` of its `on_empty` and the member `uncertain` of a mapping (two rows of
/// [`ROWS`]).
const PASSED_OVER_END_REVISION: u64 = 39;
/// Revision 40: a loop's select `first` that declares `on_empty` (Workflow #482 LOOP-EMPTY), and
/// the members it reads: a task file's `loop` with its `first`, and an operation's `id` (beside
/// [`OPERATIONS`], [`SELECT`] and [`ON_EMPTY`]).
const LOOP_ON_EMPTY_REVISION: u64 = 40;
/// Revision 41: an `interrupts.json` entry whose `result` is `person_required` (#479 PERSON), a
/// row of [`ROWS`].
const PERSON_REQUIRED_REVISION: u64 = 41;
/// Revision 42: a seek's drag within its sought page, the member `within_page` of a scan's `seek`
/// (a row of [`ROWS`]).
const WITHIN_PAGE_REVISION: u64 = 42;
/// Revision 42: a band of one line of a shared read's name boxes (OCR-BAND), the member
/// `band_height` of a shared read's `lines` (a row of [`ROWS`]).
const LINE_BAND_REVISION: u64 = 42;
/// Revision 44: an `interrupts.json` entry whose `result` is `maintenance` (MAINT-HOLD), a row of
/// [`ROWS`].
const MAINTENANCE_REVISION: u64 = 44;
/// Revision 45: a `linear_steps` task's block gone through again when its round did not take
/// (LINEAR-AGAIN), the member `again` of a task file (a row of [`ROWS`]).
const AGAIN_REVISION: u64 = 45;
/// Revision 46: a list that only warns when it gives no reading (READ-LOUD), the word `warn` of an
/// operation's `read_list.on_unresolved` and the member `on_unresolved` of a field list (two rows
/// of [`ROWS`]).
const READ_LOUD_REVISION: u64 = 46;
/// Revision 47: a `linear_steps` external step (Workflow #501 S3), the member `external` of an
/// operation (a row of [`ROWS`]).
const EXTERNAL_REVISION: u64 = 47;
/// Revision 48: an OCR target's region between two templates, the word `between_templates` of a
/// region's `mode` (a row of [`ROWS`]).
const BETWEEN_TEMPLATES_REVISION: u64 = 48;
/// Revision 49: a box's display anchor (Workflow #522 S4b), the member `display_anchor` of a
/// recognition target of a task file or of its colour check (a row of [`ROWS`]).
const DISPLAY_ANCHOR_REVISION: u64 = 49;
/// Revision 51: an input's own display anchor (Workflow #522 S4d), the member `display_anchor` of a
/// click (an operation's, a navigation edge's, a page operation's or a control point's) and the
/// member `click_display_anchor` of a recognition target of a task file (two rows of [`ROWS`]).
const INPUT_ANCHOR_REVISION: u64 = 51;
/// Revision 52: a scan's drag whose pause is written as a range (the coordinator's work order of
/// 12-20), the member `pause_ms` holding an object in a scan's `advance`, `reposition` or a seek's
/// `within_page` (three rows of [`ROWS`]).
const PAUSE_RANGE_REVISION: u64 = 52;
/// Revision 54: a task's bookings (Workflow #522 BOOK-B2), the member `resource_bookings` of a task
/// file (a row of [`ROWS`]).
const BOOKINGS_REVISION: u64 = 54;
/// Revision 55: a candidate layout's display anchor (Workflow #522 S4e), the member
/// `display_anchor` of a task file's candidate layout (a row of [`ROWS`]).
const LAYOUT_DISPLAY_ANCHOR_REVISION: u64 = 55;
/// Revision 57: what a run may do on a screen no page is recognised on (the owner's direction of
/// 12-25), the member `unknown_screen` of `interrupts.json` (a row of [`ROWS`]).
const UNKNOWN_SCREEN_REVISION: u64 = 57;
/// Revision 58: the share of an area's pixels near a few colors (the coordinator's rulings of
/// 12-26), the member `share` of a task file's color probe (a row of [`ROWS`]).
const COLOR_SHARE_REVISION: u64 = 58;
/// Revision 60: the suppression of a `repeated_anchor` layout's instance rectangles (since 0.12.206),
/// the member `instance_suppress_iou_milli` of a task file's candidate layout (a row of [`ROWS`]).
const LAYOUT_INSTANCE_SUPPRESS_REVISION: u64 = 60;
/// The member of a scan's drag that declares its pause.
const PAUSE_MS: &str = "pause_ms";
/// Revision 43: a select step's own `expect_identity` in a `linear_steps` pack (LINEAR-IDENTITY),
/// and the members it reads: an operation's `expect_after`, its `expect_identity` and that one's
/// `choice_of` (beside [`OPERATIONS`], [`SELECT`] and [`OPERATION_ID`]).
const LINEAR_OWN_IDENTITY_REVISION: u64 = 43;
/// Revision 50: a select step that stays on its page in a `linear_steps` pack (Workflow #463
/// SELECT-STAY), and the members it reads: an operation's `to` and its `expect_after.page_id`, and
/// the task file's `game` (beside [`OPERATIONS`], [`SELECT`], [`FROM`] and [`EXPECT_AFTER`]).
const SELECT_STAY_REVISION: u64 = 50;
const TO: &str = "to";
const PAGE_ID: &str = "page_id";
const EXPECT_AFTER: &str = "expect_after";
const EXPECT_IDENTITY: &str = "expect_identity";
const CHOICE_OF: &str = "choice_of";
const LOOP: &str = "loop";
const LOOP_FIRST: &str = "first";
const OPERATION_ID: &str = "id";
const VARIABLES: &str = "variables";
const PROVIDES: &str = "provides";
const IRREVERSIBLE: &str = "irreversible";
const CANDIDATE_LAYOUTS: &str = "candidate_layouts";
const KIND: &str = "kind";
const REPEATED_ANCHOR: &str = "repeated_anchor";
const SHARED_OCR: &str = "shared_ocr";

/// The file a row's member stands in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum File {
    /// A pack's `control.json`.
    Control,
    /// A pack's task file, `resources/operations/<task>/task.json`.
    Task,
    /// A selection-policy document, `resources/operations/<task>/policies/<name>.json`.
    Policy,
    /// A pack's navigation projection, below `resources/navigation/`.
    Navigation,
    /// The game root's `interrupts.json`.
    Interrupts,
}

const CONTROL: &[File] = &[File::Control];
const TASK: &[File] = &[File::Task];
const POLICY: &[File] = &[File::Policy];
const INTERRUPTS: &[File] = &[File::Interrupts];
/// A click: a task operation's or a page operation's, or a navigation edge's.
const CLICKS: &[File] = &[File::Task, File::Navigation];
/// A stage of a phased route: a task's `phases[]`, or a `Lab-1y.control.v2` control's.
const PHASES: &[File] = &[File::Task, File::Control];

/// Where a row's member stands in its file.
#[derive(Clone, Copy)]
enum Place {
    /// A member of the document itself.
    Top,
    /// A member of an object that the member of this name holds, itself or as an element of its
    /// array.
    Under(&'static str),
    /// As [`Place::Under`], in an object whose member `type` holds `of_type`.
    UnderTyped {
        holder: &'static str,
        of_type: &'static str,
    },
    /// Wherever it stands in its file.
    Anywhere,
}

/// What a row's member must hold.
#[derive(Clone, Copy)]
enum Holds {
    Anything,
    /// This text.
    Text(&'static str),
    /// An object.
    Object,
    /// Workflow #463 INT-1: an array with no element.
    EmptyArray,
}

/// When a row's member needs its revision.
#[derive(Clone, Copy)]
enum Condition {
    Always,
    /// Only in a task file of this task schema.
    Schema(TaskSchema),
    /// Only in a pack whose `control.json` names the execution mode `linear_steps`.
    LinearSteps,
}

/// One member of a file of the bundle that needs a `package` revision above 3.
#[derive(Clone, Copy)]
struct Row {
    files: &'static [File],
    name: &'static str,
    place: Place,
    holds: Holds,
    condition: Condition,
    revision: u64,
}

const fn row(files: &'static [File], name: &'static str, place: Place, revision: u64) -> Row {
    Row {
        files,
        name,
        place,
        holds: Holds::Anything,
        condition: Condition::Always,
        revision,
    }
}

const fn holding(
    files: &'static [File],
    name: &'static str,
    place: Place,
    holds: Holds,
    revision: u64,
) -> Row {
    Row {
        files,
        name,
        place,
        holds,
        condition: Condition::Always,
        revision,
    }
}

const fn when(
    files: &'static [File],
    name: &'static str,
    place: Place,
    condition: Condition,
    revision: u64,
) -> Row {
    Row {
        files,
        name,
        place,
        holds: Holds::Anything,
        condition,
        revision,
    }
}

/// The members of the bundle's files that the `package` rows 4 to 11, 13, 14, 17, (Workflow #463
/// INT-1) 19, (Workflow #463 SEL-GRID G2) 21, (Workflow #428 S168-LK) 22, (Workflow #477 LR-1) 25,
/// (Workflow #455 TK-1) 26, (Workflow #503 LIST-A) 27, (Workflow #503 LIST-B) 29, (Workflow #503
/// LIST-C) 30, (Workflow #503 LIST-D) 31, (Workflow #506 S1) 33, (Workflow #506 S2) 34 and
/// (Workflow #506 S5) 35, and (Workflow #506 S4) 36, and (Workflow #500 SEEK) 37, and (Workflow
/// #482 K1-S1) 38, and (Workflow #482 K1-L and 6b, and K1-S2) 39, and (#479 PERSON) 41, and (the
/// drag within a sought page, and OCR-BAND) 42, and (MAINT-HOLD) 44, and (LINEAR-AGAIN) 45, and
/// (READ-LOUD) 46, and (Workflow #501 S3) 47, and (an OCR region between two templates) 48, and
/// (Workflow #522 S4b) 49, and (Workflow #522 S4d) 51, and (a drag's pause written as a range) 52,
/// and (Workflow #522 BOOK-B2) 54, and (Workflow #522 S4e) 55, and (the owner's direction of 12-25)
/// 57, and (the share of an area's pixels) 58, and (the suppression of a layout's instance
/// rectangles) 60, and the register sections they cite, and the B train's sections, put into a revision: each
/// with its file, its place, what it holds, its condition and its revision
/// (`contracts/resource-verify.md`, "The `package` revision", lists them with their sources).
const ROWS: [Row; 90] = [
    // 4, Workflow #411 B15 (register §1.110 B15-10, §1.111): a `scheduling_outcome` mapping's
    // `remedy`, `control.json`'s `provides`.
    row(TASK, "remedy", Place::Under("mappings"), 4),
    row(CONTROL, "provides", Place::Top, 4),
    // 5, Workflow #406 T3 (§1.137): the click `single_touch_path_drag_v1`.
    holding(
        CLICKS,
        "kind",
        Place::Anywhere,
        Holds::Text("single_touch_path_drag_v1"),
        5,
    ),
    // 6, Workflow #357 DB-2 (§1.65 TB6, §1.244): a selection document's `tables` and the value
    // source `table`.
    row(POLICY, "tables", Place::Top, 6),
    holding(POLICY, "source", Place::Anywhere, Holds::Text("table"), 6),
    // 6, Workflow #428 OCR-SCALE-1 (§1.251 OS-1): `post_admission_ocr` of a task schema `0.9`
    // task; a `0.7` and a `0.8` task must write it and keep their revision.
    when(
        TASK,
        "post_admission_ocr",
        Place::Top,
        Condition::Schema(TaskSchema::V0_9),
        6,
    ),
    // 6, ACT-4 (§1.254 AC4-1): a step's `expect_after.target_present` and `target_gone`.
    row(TASK, "target_present", Place::Under("expect_after"), 6),
    row(TASK, "target_gone", Place::Under("expect_after"), 6),
    // 6, Workflow #407 LOAD-2 (§1.258 LD2-1): a step's `expect_after.loading`.
    row(TASK, "loading", Place::Under("expect_after"), 6),
    // 6, Workflow #411 A35-S3 (§1.176 S3-2) and LOAD-2 (LD2-2): a step's `expect_after.wait_page`.
    row(TASK, "wait_page", Place::Under("expect_after"), 6),
    // 6, Workflow #411 BT-B2 (§1.146): the gate predicate `integer_compare`; `ocr_integer`'s
    // `integer.part`.
    holding(
        POLICY,
        "kind",
        Place::Anywhere,
        Holds::Text("integer_compare"),
        6,
    ),
    row(TASK, "part", Place::Under("integer"), 6),
    // 6, Workflow #411 BT-B3 (§1.149): `alternatives` of a color probe and of a `color_check`.
    row(TASK, "alternatives", Place::Under("color_probes"), 6),
    row(TASK, "alternatives", Place::Under("color_check"), 6),
    // 6, Workflow #411 A35-S1 (§1.152 B37-1): a mapping's `busy`.
    row(TASK, "busy", Place::Under("mappings"), 6),
    // 6, Workflow #411 BT-B5 (§1.154 B5-1, B14-1): a stage's `end_pages` and `entry_pages`.
    row(PHASES, "end_pages", Place::Under("phases"), 6),
    row(PHASES, "entry_pages", Place::Under("phases"), 6),
    // 6, Workflow #411 BT-B12 (§1.155 B12-1, B12-4): the input recheck `still_frames`, and an
    // input recheck of any kind in a `linear_steps` pack.
    holding(
        TASK,
        "kind",
        Place::Under("input_recheck"),
        Holds::Text("still_frames"),
        6,
    ),
    when(
        TASK,
        "input_recheck",
        Place::Under("operations"),
        Condition::LinearSteps,
        6,
    ),
    // 6, Workflow #411 BT-B1 (§1.163 B1-1, B1-2): an `unsigned_integer` value's `dictionary`,
    // and the `agreement` of a value-test side and of a reading mark.
    row(
        TASK,
        "dictionary",
        Place::UnderTyped {
            holder: "value",
            of_type: "unsigned_integer",
        },
        6,
    ),
    row(TASK, "agreement", Place::Under("left"), 6),
    row(TASK, "agreement", Place::Under("right"), 6),
    row(TASK, "agreement", Place::Under("resource_readings"), 6),
    // 6, Workflow #411 BT-KEY (§1.164 KEY-1, KEY-2): an operation's `max_runs` and `on_max_runs`,
    // and its keyed `on_guard_refused` (an object; the text `next_candidate` is older).
    row(TASK, "max_runs", Place::Under("operations"), 6),
    row(TASK, "on_max_runs", Place::Under("operations"), 6),
    holding(
        TASK,
        "on_guard_refused",
        Place::Under("operations"),
        Holds::Object,
        6,
    ),
    // 6, Workflow #411 BT-B13 (§1.165): a template target's `luma_floor`.
    row(TASK, "luma_floor", Place::Under("anchors"), 6),
    row(TASK, "luma_floor", Place::Under("verify_templates"), 6),
    // 6, Workflow #411 BT-B4 (§1.166 B4-1): a select step's `confirm`, whatever it holds.
    row(TASK, "confirm", Place::Under("select"), 6),
    // 6, Workflow #411 A35-S3 (§1.176 S3-1): an operation's `wait`.
    row(TASK, "wait", Place::Under("operations"), 6),
    // 6, SCH-M CF-2 (§1.181 CF2-1): a reading mark's value of type `timestamp_ms`.
    holding(
        TASK,
        "type",
        Place::Under("value"),
        Holds::Text("timestamp_ms"),
        6,
    ),
    // 6, Workflow #411 B43 (§1.203 B43-1): an `interrupts.json` entry's `limit_cause`.
    row(INTERRUPTS, "limit_cause", Place::Under("interrupts"), 6),
    // 6, STORE-FG-1 (§1.207 SF-1): `control.json`'s `store_update`.
    row(CONTROL, "store_update", Place::Top, 6),
    // 6, CFL-2 (§1.208 CFL2-1): `preprocess` of an OCR target and of a shared read.
    row(TASK, "preprocess", Place::Under("ocr_targets"), 6),
    row(TASK, "preprocess", Place::Under("shared_ocr"), 6),
    // 6, UPD-1a (§1.215 UPD-1): an `interrupts.json` entry's `result`.
    row(INTERRUPTS, "result", Place::Under("interrupts"), 6),
    // 7, Workflow #404 FS-2 (§1.283 FS2-1): the feature value `anchor_milli`; FS-3 (§1.284
    // FS3-1): a select step's `confirm: "track"` and its `track_px` (and FS-1, §1.282 FS1-3:
    // [`layout_anchor_masked`]).
    holding(
        TASK,
        "value",
        Place::Under("features"),
        Holds::Text("anchor_milli"),
        7,
    ),
    holding(
        TASK,
        "confirm",
        Place::Under("select"),
        Holds::Text("track"),
        7,
    ),
    row(TASK, "track_px", Place::Under("select"), 7),
    // 8, Workflow #428 S168-4 and S168-5a (§1.291 S168C-1, S168C-5): an operation's `read_list`
    // (the spelling of the kernel's location `read_list`, whose constant this program cannot
    // reach), the value source `table_max_over_list`.
    row(TASK, "read_list", Place::Under("operations"), 8),
    holding(
        POLICY,
        "source",
        Place::Anywhere,
        Holds::Text("table_max_over_list"),
        8,
    ),
    // 9, Workflow #428 S168-LB1b (§1.309 LB1-7, §1.312): `table_max_over_list`'s
    // `lower_bound_column`.
    row(POLICY, "lower_bound_column", Place::Anywhere, 9),
    // 11, Workflow #450 FL-1 (§1.343): a task's `field_lists`.
    row(TASK, "field_lists", Place::Top, 11),
    // 13, Workflow #463 K1 (§1.374; contracts/linear-steps.md, "Select steps"): a select step of a
    // `linear_steps` task, an operation whose effect is `select`, found where the kernel's
    // admission finds it: in a pack whose control's `execution_mode` is `linear_steps`, the member
    // `select` of an element of the task's `operations`, holding the step's declaration, an object
    // (`TaskOperation.select`, an `Option` that an absent member or `null` leaves empty;
    // `TaskProgram::validate_linear` takes `click`, `application` and `select` of
    // `(None, None, Some(_))` as `LinearEffect::Select`). That reader is private to the kernel
    // crate, which this program does not depend on, so the row reads the same member.
    Row {
        files: TASK,
        name: "select",
        place: Place::Under("operations"),
        holds: Holds::Object,
        condition: Condition::LinearSteps,
        revision: 13,
    },
    // 14, Workflow #463 V1 (§1.378; contracts/package-variables.md): a pack's `control.json`
    // declares `variables`, the top-level member present, as the installer's `place` reads it
    // (`check_variables_declared`: `variable_undeclared` below 14); what they declare is the
    // check's.
    row(CONTROL, "variables", Place::Top, VARIABLES_PACKAGE_REVISION),
    // 17, Workflow #463 KP-1 (§1.448, fix round 1; contracts/linear-steps.md, "Key steps"): a key
    // step of a `linear_steps` task, an operation whose effect is `key`, found where the kernel's
    // admission finds it, as row 13 finds a select step: in a pack whose control's
    // `execution_mode` is `linear_steps`, the member `key` of an element of the task's
    // `operations`, holding the step's key, an object (`TaskOperation.key`, an `Option` that an
    // absent member or `null` leaves empty; `TaskProgram::validate_linear` takes `click`,
    // `application`, `select` and `key` of `(None, None, None, Some(_))` as `LinearEffect::Key`).
    // A key in a page-graph task is refused by every build, so it needs nothing here.
    Row {
        files: TASK,
        name: "key",
        place: Place::Under("operations"),
        holds: Holds::Object,
        condition: Condition::LinearSteps,
        revision: 17,
    },
    // 19, Workflow #463 INT-1 (§1.473; contracts/package-reference.md, "Standard package root"):
    // an `interrupts.json` entry that names no handler (`handlers` an empty array, which every
    // Runtime before it refuses, `packages_count`) and the word `environment_reset` of an entry's
    // `result` (which every Runtime before it refuses as `malformed`): either makes the whole game
    // root `standard_pack_root_invalid` there.
    holding(
        INTERRUPTS,
        "handlers",
        Place::Under("interrupts"),
        Holds::EmptyArray,
        19,
    ),
    holding(
        INTERRUPTS,
        "result",
        Place::Under("interrupts"),
        Holds::Text("environment_reset"),
        19,
    ),
    // 21, Workflow #463 SEL-GRID G2 (§1.491; contracts/selection-graph.md, "The lines of a name
    // box"): a layout's shared read that declares `lines`, of either kind, which every Runtime
    // before it refuses at its declaration gate (`UnknownField` at
    // `/candidate_layouts/<i>/shared_ocr/lines`), in a pack of any execution mode.
    row(
        TASK,
        "lines",
        Place::Under(SHARED_OCR),
        SHARED_LINES_REVISION,
    ),
    // 22, Workflow #428 S168-LK (§1.500; contracts/linear-steps.md, "List reading steps"): a list
    // reading of a `linear_steps` task, an operation whose effect is `read_list`, found where the
    // kernel's admission finds it, as rows 13 and 17 find a select step and a key step: in a pack
    // whose control's `execution_mode` is `linear_steps`, the member `read_list` of an element of
    // the task's `operations`, holding the reading's declaration, an object (`TaskOperation.
    // read_list`, an `Option` that an absent member or `null` leaves empty;
    // `TaskProgram::validate_linear` takes it as `LinearEffect::ReadList`). Every Runtime before
    // it refuses such a step at its admission (`contained_task_linear_invalid`, `reason=read_list`);
    // a page-graph list reading keeps row 8's revision.
    Row {
        files: TASK,
        name: "read_list",
        place: Place::Under("operations"),
        holds: Holds::Object,
        condition: Condition::LinearSteps,
        revision: 22,
    },
    // 25, Workflow #477 LR-1 (§1.513; contracts/linear-steps.md, "Pressing on one page"): a press
    // step's count, found where the kernel's admission finds it, as rows 13, 17 and 22 find a select
    // step, a key step and a list reading: in a pack whose control's `execution_mode` is
    // `linear_steps`, the member `presses` of an element of the task's `operations`
    // (`TaskOperation.presses`), whatever it holds, a whole number, `{fact_key, minus?}` or `null`:
    // every Runtime before it refuses the member's name at its declaration gate (`UnknownField` at
    // `/operations/<i>/presses`), whatever it holds, in every pack. A page-graph task's `presses`
    // is refused by this build too (`presses requires linear_steps`), so it needs nothing here.
    when(
        TASK,
        "presses",
        Place::Under("operations"),
        Condition::LinearSteps,
        PRESSES_REVISION,
    ),
    // 26, Workflow #455 TK-1 (§1.532; contracts/package-variables.md, "A variable a rule gives"):
    // a variable of a pack's `control.json` that says who gives its value (`given_by`), the member
    // of an entry of `variables`, whatever it holds: every Runtime before it refuses the member at
    // the declaration (`variables_invalid` at `/variables/<i>/given_by`), in every pack.
    row(
        CONTROL,
        GIVEN_BY_MEMBER,
        Place::Under(VARIABLES),
        GIVEN_BY_PACKAGE_REVISION,
    ),
    // 27, Workflow #503 LIST-A (§1.533; contracts/resource-readings.md, "List readings", "A list
    // of the wanted keys only"): a list reading's `others`, the member of the object an
    // operation's `read_list` holds, whatever it holds and in a pack of either mode: every Runtime
    // before it refuses the member's name at its declaration gate (`UnknownField` at
    // `/operations/<i>/read_list/others`), whose `read_list` object denies unknown members.
    row(
        TASK,
        "others",
        Place::Under("read_list"),
        LIST_OTHERS_REVISION,
    ),
    // 29, Workflow #503 LIST-B (§1.536; contracts/selection-graph.md, "Rules";
    // contracts/business-identity-consensus.md, "A layout's pool"): a candidate layout's
    // `identity_templates` (a slot's stands under `slots` and keeps its revision) and a layout
    // feature's `region`, whatever they hold and in a pack of either mode: every Runtime before it
    // refuses either member's name at its declaration gate (`UnknownField` at
    // `/candidate_layouts/<i>/identity_templates` and `/candidate_layouts/<i>/features/<j>/region`).
    row(
        TASK,
        "identity_templates",
        Place::Under(CANDIDATE_LAYOUTS),
        LAYOUT_POOL_REVISION,
    ),
    row(
        TASK,
        "region",
        Place::Under("features"),
        LAYOUT_POOL_REVISION,
    ),
    // 30, Workflow #503 LIST-C (§1.541; contracts/selection-graph.md, "An end that must also be
    // stationary"): a scan's `end` that writes `require_stationary`, the scan of a select step or
    // of a list reading, whatever it holds and in a pack of either mode: every Runtime before it
    // refuses the member at its admission, whose reader of `end` denies unknown members.
    row(
        TASK,
        "require_stationary",
        Place::Under(END),
        STATIONARY_END_REVISION,
    ),
    // 31, Workflow #503 LIST-D (§1.544; contracts/candidate-projection.md, "Budgets"): a candidate
    // layout's `provider_evaluations`, of either kind, whatever it holds and in a pack of either
    // mode: every Runtime before it refuses the member's name where it reads a layout, the
    // recognition pack's reader and the declaration gate (`UnknownField` at
    // `/candidate_layouts/<i>/provider_evaluations`).
    row(
        TASK,
        "provider_evaluations",
        Place::Under(CANDIDATE_LAYOUTS),
        LAYOUT_EVALUATIONS_REVISION,
    ),
    // 33, Workflow #506 S1 (§1.564; contracts/linear-steps.md, "A bounded loop"): a task's `loop`,
    // the member of the task file itself, whatever it holds, in a pack whose control's
    // `execution_mode` is `linear_steps`: every Runtime before it refuses the member's name at its
    // declaration gate (`UnknownField` at `/loop`), whatever it holds, in every pack. A page-graph
    // task's `loop` is refused by this build too (`loop requires linear_steps`), so it needs
    // nothing here.
    when(
        TASK,
        "loop",
        Place::Top,
        Condition::LinearSteps,
        LOOP_REVISION,
    ),
    // 34, Workflow #506 S2 (§1.570; contracts/linear-steps.md, "What a round reads"): a loop's
    // `reads`, the member of the object a task file's `loop` holds, whatever it holds, in a pack
    // whose control's `execution_mode` is `linear_steps`: a Runtime of 0.12.106 refuses the
    // member's name at its declaration gate (`UnknownField` at `/loop/reads`), whatever it holds;
    // every Runtime before it refuses `/loop` itself, which row 33 counts. In a page-graph pack
    // the loop is refused by this build (`loop requires linear_steps`), so it needs nothing here.
    when(
        TASK,
        "reads",
        Place::Under("loop"),
        Condition::LinearSteps,
        LOOP_READS_REVISION,
    ),
    // 35, Workflow #506 S5 (§1.571; contracts/ocr-fields.md, the dictionary's words;
    // contracts/resource-readings.md, "A check that stands for the number";
    // contracts/business-identity-consensus.md, "A check that stands for a number"): a
    // dictionary's `words` (of a reading mark's or a value-test side's `value`, or of a feature's
    // `integer`), a feature's `integer.dictionary`, and `when_seen` of a reading mark and of a
    // feature's `integer`, whatever they hold and in a pack of either mode: every Runtime before it
    // refuses each at its declaration gate (`UnknownField` at `…/dictionary/words` and
    // `/resource_readings/<i>/when_seen`; a feature's `integer`, which denies unknown members, at
    // its layout).
    row(TASK, "words", Place::Under("dictionary"), STAND_IN_REVISION),
    row(
        TASK,
        "dictionary",
        Place::Under("integer"),
        STAND_IN_REVISION,
    ),
    row(
        TASK,
        "when_seen",
        Place::Under("resource_readings"),
        STAND_IN_REVISION,
    ),
    row(
        TASK,
        "when_seen",
        Place::Under("integer"),
        STAND_IN_REVISION,
    ),
    // 36, Workflow #506 S4 (§1.572; contracts/linear-steps.md, "The maximum"): a press step's
    // `maximum`, the member of the object an operation's `presses` holds, whatever it holds, in a
    // pack whose control's `execution_mode` is `linear_steps`: every Runtime before it refuses the
    // member's name at its declaration gate (`UnknownField` at `/operations/<i>/presses/maximum`),
    // whatever it holds, and its kernel reader does too. A page-graph task's `presses` is refused
    // by this build (`presses requires linear_steps`), so it needs nothing here.
    when(
        TASK,
        "maximum",
        Place::Under("presses"),
        Condition::LinearSteps,
        MAXIMUM_PRESS_REVISION,
    ),
    // 37, Workflow #500 SEEK (contracts/selection-graph.md, "A scan that seeks its page"): a scan's
    // `seek`, the member of the object a page-flip advance's `page_order` holds, whatever it holds
    // and in a pack of either mode (a select step with a scan runs in both): every Runtime before
    // it refuses the member at its kernel's reader of `page_order`, which denies unknown members
    // (`contained_task_program_invalid`).
    row(TASK, "seek", Place::Under("page_order"), SEEK_REVISION),
    // 38, Workflow #482 K1-S1 (contracts/selection-graph.md, "Passing over a name out of the
    // dictionary"): a select step's `others`, the member of the object an operation's `select`
    // holds, whatever it holds and in a pack of either mode (a select step runs in both): every
    // Runtime before it refuses the member's name at its declaration gate (`UnknownField` at
    // `/operations/<i>/select/others`), whose `select` object denies unknown members, and at its
    // kernel's reader of `select`, which denies them too. A list reading's `others` is row 27's.
    row(TASK, "others", Place::Under(SELECT), SELECT_OTHERS_REVISION),
    // 39, Workflow #482 K1-L and 6b (contracts/resource-readings.md, "How many were passed over"
    // and "A list that must be read whole"): a list reading's `passed_over_fact_key` and
    // `on_unresolved`, the members of the object an operation's `read_list` holds, whatever they
    // hold and in a pack of either mode (a list reading runs in both): every Runtime before it
    // refuses either member's name at its declaration gate (`UnknownField` at
    // `/operations/<i>/read_list/passed_over_fact_key` and `…/on_unresolved`), whose `read_list`
    // object denies unknown members, and at its kernel's reader of `read_list`, which denies them
    // too.
    row(
        TASK,
        "passed_over_fact_key",
        Place::Under("read_list"),
        LIST_PASSED_OVER_REVISION,
    ),
    row(
        TASK,
        "on_unresolved",
        Place::Under("read_list"),
        LIST_PASSED_OVER_REVISION,
    ),
    // 39, Workflow #482 K1-S2 (contracts/selection-graph.md, "A second key for a passed-over
    // end"): a select step's `on_empty.passed_over_key` and a mapping's `uncertain`, whatever they
    // hold and in a pack of either mode: every Runtime before it refuses each name at its
    // declaration gate, whose `on_empty` and mapping objects deny unknown members (`UnknownField`
    // at `/operations/<i>/select/on_empty/passed_over_key` and at
    // `/scheduling_outcome/mappings/<j>/uncertain`).
    row(
        TASK,
        "passed_over_key",
        Place::Under(ON_EMPTY),
        PASSED_OVER_END_REVISION,
    ),
    row(
        TASK,
        "uncertain",
        Place::Under(MAPPINGS),
        PASSED_OVER_END_REVISION,
    ),
    // 41, #479 PERSON (contracts/package-reference.md, "Standard package root"): the word
    // `person_required` of an `interrupts.json` entry's `result`, which every Runtime before it
    // refuses as `malformed`, so the whole game root is `standard_pack_root_invalid` there.
    holding(
        INTERRUPTS,
        "result",
        Place::Under("interrupts"),
        Holds::Text("person_required"),
        PERSON_REQUIRED_REVISION,
    ),
    // 44, MAINT-HOLD (contracts/package-reference.md, "Standard package root"): the word
    // `maintenance` of an `interrupts.json` entry's `result`, which every Runtime before it refuses
    // as `malformed`, so the whole game root is `standard_pack_root_invalid` there.
    holding(
        INTERRUPTS,
        "result",
        Place::Under("interrupts"),
        Holds::Text("maintenance"),
        MAINTENANCE_REVISION,
    ),
    // 42 (contracts/selection-graph.md, "A scan that seeks its page", "The drag within the sought
    // page"): a seek's `within_page`, the member of the object a scan's `seek` holds, whatever it
    // holds and in a pack of either mode (a select step with a scan runs in both): every Runtime
    // before it refuses the member at its kernel's reader of `seek`, which denies unknown members
    // (`contained_task_program_invalid`).
    row(
        TASK,
        "within_page",
        Place::Under("seek"),
        WITHIN_PAGE_REVISION,
    ),
    // 42, OCR-BAND (contracts/selection-graph.md, "A band of one line"): a shared read's lines that
    // write `band_height`, the member of the object a `shared_ocr`'s `lines` holds, whatever it
    // holds and in a pack of either mode: every Runtime before it refuses the member's name at its
    // declaration gate (`UnknownField` at `/candidate_layouts/<i>/shared_ocr/lines/band_height`),
    // whose `lines` object denies unknown members, and so does its recognition pack's reader.
    row(
        TASK,
        "band_height",
        Place::Under("lines"),
        LINE_BAND_REVISION,
    ),
    // 45, LINEAR-AGAIN (contracts/linear-steps.md, "Going again"): a task's `again`, the member of
    // the task file itself, whatever it holds, in a pack whose control's `execution_mode` is
    // `linear_steps`: every Runtime before it refuses the member's name at its declaration gate
    // (`UnknownField` at `/again`), whatever it holds, in every pack. A page-graph task's `again`
    // is refused by this build too (`again requires linear_steps`), so it needs nothing here.
    when(
        TASK,
        "again",
        Place::Top,
        Condition::LinearSteps,
        AGAIN_REVISION,
    ),
    // 46, READ-LOUD (contracts/resource-readings.md, "A list that must be read whole"): a list
    // reading's `on_unresolved` holding the word `warn`, which every Runtime before it refuses at
    // its declaration gate (`InvalidValue` at `/operations/<i>/read_list/on_unresolved`: it took the
    // word `fail` alone), in a pack of either mode; `fail` and `null` keep row 39's revision. And a
    // field list's `on_unresolved`, the member of an entry of a task file's `field_lists`, whatever
    // it holds (`null` too), which every Runtime before it refuses at its declaration gate
    // (`UnknownField` at `/field_lists/<i>/on_unresolved`), in a pack of either mode.
    holding(
        TASK,
        "on_unresolved",
        Place::Under("read_list"),
        Holds::Text("warn"),
        READ_LOUD_REVISION,
    ),
    row(
        TASK,
        "on_unresolved",
        Place::Under("field_lists"),
        READ_LOUD_REVISION,
    ),
    // 47, Workflow #501 S3 (contracts/linear-steps.md, "External steps"): an external step of a
    // `linear_steps` task, the member `external` of an element of the task's `operations`, whatever
    // it holds (`null` too), in a pack whose control's `execution_mode` is `linear_steps`: every
    // Runtime before it refuses the member's name at its declaration gate (`UnknownField` at
    // `/operations/<i>/external`), whatever it holds, in every pack. A page-graph task's `external`
    // is refused by this build too (`external requires linear_steps`), so it needs nothing here.
    when(
        TASK,
        "external",
        Place::Under("operations"),
        Condition::LinearSteps,
        EXTERNAL_REVISION,
    ),
    // 48 (contracts/ocr-fields.md, "A region between two templates"): an OCR target's region
    // between two templates, the word `between_templates` of a `region`'s `mode`, in a pack of
    // either mode: every Runtime before it refuses the word at its declaration gate
    // (`InvalidValue` at `/ocr_targets/<i>/region/mode`). A region of another mode keeps its
    // revision.
    holding(
        TASK,
        "mode",
        Place::Under("region"),
        Holds::Text("between_templates"),
        BETWEEN_TEMPLATES_REVISION,
    ),
    // 49, Workflow #522 S4b (contracts/resource-declarations.md, "A box's display anchor"): a
    // box's display anchor, the member `display_anchor` wherever it stands in a task file (an
    // `anchors[]`, `verify_templates[]`, `color_probes[]` or `ocr_targets[]` entry, or its
    // `color_check`), whatever it holds (`null` too), in a pack of either mode: every Runtime
    // before it refuses the member's name at its declaration gate (`UnknownField` at the member),
    // wherever it stands.
    row(
        TASK,
        "display_anchor",
        Place::Anywhere,
        DISPLAY_ANCHOR_REVISION,
    ),
    // 51, Workflow #522 S4d (contracts/resource-declarations.md, "A box's display anchor"): an
    // input's own display anchor, the member `display_anchor` of a `click` (a task operation's, a
    // navigation edge's, a page operation's or a control point's) and the member
    // `click_display_anchor` wherever it stands in a task file (an `ocr_targets[]` entry's),
    // whatever they hold (`null` too), in a pack of either mode: every Runtime before it refuses
    // each name at its declaration gate (`UnknownField` at the member).
    row(
        CLICKS,
        "display_anchor",
        Place::Under("click"),
        INPUT_ANCHOR_REVISION,
    ),
    row(
        TASK,
        "click_display_anchor",
        Place::Anywhere,
        INPUT_ANCHOR_REVISION,
    ),
    // 52 (the coordinator's work order of 12-20; contracts/selection-graph.md, "Declaration", a
    // drag's `pause_ms`): a scan's drag whose pause is written as a range, `{min_ms, max_ms}`, the
    // member `pause_ms` holding an object in the object a scan's `advance`, `reposition` or a seek's
    // `within_page` holds, in a pack of either mode (a select step with a scan and a list reading
    // run in both): every Runtime before it refuses it at its kernel's reader of the drag, which
    // takes a whole number alone (`contained_task_program_invalid`). A whole number (and `null`)
    // keeps its revision.
    holding(
        TASK,
        PAUSE_MS,
        Place::Under("advance"),
        Holds::Object,
        PAUSE_RANGE_REVISION,
    ),
    holding(
        TASK,
        PAUSE_MS,
        Place::Under("reposition"),
        Holds::Object,
        PAUSE_RANGE_REVISION,
    ),
    holding(
        TASK,
        PAUSE_MS,
        Place::Under("within_page"),
        Holds::Object,
        PAUSE_RANGE_REVISION,
    ),
    // 54, Workflow #522 BOOK-B2 (contracts/resource-readings.md, "Bookings"): a task's
    // `resource_bookings`, the member of the task file itself, whatever it holds, in a pack of either
    // mode: every Runtime before it refuses the member's name at its declaration gate
    // (`UnknownField` at `/resource_bookings`).
    row(TASK, "resource_bookings", Place::Top, BOOKINGS_REVISION),
    // 55, Workflow #522 S4e (contracts/resource-declarations.md, "A box's display anchor"): a
    // candidate layout's display anchor, the member `display_anchor` of an element of a task file's
    // `candidate_layouts`, whatever it holds (`null` too), in a pack of either mode: every Runtime
    // before it refuses the member's name at its declaration gate (`UnknownField` at
    // `/candidate_layouts/<i>/display_anchor`) and at its recognition pack's reader, which denies
    // a layout's unknown members.
    row(
        TASK,
        "display_anchor",
        Place::Under(CANDIDATE_LAYOUTS),
        LAYOUT_DISPLAY_ANCHOR_REVISION,
    ),
    // 57, the owner's direction of 12-25 (contracts/package-reference.md, "Standard package root",
    // `unknown_screen`): what a run on its way to the home page may do on a screen no page is
    // recognised on, the member `unknown_screen` of the root's `interrupts.json` itself, whatever
    // it holds (`null` too): every Runtime before it refuses the member's name (`malformed`: the
    // file denies unknown members), so the whole game root is `standard_pack_root_invalid` there.
    row(
        INTERRUPTS,
        "unknown_screen",
        Place::Top,
        UNKNOWN_SCREEN_REVISION,
    ),
    // 58 (contracts/resource-declarations.md, "a share of an area's pixels"): the member `share` of an
    // element of a task file's `color_probes`, whatever it holds (`null` too), in a pack of either
    // mode: every Runtime before it refuses the member's name at its declaration gate
    // (`UnknownField` at `/color_probes/<i>/share`) and knows no recognition target of the kind it
    // derives.
    row(
        TASK,
        "share",
        Place::Under("color_probes"),
        COLOR_SHARE_REVISION,
    ),
    // 60, since 0.12.206 (contracts/candidate-projection.md, "Generation"): a `repeated_anchor`
    // layout's `instance_suppress_iou_milli`, the member of an element of a task file's
    // `candidate_layouts`, whatever it holds (`null` too), in a pack of either mode: every Runtime
    // before it refuses the member's name at its declaration gate (`UnknownField` at
    // `/candidate_layouts/<i>/instance_suppress_iou_milli`) and at its recognition pack's reader,
    // which denies a layout's unknown members.
    row(
        TASK,
        "instance_suppress_iou_milli",
        Place::Under(CANDIDATE_LAYOUTS),
        LAYOUT_INSTANCE_SUPPRESS_REVISION,
    ),
];

/// What the rows read of the document they walk.
struct Context<'a> {
    file: File,
    /// The document's `schema_version`, a task file's task schema.
    schema: Option<&'a str>,
    /// The document's pack is a `linear_steps` pack.
    linear: bool,
}

impl Row {
    /// Whether the member `name` holding `member`, in the object `object` that the member
    /// `holder` holds, needs this row's revision.
    fn needs(
        &self,
        context: &Context<'_>,
        object: &Map<String, Value>,
        name: &str,
        member: &Value,
        holder: Option<&str>,
    ) -> bool {
        self.name == name
            && self.files.contains(&context.file)
            && match self.place {
                Place::Top => holder.is_none(),
                Place::Under(under) => holder == Some(under),
                Place::UnderTyped {
                    holder: under,
                    of_type,
                } => {
                    holder == Some(under)
                        && object.get(TYPE_MEMBER).and_then(Value::as_str) == Some(of_type)
                }
                Place::Anywhere => true,
            }
            && match self.holds {
                Holds::Anything => true,
                Holds::Text(text) => member.as_str() == Some(text),
                Holds::Object => member.is_object(),
                Holds::EmptyArray => member.as_array().is_some_and(Vec::is_empty),
            }
            && match self.condition {
                Condition::Always => true,
                Condition::Schema(schema) => TaskSchema::of(context.schema) == Some(schema),
                Condition::LinearSteps => context.linear,
            }
    }
}

/// The `package` revision the zip's `entries` (its `interfaces.json` aside) need: the highest any
/// entry needs (a task file with a scan without an end, 18, [`scan_without_end`]; with a
/// `repeated_anchor` layout's shared read, 20, [`anchored_shared_read`]; of a `linear_steps` pack,
/// with a loop whose select `first` declares `on_empty`, 40, [`loop_opens_with_on_empty`], with a
/// select step's own `expect_identity`, 43, [`select_reads_its_own_identity`], and with a select
/// step that stays on its page, 50, [`select_stays_on_its_page`]),
/// [`LINEAR_ENDINGS_REVISION`] when a pack declares an ending page ([`declares_linear_ending`]),
/// [`PACKAGE_REVISION`] when nothing needs a later one.
pub(crate) fn content_revision(entries: &BTreeMap<String, Vec<u8>>) -> u64 {
    let linear = linear_packs(entries);
    let masked = masked_templates(entries);
    let revision = entries
        .iter()
        .map(|(name, bytes)| entry_revision(name, bytes, &linear, &masked))
        .fold(PACKAGE_REVISION, u64::max);
    if declares_linear_ending(entries) {
        revision.max(LINEAR_ENDINGS_REVISION)
    } else {
        revision
    }
}

/// Fix round 2: for each pack of `entries`, the ids of its template targets that declare a mask
/// or scales: every `anchors[]` and `verify_templates[]` entry of every task file of the pack
/// that holds a member of [`ANCHOR_MASK_MEMBERS`], by the target id it derives
/// ([`TEMPLATE_LISTS`]). The parser resolves a `repeated_anchor` layout's anchor among every
/// template target of the derived pack (pack-containment's `derive_candidate_layouts`), not among
/// its own task's anchors only.
fn masked_templates(entries: &BTreeMap<String, Vec<u8>>) -> BTreeMap<&str, BTreeSet<String>> {
    let mut masked = BTreeMap::<&str, BTreeSet<String>>::new();
    for (name, bytes) in entries {
        let Some((pack, within)) = pack_entry(name) else {
            continue;
        };
        if pack_file(within) != Some(File::Task) {
            continue;
        }
        let Some(task) = read_json(bytes) else {
            continue;
        };
        for (list, prefix) in TEMPLATE_LISTS {
            let targets = task.get(list).and_then(Value::as_array);
            for target in targets.into_iter().flatten() {
                let Some(id) = target.get("id").and_then(Value::as_str) else {
                    continue;
                };
                if ANCHOR_MASK_MEMBERS
                    .iter()
                    .any(|member| target.get(*member).is_some())
                {
                    masked
                        .entry(pack)
                        .or_default()
                        .insert(format!("{prefix}{id}"));
                }
            }
        }
    }
    masked
}

/// The packs of `entries` whose `control.json` names the execution mode `linear_steps`.
fn linear_packs(entries: &BTreeMap<String, Vec<u8>>) -> BTreeSet<&str> {
    entries
        .iter()
        .filter_map(|(name, bytes)| {
            let (pack, _) = pack_entry(name).filter(|(_, within)| *within == CONTROL_FILE)?;
            let control = read_json(bytes)?;
            (control.get(EXECUTION_MODE).and_then(Value::as_str) == Some(LINEAR_STEPS))
                .then_some(pack)
        })
        .collect()
}

/// The revision the zip entry `name` with the bytes `bytes` needs; `linear` names the
/// `linear_steps` packs, `masked` each pack's template targets that declare a mask or scales.
fn entry_revision(
    name: &str,
    bytes: &[u8],
    linear: &BTreeSet<&str>,
    masked: &BTreeMap<&str, BTreeSet<String>>,
) -> u64 {
    if notice_relative_path(name).is_some() {
        return NOTICES_PACKAGE_REVISION;
    }
    // `goals.json`, 14 since Workflow #463 V1 fix round 3, 28 since Workflow #455 RR1
    // (`GOALS_PACKAGE_REVISION`): its name at the zip's root, as the installer's `place` reads it
    // (`check_goals_declared`), whatever version it holds; a version 1 or 2 file is refused by the
    // check (`goal_version_retired`). Workflow #455 RR1: `goal-tables.json` 28 the same way
    // (`GOAL_TABLES_PACKAGE_REVISION`); Workflow #455 RR4a: 32 when its document writes `names`
    // (`GOAL_TABLE_NAMES_PACKAGE_REVISION`), a member every reader before it refuses as unknown,
    // by the contract crate's one reading of the file's bytes, as `pack-catalog.json`'s version
    // below.
    if name == STANDARD_PACK_GOALS_FILE {
        return GOALS_PACKAGE_REVISION;
    }
    if name == STANDARD_PACK_GOAL_TABLES_FILE {
        return goal_tables_package_revision(bytes);
    }
    // Realtime S1: `realtime.json`, 53 (`REALTIME_PACKAGE_REVISION`), by its name at the zip's
    // root, as the installer's `place` reads it, whatever it holds: an installer that knows no
    // such root file refuses the zip at its `package` edge.
    if name == STANDARD_PACK_REALTIME_FILE {
        return REALTIME_PACKAGE_REVISION;
    }
    // Workflow #522 C2a: `display-calibration.json`, 56 (`DISPLAY_CALIBRATION_PACKAGE_REVISION`),
    // by its name at the zip's root, as the installer's `place` reads it, whatever it holds: an
    // installer that knows no such root file refuses the zip at its `package` edge.
    if name == STANDARD_PACK_DISPLAY_CALIBRATION_FILE {
        return DISPLAY_CALIBRATION_PACKAGE_REVISION;
    }
    // Workflow #477 PC-1 fix round 1: `pack-catalog.json`, 16 (`CATALOG_PACKAGE_REVISION`), by its
    // name at the zip's root, so that an installer that knows no such root file refuses the zip at
    // its `package` edge. Workflow #477 CV-1: 24 (`CATALOG_V2_PACKAGE_REVISION`) for a file of
    // version 2, which an installer of an earlier build reads as `malformed`.
    if name == STANDARD_PACK_CATALOG_FILE {
        return catalog_package_revision(bytes);
    }
    if name == STANDARD_PACK_INTERRUPTS_FILE {
        return document_revision(bytes, File::Interrupts, false, None);
    }
    // Workflow #479 APP-SYS: `applications.json`, 41 (`SYSTEM_APPLICATION_IDS_PACKAGE_REVISION`)
    // when a server's entry writes `system_application_ids`, whatever it holds, read from its bytes
    // by the contract crate's one reading, as `pack-catalog.json`'s version above; a table without
    // it needs nothing of its own.
    if name == STANDARD_PACK_APPLICATIONS_FILE {
        return if applications_write_system_ids(bytes) {
            SYSTEM_APPLICATION_IDS_PACKAGE_REVISION
        } else {
            PACKAGE_REVISION
        };
    }
    // Workflow #526 standby: `bundle.json`, 59 (`STANDBY_PACKAGE_REVISION`) when a maintenance entry
    // names the use `standby`, by the contract crate's one reading of its bytes: every reader before
    // it refuses the whole file (`malformed`), and with it the game root.
    if name == STANDARD_PACK_BUNDLE_FILE {
        return if bundle_names_standby(bytes) {
            STANDBY_PACKAGE_REVISION
        } else {
            PACKAGE_REVISION
        };
    }
    let Some((pack, within)) = pack_entry(name) else {
        return PACKAGE_REVISION;
    };
    if within == LOADING_COPY_FILE || within.starts_with(LOADING_COPY_PREFIX) {
        return LOADING_COPY_REVISION;
    }
    match pack_file(within) {
        Some(file) => document_revision(bytes, file, linear.contains(pack), masked.get(pack)),
        None => PACKAGE_REVISION,
    }
}

/// A pack's file `packs/<package_id>/<path within the pack>`: the package id and the path.
fn pack_entry(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix(PACKS_PREFIX)?.split_once('/')
}

/// Which file of a pack the path `within` the pack is; `None` for a file no row reads.
fn pack_file(within: &str) -> Option<File> {
    if within == CONTROL_FILE {
        return Some(File::Control);
    }
    if let Some(projection) = within.strip_prefix(NAVIGATION_PREFIX) {
        return projection
            .ends_with(JSON_SUFFIX)
            .then_some(File::Navigation);
    }
    let (_, in_task) = within.strip_prefix(OPERATIONS_PREFIX)?.split_once('/')?;
    if in_task == TASK_FILE {
        return Some(File::Task);
    }
    in_task
        .strip_prefix(POLICIES_PREFIX)?
        .ends_with(JSON_SUFFIX)
        .then_some(File::Policy)
}

/// The JSON document of `bytes` (a byte order mark is accepted); `None` when it does not read.
fn read_json(bytes: &[u8]) -> Option<Value> {
    serde_json::from_slice(bytes.strip_prefix(BYTE_ORDER_MARK).unwrap_or(bytes)).ok()
}

/// The revision the document `bytes`, the file `file` of a pack that is `linear_steps` or not and
/// whose template targets `masked` declare a mask or scales, needs.
fn document_revision(
    bytes: &[u8],
    file: File,
    linear: bool,
    masked: Option<&BTreeSet<String>>,
) -> u64 {
    let Some(document) = read_json(bytes) else {
        return PACKAGE_REVISION;
    };
    let context = Context {
        file,
        schema: document.get(SCHEMA_VERSION).and_then(Value::as_str),
        linear,
    };
    let mut revision = PACKAGE_REVISION;
    walk(&context, &document, None, &mut revision);
    if file == File::Task
        && masked.is_some_and(|templates| layout_anchor_masked(&document, templates))
    {
        revision = revision.max(LAYOUT_ANCHOR_REVISION);
    }
    if file == File::Task && scan_without_end(&document) {
        revision = revision.max(SCAN_WITHOUT_END_REVISION);
    }
    if file == File::Task && anchored_shared_read(&document) {
        revision = revision.max(ANCHORED_SHARED_READ_REVISION);
    }
    if file == File::Task && linear && loop_opens_with_on_empty(&document) {
        revision = revision.max(LOOP_ON_EMPTY_REVISION);
    }
    if file == File::Task && linear && select_reads_its_own_identity(&document) {
        revision = revision.max(LINEAR_OWN_IDENTITY_REVISION);
    }
    if file == File::Task && linear && select_stays_on_its_page(&document) {
        revision = revision.max(SELECT_STAY_REVISION);
    }
    if file == File::Control && variables_beside_irreversible(&document) {
        revision = revision.max(IRREVERSIBLE_VARIABLES_REVISION);
    }
    revision
}

/// Revision 23 (Workflow #455 G-SLx, register §1.501; contracts/component-interfaces.md, the
/// `package` row 23): the control declaration `control` declares `variables` (the top-level member
/// present, as row 14 reads it) and its `provides` holds an entry whose `irreversible` is `true`,
/// a package every Runtime before 23 refuses at admission (`contained_task_control_invalid`,
/// `reason=variables_on_irreversible json_pointer=/variables`: its reader refused any `variables`
/// member, whatever it held, beside such a `provides`). A pack that declares no variable, or whose
/// `provides` marks nothing irreversible, needs nothing here.
fn variables_beside_irreversible(control: &Value) -> bool {
    control.get(VARIABLES).is_some()
        && control
            .get(PROVIDES)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|provided| provided.get(IRREVERSIBLE).and_then(Value::as_bool) == Some(true))
}

/// Revision 20 (Workflow #463 SEL-2L, register §1.480; contracts/component-interfaces.md, the
/// `package` row 20): the task file `task` declares a candidate layout of the kind
/// `repeated_anchor` with a `shared_ocr`, which every Runtime before 20 refuses at its declaration
/// gate (`UnknownField` at `/candidate_layouts/<i>/shared_ocr`), in a pack of any execution mode
/// and a task of any schema. A `fixed_slots` layout's `shared_ocr` needs nothing here.
fn anchored_shared_read(task: &Value) -> bool {
    task.get(CANDIDATE_LAYOUTS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|layout| layout.get(KIND).and_then(Value::as_str) == Some(REPEATED_ANCHOR))
        .any(|layout| layout.get(SHARED_OCR).is_some())
}

/// Revision 18 (Workflow #463 K-c, register §1.454; S2-9b, §1.458;
/// contracts/component-interfaces.md, the `package` row 18): the task file `task` has an operation
/// whose `select` holds a `scan` object that declares no `end` (absent or `null`, as the
/// declaration gate reads it: K-c's `declares`), the scan of a select that scrolls straight to the
/// item it wants. A Runtime before 18 requires `end` in its declaration gate in every pack,
/// `linear_steps` or not, so the row has no condition on the execution mode. Whether the scan also
/// declares `early_stop`, without which this build refuses it, is the declaration gate's.
fn scan_without_end(task: &Value) -> bool {
    task.get(OPERATIONS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|operation| operation.get(SELECT))
        .filter_map(|select| select.get(SCAN))
        .filter_map(Value::as_object)
        .any(|scan| scan.get(END).is_none_or(Value::is_null))
}

/// Revision 40 (Workflow #482 LOOP-EMPTY; contracts/component-interfaces.md, the `package` row 40;
/// contracts/linear-steps.md, "A bounded loop", "A round"): the task file `task` declares a `loop`
/// whose `first` names an element of its `operations` whose `select` holds an `on_empty` (absent or
/// `null`, none, as the kernel's `Option` reads it): the select step that opens each round, whose
/// empty decision then ends the run with that key. Every Runtime before 40 refuses such a package
/// at admission (`contained_task_linear_invalid`, `reason=loop_select_on_empty`); its members are
/// those of any select step, so no row of [`ROWS`] can tell it apart. The caller counts it in a
/// `linear_steps` pack only, as row 33 counts `loop`; an `on_empty` of any other step keeps its
/// revision.
fn loop_opens_with_on_empty(task: &Value) -> bool {
    let Some(first) = task
        .get(LOOP)
        .and_then(|declared| declared.get(LOOP_FIRST))
        .and_then(Value::as_str)
    else {
        return false;
    };
    task.get(OPERATIONS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|operation| operation.get(OPERATION_ID).and_then(Value::as_str) == Some(first))
        .filter_map(|operation| operation.get(SELECT))
        .filter_map(|select| select.get(ON_EMPTY))
        .any(|on_empty| !on_empty.is_null())
}

/// Revision 43 (LINEAR-IDENTITY; contracts/component-interfaces.md, the `package` row 43;
/// contracts/linear-steps.md, "Select steps"): the task file `task` has an element of its
/// `operations` whose `select` holds an object (row 13's select step) and whose
/// `expect_after.expect_identity` names that element itself, its `choice_of` the element's `id`:
/// the one `expect_identity` a `linear_steps` step plan admits from this revision on. Every Runtime
/// before 43 refuses such a package at admission (`contained_task_linear_invalid`,
/// `reason=expect_identity`); its members are those of a page graph's `expect_identity`, which
/// every build reads, so no row of [`ROWS`] can tell it apart. The caller counts it in a
/// `linear_steps` pack only; an `expect_identity` absent or `null`, one on any other step and a
/// page-graph pack's keep their revision.
fn select_reads_its_own_identity(task: &Value) -> bool {
    task.get(OPERATIONS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|operation| operation.get(SELECT).is_some_and(Value::is_object))
        .any(|operation| {
            let choice_of = operation
                .get(EXPECT_AFTER)
                .and_then(|expectation| expectation.get(EXPECT_IDENTITY))
                .and_then(|identity| identity.get(CHOICE_OF))
                .and_then(Value::as_str);
            choice_of.is_some() && choice_of == operation.get(OPERATION_ID).and_then(Value::as_str)
        })
}

/// Revision 50 (Workflow #463 SELECT-STAY; contracts/component-interfaces.md, the `package` row 50;
/// contracts/linear-steps.md, "Select steps", "Choosing on one page"): the task file `task` has an
/// element of its `operations` whose `select` holds an object (row 13's select step) and whose
/// `from` is the one page every destination it declares names: its `to` and its
/// `expect_after.page_id`, those present and not `null`, at least one, each a page or a list of one
/// page, a page compared as written or without the task file's `game` prefix, as admission resolves
/// both spellings to one page. Every Runtime before 50 refuses such a package at admission
/// (`contained_task_linear_invalid`, `reason=to_equals_from`); its members are those of any select
/// step, so no row of [`ROWS`] can tell it apart. The caller counts it in a `linear_steps` pack
/// only; a select step that leads to another page, and a page-graph pack's, keep their revision.
fn select_stays_on_its_page(task: &Value) -> bool {
    let game = task.get(GAME).and_then(Value::as_str);
    task.get(OPERATIONS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|operation| operation.get(SELECT).is_some_and(Value::is_object))
        .any(|operation| {
            let Some(from) = operation.get(FROM).and_then(Value::as_str) else {
                return false;
            };
            let from = task_page_anchor(game, from);
            let mut destinations = [
                operation.get(TO),
                operation
                    .get(EXPECT_AFTER)
                    .and_then(|expectation| expectation.get(PAGE_ID)),
            ]
            .into_iter()
            .flatten()
            .filter(|declared| !declared.is_null())
            .peekable();
            destinations.peek().is_some()
                && destinations.all(|declared| names_one_page(declared, game, from))
        })
}

/// Revision 50: whether the page declaration `declared`, a page or a list of one page, names the
/// page `page` (without the `game` prefix), as written or without that prefix.
fn names_one_page(declared: &Value, game: Option<&str>, page: &str) -> bool {
    match declared {
        Value::String(written) => task_page_anchor(game, written) == page,
        Value::Array(pages) => matches!(
            pages.as_slice(),
            [Value::String(written)] if task_page_anchor(game, written) == page
        ),
        _ => false,
    }
}

/// Revision 50: the page `page` without the prefix `<game>/` of the task file's game `game`, where
/// the file names one and the page is written with it ([`page_anchor`], revision 15's), as the
/// kernel's admission resolves a page written either way; as written otherwise.
fn task_page_anchor<'a>(game: Option<&str>, page: &'a str) -> &'a str {
    game.map_or(page, |game| page_anchor(game, page))
}

/// Raises `revision` to what `value`, held by the member `holder`, and everything below it need.
fn walk(context: &Context<'_>, value: &Value, holder: Option<&str>, revision: &mut u64) {
    match value {
        Value::Object(members) => {
            for (name, member) in members {
                for row in &ROWS {
                    if row.needs(context, members, name, member, holder) {
                        *revision = (*revision).max(row.revision);
                    }
                }
                walk(context, member, Some(name.as_str()), revision);
            }
        }
        Value::Array(elements) => {
            for element in elements {
                walk(context, element, holder, revision);
            }
        }
        _ => {}
    }
}

/// Revision 7 (Workflow #404 FS-1, register §1.282 FS1-3): the task file `task` declares a
/// `repeated_anchor` layout whose anchor names one of `masked`, the template targets of its pack
/// that declare a mask or scales ([`masked_templates`]), wherever in the pack they stand.
fn layout_anchor_masked(task: &Value, masked: &BTreeSet<String>) -> bool {
    task.get(CANDIDATE_LAYOUTS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|layout| layout.get(KIND).and_then(Value::as_str) == Some(REPEATED_ANCHOR))
        .filter_map(|layout| layout.get("anchor").and_then(Value::as_str))
        .any(|anchor| masked.contains(anchor))
}

/// Revision 15 (Workflow #463 K2, register §1.380; contracts/linear-steps.md, "Endings"): whether
/// a pack of `entries` declares an ending page, a terminal page of its entry task's
/// `scheduling_outcome` that names neither a target page of that task nor the page of one of its
/// select steps that declares `on_empty`. This is the kernel's own test of an admitted package,
/// `PreparedContainedTask::declares_linear_endings` in
/// `crates/execution-kernel/src/contained_task/linear.rs`, whose reader is private to the kernel
/// crate, which actinglab does not depend on; so it reads the same members, member by member:
///
/// - `self.control.execution_mode`: the pack's `control.json` names the execution mode
///   `linear_steps` (as [`linear_packs`] reads it);
/// - `self.program`, the package's program: the task file of the control's `entry_task_id`,
///   `resources/operations/<entry_task_id>/task.json`, the one task pack-containment's source
///   assembly takes from the pack (`source_pack::compile`, `canonical_task`), never another task
///   file of the pack ([`pack_declares_ending`]);
/// - `self.scheduling_outcome`, `mappings()`, `terminal_pages()`: every page of every mapping's
///   `terminal_pages`; an absent or `null` `scheduling_outcome` declares none;
/// - `self.terminal_page_anchors()`: the task's `target_page`, one page or a set of pages;
/// - `operation.on_empty_key().is_some()`, `operation.from`: the `from` of every element of the
///   task's `operations` whose `select` holds an `on_empty` (an absent member or `null` declares
///   none, as for the kernel's `Option`s);
/// - `crate::canonical_page_anchor(game, page)`, `game` the control's `game`: each page compared
///   with the prefix `<game>/` taken off where it is written ([`page_anchor`]).
///
/// A control without `game` or `entry_task_id`, and an entry task file that is absent or does not
/// read, declare none: the kernel admits no such package.
fn declares_linear_ending(entries: &BTreeMap<String, Vec<u8>>) -> bool {
    entries.iter().any(|(name, bytes)| {
        pack_entry(name).is_some_and(|(pack, within)| {
            within == CONTROL_FILE && pack_declares_ending(entries, pack, bytes)
        })
    })
}

/// Revision 15: whether the pack `pack` of `entries`, whose `control.json` holds `control`, is a
/// `linear_steps` pack whose entry task file declares an ending page ([`declares_linear_ending`]).
fn pack_declares_ending(entries: &BTreeMap<String, Vec<u8>>, pack: &str, control: &[u8]) -> bool {
    let Some(control) = read_json(control) else {
        return false;
    };
    if control.get(EXECUTION_MODE).and_then(Value::as_str) != Some(LINEAR_STEPS) {
        return false;
    }
    let (Some(game), Some(entry_task)) = (
        control.get(GAME).and_then(Value::as_str),
        control.get(ENTRY_TASK_ID).and_then(Value::as_str),
    ) else {
        return false;
    };
    let task_file = format!("{PACKS_PREFIX}{pack}/{OPERATIONS_PREFIX}{entry_task}/{TASK_FILE}");
    entries
        .get(&task_file)
        .map(Vec::as_slice)
        .and_then(read_json)
        .is_some_and(|task| task_declares_ending(&task, game))
}

/// Revision 15: whether the task document `task` of a pack of the game `game` maps a terminal page
/// that, compared by [`page_anchor`], is none of its target pages and none of its `on_empty` pages
/// ([`declares_linear_ending`]).
fn task_declares_ending(task: &Value, game: &str) -> bool {
    let Some(mappings) = task
        .get(SCHEDULING_OUTCOME)
        .and_then(|outcome| outcome.get(MAPPINGS))
        .and_then(Value::as_array)
    else {
        return false;
    };
    let mut usual = match task.get(TARGET_PAGE) {
        Some(Value::String(page)) => vec![page_anchor(game, page)],
        Some(Value::Array(pages)) => pages
            .iter()
            .filter_map(Value::as_str)
            .map(|page| page_anchor(game, page))
            .collect(),
        _ => Vec::new(),
    };
    usual.extend(
        task.get(OPERATIONS)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|operation| {
                operation
                    .get(SELECT)
                    .and_then(|select| select.get(ON_EMPTY))
                    .is_some_and(|on_empty| !on_empty.is_null())
            })
            .filter_map(|operation| operation.get(FROM).and_then(Value::as_str))
            .map(|page| page_anchor(game, page)),
    );
    mappings
        .iter()
        .filter_map(|mapping| mapping.get(TERMINAL_PAGES).and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .any(|page| !usual.contains(&page_anchor(game, page)))
}

/// Revision 15: `page` with the prefix `<game>/` taken off where it is written, as the kernel's
/// `canonical_page_anchor` gives it.
fn page_anchor<'a>(game: &str, page: &'a str) -> &'a str {
    page.strip_prefix(game)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(page)
}
