// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S1 (the takeover's realtime state, its first slice; the owner's direction that a game's
//! resource pack declares how its realtime battles are paused; the coordinator's rulings of 12-20):
//! a game root's optional declaration of its realtime battles, `realtime.json`
//! ([`STANDARD_PACK_REALTIME_FILE`], `actingcommand.realtime.v1`), beside `bundle.json`.
//!
//! One entry per server names one `recognize_only` package of the root (`package_id`), whose pages
//! and recognition targets the entry names, the time a judgement after a press may take
//! (`settle_within_ms`), and one to eight sets of battle: the pages that are the battle
//! (`battle_pages`), the pages that are the battle paused (`paused_pages`), the click that pauses
//! (`pause`) and the click that resumes (`resume`), each one of the three single clicks a
//! navigation edge writes (`target`, `offset`, `rect`), and the set's times and counts. Every time
//! and count is required: the Runtime keeps no default of its own, and the ranges here are bounds of
//! the format ([`MIN_REALTIME_WINDOW_MS`] and the constants beside it). Unknown members are refused.
//!
//! Three pure steps. [`parse_standard_pack_realtime`] reads the file strictly into a typed
//! [`StandardPackRealtime`]: its shape, its version, its game, its counts and ranges, the form of
//! its ids, its clicks, a server, set or page written twice (`realtime_duplicate`), and a page
//! that plays two parts within one server (`realtime_role_conflict`).
//! [`check_standard_pack_realtime_references`] holds an accepted file to what the tools read of
//! each package it names ([`RealtimePackage`]). [`realtime_recognition_advice`] says which of
//! those packages recognise slowly (a target consensus over several frames, an OCR or NN model),
//! which the tools warn of and never refuse (the coordinator's rulings of 12-20, item 11). Every
//! problem is one [`StandardPackRootIssue`] of [`STANDARD_PACK_REALTIME_FILE`] at its JSON pointer,
//! in document order, a member repeated in one object first.
//!
//! The Runtime opens no `realtime.json` in this slice: no root reader, no startup, no run reads it,
//! so a refused file stops nothing. `standard-pack check` reports a refused file without failing
//! the root, `package bundle --realtime` refuses one, and a bundle that carries the file declares
//! `package` [`REALTIME_PACKAGE_REVISION`]. Ids are compared as opaque strings; the Runtime names
//! no game, page or target here.

use crate::standard_pack::{
    MAX_STANDARD_PACK_PAGE_ID_BYTES, STANDARD_PACK_REALTIME_FILE, StandardPackProblem,
    StandardPackRootIssue, standard_pack_page_id,
};
use crate::standard_pack_catalog::{at, read_document};
use crate::standard_pack_goals::Check;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The one version of `realtime.json` this build reads.
pub const STANDARD_PACK_REALTIME_SCHEMA_VERSION: &str = "actingcommand.realtime.v1";
/// The `package` interface revision a bundle that carries `realtime.json` declares
/// (`contracts/component-interfaces.md`, the `package` row 53).
pub const REALTIME_PACKAGE_REVISION: u64 = 53;
/// The largest `realtime.json`, in bytes (256 KiB).
pub const MAX_STANDARD_PACK_REALTIME_BYTES: usize = 262_144;
/// The most server entries of `servers` (the fewest is 1).
pub const MAX_REALTIME_SERVERS: usize = 8;
/// The most sets of one server's `sets` (the fewest is 1).
pub const MAX_REALTIME_SETS: usize = 8;
/// The most pages of one set's `battle_pages` or `paused_pages` (the fewest is 1).
pub const MAX_REALTIME_SET_PAGES: usize = 8;
/// The longest `server`, in bytes.
pub const MAX_REALTIME_SERVER_BYTES: usize = 64;
/// The longest `package_id` or `target_id`, in bytes.
pub const MAX_REALTIME_REFERENCE_BYTES: usize = 128;
/// The shortest `settle_within_ms` and `confirm_within_ms`.
pub const MIN_REALTIME_WINDOW_MS: u64 = 100;
/// The longest `settle_within_ms` and `confirm_within_ms`.
pub const MAX_REALTIME_WINDOW_MS: u64 = 10_000;
/// The fewest presses of `max_presses`.
pub const MIN_REALTIME_PRESSES: u64 = 1;
/// The most presses of `max_presses`.
pub const MAX_REALTIME_PRESSES: u64 = 3;
/// The longest `repress_after_ms` (the shortest is 0).
pub const MAX_REALTIME_REPRESS_AFTER_MS: u64 = 10_000;
/// The longest `resume_lead_ms` (the shortest is 0).
pub const MAX_REALTIME_RESUME_LEAD_MS: u64 = 5_000;
/// The largest magnitude of a click's `x` and `y`, and the largest `width` and `height` (the
/// smallest is 1), in base pixels.
pub const MAX_REALTIME_CLICK_PIXELS: i64 = 16_384;

const DOCUMENT_MEMBERS: &[&str] = &["schema_version", "game", "servers"];
const SERVER_MEMBERS: &[&str] = &["server", "package_id", "settle_within_ms", "sets"];
const SET_MEMBERS: &[&str] = &[
    "id",
    "battle_pages",
    "paused_pages",
    "pause",
    "resume",
    "confirm_within_ms",
    "max_presses",
    "repress_after_ms",
    "resume_lead_ms",
    "operable_while_paused",
];
const TARGET_CLICK_MEMBERS: &[&str] = &["kind", "target_id"];
const OFFSET_CLICK_MEMBERS: &[&str] = &["kind", "target_id", "offset"];
const RECT_CLICK_MEMBERS: &[&str] = &["kind", "x", "y", "width", "height"];
const BOX_MEMBERS: &[&str] = &["x", "y", "width", "height"];
/// The two page lists of a set, in the order a set is read.
const PAGE_LISTS: [&str; 2] = ["battle_pages", "paused_pages"];

/// A `realtime.json` that keeps every rule of the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardPackRealtime {
    /// The game directory the file belongs to (its `game`).
    pub game: String,
    /// The server entries, in file order.
    pub servers: Vec<RealtimeServer>,
}

impl StandardPackRealtime {
    /// The entry of `server`.
    pub fn server(&self, server: &str) -> Option<&RealtimeServer> {
        self.servers.iter().find(|entry| entry.server == server)
    }
}

/// One server's entry: the package whose pages and targets it names, and its sets of battle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimeServer {
    pub server: String,
    pub package_id: String,
    /// How long a judgement after a press may look for a page that decides it.
    pub settle_within_ms: u64,
    pub sets: Vec<RealtimeSet>,
}

/// One set of battle of a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimeSet {
    pub id: String,
    pub battle_pages: Vec<String>,
    pub paused_pages: Vec<String>,
    pub pause: RealtimeClick,
    pub resume: RealtimeClick,
    pub confirm_within_ms: u64,
    pub max_presses: u64,
    pub repress_after_ms: u64,
    pub resume_lead_ms: u64,
    /// What the agent is told: whether the battle takes presses while it is paused. The Runtime
    /// refuses no press by it (the coordinator's rulings of 12-20, item 4).
    pub operable_while_paused: bool,
}

/// A click of `pause` or `resume`: one of the three single clicks a navigation edge writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RealtimeClick {
    /// `{"kind": "target", "target_id"}`: the box the target matches on the frame.
    Target { target_id: String },
    /// `{"kind": "offset", "target_id", "offset": {x, y, width, height}}`: the box at the top-left
    /// corner of the box the target matches, moved by the offset.
    Offset {
        target_id: String,
        offset: RealtimeBox,
    },
    /// `{"kind": "rect", x, y, width, height}`: a fixed box of the package's base.
    Rect(RealtimeBox),
}

impl RealtimeClick {
    /// The recognition target the click follows; `None` for a fixed box.
    pub fn target_id(&self) -> Option<&str> {
        match self {
            Self::Target { target_id } | Self::Offset { target_id, .. } => Some(target_id),
            Self::Rect(_) => None,
        }
    }

    /// Realtime S3 fix round 1 (since 0.12.182; the coordinator's rulings of 12-20 on S3, item 7):
    /// whether the click gives a box to press on a frame on which the target it follows, one that
    /// gives `boxed`, passed. The one judgement of a click's box: the tools' check of the
    /// references ([`check_standard_pack_realtime_references`]) and the Runtime's judgement of a
    /// frame both read it. A `rect` click is its own box; a `target` click takes the box its
    /// template matched or the `click` it declares; an `offset` click only the box its template
    /// matched, its offset being from that box.
    pub fn presses_on(&self, boxed: RealtimeTargetBox) -> bool {
        match self {
            Self::Rect(_) => true,
            Self::Target { .. } => matches!(
                boxed,
                RealtimeTargetBox::Matched | RealtimeTargetBox::Declared
            ),
            Self::Offset { .. } => boxed == RealtimeTargetBox::Matched,
        }
    }
}

/// Realtime S3 fix round 1 (since 0.12.182; the coordinator's rulings of 12-20 on S3, item 7): the
/// box a recognition target gives a realtime click when it passed on a frame, as the kernel's
/// `realtime_target_box` reads it from the package's recognition pack; [`RealtimeClick::presses_on`]
/// judges a click by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealtimeTargetBox {
    /// The box its template matched on the frame: a template target.
    Matched,
    /// The `click` box it declares: a colour, OCR or NN target that declares one.
    Declared,
    /// None to press: a colour, OCR or NN target that declares no `click`, a colour digest, a
    /// click-only, composite or value test target.
    Boxless,
}

/// A box of a click, in base pixels: `x` and `y` at least 0 for a `rect` and of either sign for an
/// `offset`, `width` and `height` at least 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RealtimeBox {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

/// What the tools read of one package a server entry names, as
/// [`check_standard_pack_realtime_references`] holds the entry to it. A package the root's
/// `bundle.json` does not list has none: the references hold no entry for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimePackage {
    /// The server `bundle.json` lists the package under.
    pub listed_server: String,
    /// The game its control declaration names.
    pub game: String,
    /// The server its control declaration names.
    pub server: String,
    /// Its execution mode is `recognize_only`.
    pub recognize_only: bool,
    /// Its base, `(width, height)`: the resolution its control declares.
    pub base: (u32, u32),
    /// Its page ids, without the game prefix.
    pub pages: BTreeSet<String>,
    /// Its recognition targets by id, each with the box it gives a click to press
    /// ([`RealtimeTargetBox`]; Realtime S3 fix round 1, since 0.12.182).
    pub targets: BTreeMap<String, RealtimeTargetBox>,
    /// The frames one recognition of it takes: its target consensus's largest count, 1 without.
    pub sample_frames: usize,
    /// Its recognition pack reads with an OCR or NN model.
    pub reads_models: bool,
}

/// Why a package a server entry names recognises slowly ([`realtime_recognition_advice`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealtimeAdvice {
    /// Its target consensus takes `frames` frames, more than one, for each recognition.
    Consensus { frames: usize },
    /// Its recognition pack reads with an OCR or NN model.
    Models,
}

/// `realtime.json`'s bytes, read for the game directory `game`. Every violation is one issue at
/// its JSON pointer, every member repeated in one object first, then the others in document order:
///
/// - `realtime_out_of_limits`: the file is larger than [`MAX_STANDARD_PACK_REALTIME_BYTES`] (the
///   whole document); a list outside its count, a number outside its range, an id or a server
///   empty or longer than its bound (at what exceeds);
/// - `malformed`: no JSON or no object (the whole document, a byte order mark too); a member
///   unknown, missing or not of its type, a `schema_version` other than
///   [`STANDARD_PACK_REALTIME_SCHEMA_VERSION`], a set id or a page id outside `[a-z][a-z0-9_]*`, a
///   server, package or target id with a control character, a click of another `kind` (`point`
///   too);
/// - `game_mismatch`: `game` is not the directory's;
/// - `realtime_duplicate`: a server, a set id within its server, or a page within one list,
///   written a second time (at the later);
/// - `realtime_role_conflict`: a page in both lists of one set, or in a list of an earlier set of
///   the same server (at the later).
pub fn parse_standard_pack_realtime(
    bytes: &[u8],
    game: &str,
) -> Result<StandardPackRealtime, Vec<StandardPackRootIssue>> {
    let mut check = Check::with_limits(
        STANDARD_PACK_REALTIME_FILE,
        StandardPackProblem::RealtimeOutOfLimits,
    );
    if bytes.len() > MAX_STANDARD_PACK_REALTIME_BYTES {
        check.out_of_limits("");
        return Err(check.into_issues());
    }
    let mut repeated = Vec::new();
    let Some(document) = read_document(bytes, &mut repeated) else {
        check.malformed("");
        return Err(check.into_issues());
    };
    for pointer in repeated {
        check.malformed(pointer);
    }
    let read = read_realtime(&mut check, &document, game);
    match read {
        Some(read) if check.issues().is_empty() => Ok(read),
        // Every path that gives no declaration records why; an empty list would hide a refusal.
        _ if check.issues().is_empty() => {
            check.malformed("");
            Err(check.into_issues())
        }
        _ => Err(check.into_issues()),
    }
}

/// The references of an accepted declaration, held to what the tools read of each package it
/// names (`packages`, by package id: every package the root's `bundle.json` lists that an entry
/// names, and no other), entry by entry in file order:
///
/// - `package_not_listed`: the entry's package is no package of `bundle.json` (at its
///   `package_id`; nothing more of the entry is judged);
/// - `realtime_identity_mismatch`: `bundle.json` lists the package under another server, or its
///   control declaration names another game or server (at its `package_id`);
/// - `realtime_package_ineligible`: the package is not `recognize_only` (at its `package_id`);
/// - `realtime_page_unknown`: a page of a set is no page of the package (at the page);
/// - `realtime_target_unknown`: a click's `target_id` is no recognition target of the package (at
///   it);
/// - `realtime_target_boxless`: a click's `target_id` names a target that gives the click no box
///   to press ([`RealtimeClick::presses_on`], since 0.12.182: a `target` click a template target or
///   a colour, OCR or NN target that declares its `click`, an `offset` click a template target;
///   every other target none) (at it);
/// - `realtime_click_outside`: a `rect` click's box does not lie within the package's base (at the
///   click), or an `offset` click's box is wider or higher than the base, or moved by the base's
///   width or height or more (at its `offset`).
pub fn check_standard_pack_realtime_references(
    realtime: &StandardPackRealtime,
    packages: &BTreeMap<String, RealtimePackage>,
) -> Vec<StandardPackRootIssue> {
    let mut check = Check::with_limits(
        STANDARD_PACK_REALTIME_FILE,
        StandardPackProblem::RealtimeOutOfLimits,
    );
    for (index, server) in realtime.servers.iter().enumerate() {
        let pointer = format!("/servers/{index}");
        let at_package = at(&pointer, "package_id");
        let Some(package) = packages.get(&server.package_id) else {
            check.issue(StandardPackProblem::PackageNotListed, at_package);
            continue;
        };
        if package.listed_server != server.server
            || package.server != server.server
            || package.game != realtime.game
        {
            check.issue(
                StandardPackProblem::RealtimeIdentityMismatch,
                at_package.as_str(),
            );
        }
        if !package.recognize_only {
            check.issue(
                StandardPackProblem::RealtimePackageIneligible,
                at_package.as_str(),
            );
        }
        for (position, set) in server.sets.iter().enumerate() {
            let at_set = format!("{pointer}/sets/{position}");
            for (list, pages) in PAGE_LISTS
                .into_iter()
                .zip([&set.battle_pages, &set.paused_pages])
            {
                for (place, page) in pages.iter().enumerate() {
                    if !package.pages.contains(page) {
                        check.issue(
                            StandardPackProblem::RealtimePageUnknown,
                            format!("{at_set}/{list}/{place}"),
                        );
                    }
                }
            }
            for (member, click) in [("pause", &set.pause), ("resume", &set.resume)] {
                click_references(&mut check, package, click, &at(&at_set, member));
            }
        }
    }
    check.into_issues()
}

/// Which of the packages an accepted declaration names recognise slowly, each with the index of the
/// entry that names it, in file order and, for one entry, its consensus before its models; the
/// packages `packages` holds no facts of are not judged. The tools warn of each and refuse nothing
/// (the coordinator's rulings of 12-20, item 11).
pub fn realtime_recognition_advice(
    realtime: &StandardPackRealtime,
    packages: &BTreeMap<String, RealtimePackage>,
) -> Vec<(usize, RealtimeAdvice)> {
    let mut advice = Vec::new();
    for (index, server) in realtime.servers.iter().enumerate() {
        let Some(package) = packages.get(&server.package_id) else {
            continue;
        };
        if package.sample_frames > 1 {
            advice.push((
                index,
                RealtimeAdvice::Consensus {
                    frames: package.sample_frames,
                },
            ));
        }
        if package.reads_models {
            advice.push((index, RealtimeAdvice::Models));
        }
    }
    advice
}

/// A click of a set held to its package: the target it follows, and its box within the base.
fn click_references(
    check: &mut Check,
    package: &RealtimePackage,
    click: &RealtimeClick,
    pointer: &str,
) {
    if let Some(target_id) = click.target_id() {
        match package.targets.get(target_id) {
            None => check.issue(
                StandardPackProblem::RealtimeTargetUnknown,
                at(pointer, "target_id"),
            ),
            Some(boxed) if !click.presses_on(*boxed) => check.issue(
                StandardPackProblem::RealtimeTargetBoxless,
                at(pointer, "target_id"),
            ),
            Some(_) => {}
        }
    }
    let (width, height) = (i64::from(package.base.0), i64::from(package.base.1));
    match click {
        RealtimeClick::Target { .. } => {}
        RealtimeClick::Offset { offset, .. } => {
            let fits = offset.width <= width
                && offset.height <= height
                && offset.x.abs() < width
                && offset.y.abs() < height;
            if !fits {
                check.issue(
                    StandardPackProblem::RealtimeClickOutside,
                    at(pointer, "offset"),
                );
            }
        }
        RealtimeClick::Rect(rect) => {
            let fits = rect.x + rect.width <= width && rect.y + rect.height <= height;
            if !fits {
                check.issue(StandardPackProblem::RealtimeClickOutside, pointer);
            }
        }
    }
}

/// The document: its members, its version, its game and its server entries.
fn read_realtime(check: &mut Check, value: &Value, game: &str) -> Option<StandardPackRealtime> {
    let document = check.object(value, "", DOCUMENT_MEMBERS, &[])?;
    match document.get("schema_version").map(Value::as_str) {
        None | Some(Some(STANDARD_PACK_REALTIME_SCHEMA_VERSION)) => {}
        Some(_) => check.malformed("/schema_version"),
    }
    match document.get("game").map(Value::as_str) {
        Some(None) => check.malformed("/game"),
        Some(Some(declared)) if declared != game => {
            check.issue(StandardPackProblem::GameMismatch, "/game");
        }
        _ => {}
    }
    let items = check.list(
        document.get("servers")?,
        "/servers",
        (1, MAX_REALTIME_SERVERS),
    )?;
    let mut servers_seen = BTreeSet::new();
    let mut servers = Vec::new();
    let mut complete = true;
    for (index, item) in items.iter().enumerate() {
        match read_server(check, item, &format!("/servers/{index}"), &mut servers_seen) {
            Some(server) => servers.push(server),
            None => complete = false,
        }
    }
    complete.then(|| StandardPackRealtime {
        game: game.to_owned(),
        servers,
    })
}

/// One server entry: its server (once in the file), its package, its time and its sets.
fn read_server(
    check: &mut Check,
    value: &Value,
    pointer: &str,
    servers_seen: &mut BTreeSet<String>,
) -> Option<RealtimeServer> {
    let object = check.object(value, pointer, SERVER_MEMBERS, &[])?;
    let at_server = at(pointer, "server");
    let server = object
        .get("server")
        .and_then(|server| opaque(check, server, &at_server, MAX_REALTIME_SERVER_BYTES));
    let server = once(check, server, servers_seen, at_server);
    let package_id = object.get("package_id").and_then(|package_id| {
        opaque(
            check,
            package_id,
            &at(pointer, "package_id"),
            MAX_REALTIME_REFERENCE_BYTES,
        )
    });
    let settle_within_ms = member_in(
        check,
        object,
        pointer,
        "settle_within_ms",
        (MIN_REALTIME_WINDOW_MS, MAX_REALTIME_WINDOW_MS),
    );
    let sets = object
        .get("sets")
        .and_then(|sets| read_sets(check, sets, &at(pointer, "sets")));
    Some(RealtimeServer {
        server: server?,
        package_id: package_id?,
        settle_within_ms: settle_within_ms?,
        sets: sets?,
    })
}

/// A server's sets: each set's id once, and each page in one part of one set only.
fn read_sets(check: &mut Check, value: &Value, pointer: &str) -> Option<Vec<RealtimeSet>> {
    let items = check.list(value, pointer, (1, MAX_REALTIME_SETS))?;
    let mut ids = BTreeSet::new();
    let mut parts = BTreeSet::new();
    let mut sets = Vec::new();
    let mut complete = true;
    for (index, item) in items.iter().enumerate() {
        let at_set = format!("{pointer}/{index}");
        let Some(set) = read_set(check, item, &at_set, &mut ids) else {
            complete = false;
            continue;
        };
        // A page that plays a part in an earlier set, or in the other list of this set, would
        // make a judgement ambiguous: refused at its later place.
        let mut own = BTreeSet::new();
        for (list, pages) in PAGE_LISTS
            .into_iter()
            .zip([&set.battle_pages, &set.paused_pages])
        {
            for (place, page) in pages.iter().enumerate() {
                if parts.contains(page) || !own.insert(page.clone()) {
                    check.issue(
                        StandardPackProblem::RealtimeRoleConflict,
                        format!("{at_set}/{list}/{place}"),
                    );
                    complete = false;
                }
            }
        }
        parts.extend(own);
        sets.push(set);
    }
    complete.then_some(sets)
}

/// One set: its id (once in its server), its two page lists, its clicks, its times and counts.
fn read_set(
    check: &mut Check,
    value: &Value,
    pointer: &str,
    ids: &mut BTreeSet<String>,
) -> Option<RealtimeSet> {
    let object = check.object(value, pointer, SET_MEMBERS, &[])?;
    let at_id = at(pointer, "id");
    let id = object.get("id").and_then(|id| page_word(check, id, &at_id));
    let id = once(check, id, ids, at_id);
    let battle_pages = object
        .get("battle_pages")
        .and_then(|pages| read_pages(check, pages, &at(pointer, "battle_pages")));
    let paused_pages = object
        .get("paused_pages")
        .and_then(|pages| read_pages(check, pages, &at(pointer, "paused_pages")));
    let pause = object
        .get("pause")
        .and_then(|click| read_click(check, click, &at(pointer, "pause")));
    let resume = object
        .get("resume")
        .and_then(|click| read_click(check, click, &at(pointer, "resume")));
    let confirm_within_ms = member_in(
        check,
        object,
        pointer,
        "confirm_within_ms",
        (MIN_REALTIME_WINDOW_MS, MAX_REALTIME_WINDOW_MS),
    );
    let max_presses = member_in(
        check,
        object,
        pointer,
        "max_presses",
        (MIN_REALTIME_PRESSES, MAX_REALTIME_PRESSES),
    );
    let repress_after_ms = member_in(
        check,
        object,
        pointer,
        "repress_after_ms",
        (0, MAX_REALTIME_REPRESS_AFTER_MS),
    );
    let resume_lead_ms = member_in(
        check,
        object,
        pointer,
        "resume_lead_ms",
        (0, MAX_REALTIME_RESUME_LEAD_MS),
    );
    let operable_while_paused =
        object
            .get("operable_while_paused")
            .and_then(|flag| match flag.as_bool() {
                Some(flag) => Some(flag),
                None => {
                    check.malformed(at(pointer, "operable_while_paused"));
                    None
                }
            });
    Some(RealtimeSet {
        id: id?,
        battle_pages: battle_pages?,
        paused_pages: paused_pages?,
        pause: pause?,
        resume: resume?,
        confirm_within_ms: confirm_within_ms?,
        max_presses: max_presses?,
        repress_after_ms: repress_after_ms?,
        resume_lead_ms: resume_lead_ms?,
        operable_while_paused: operable_while_paused?,
    })
}

/// A list of 1 to [`MAX_REALTIME_SET_PAGES`] page ids, each once.
fn read_pages(check: &mut Check, value: &Value, pointer: &str) -> Option<Vec<String>> {
    let items = check.list(value, pointer, (1, MAX_REALTIME_SET_PAGES))?;
    let mut seen = BTreeSet::new();
    let mut pages = Vec::new();
    let mut complete = true;
    for (index, item) in items.iter().enumerate() {
        let at_page = format!("{pointer}/{index}");
        match page_word(check, item, &at_page) {
            Some(page) if seen.insert(page.clone()) => pages.push(page),
            Some(_) => {
                check.issue(StandardPackProblem::RealtimeDuplicate, at_page);
                complete = false;
            }
            None => complete = false,
        }
    }
    complete.then_some(pages)
}

/// A click: `target`, `offset` or `rect`, with exactly its members.
fn read_click(check: &mut Check, value: &Value, pointer: &str) -> Option<RealtimeClick> {
    let Some(object) = value.as_object() else {
        check.malformed(pointer);
        return None;
    };
    let at_kind = at(pointer, "kind");
    let kind = match object.get("kind") {
        Some(Value::String(kind)) => kind.as_str(),
        _ => {
            check.malformed(at_kind);
            return None;
        }
    };
    let members = match kind {
        "target" => TARGET_CLICK_MEMBERS,
        "offset" => OFFSET_CLICK_MEMBERS,
        "rect" => RECT_CLICK_MEMBERS,
        // `point` too: a press is given by a box, never by a point.
        _ => {
            check.malformed(at_kind);
            return None;
        }
    };
    check.members(object, pointer, members, &[]);
    match kind {
        "target" => Some(RealtimeClick::Target {
            target_id: click_target(check, object, pointer)?,
        }),
        "offset" => {
            let target_id = click_target(check, object, pointer);
            let at_offset = at(pointer, "offset");
            let offset = object.get("offset").and_then(|offset| {
                let offset = check.object(offset, &at_offset, BOX_MEMBERS, &[])?;
                read_box(check, offset, &at_offset, true)
            });
            Some(RealtimeClick::Offset {
                target_id: target_id?,
                offset: offset?,
            })
        }
        _ => read_box(check, object, pointer, false).map(RealtimeClick::Rect),
    }
}

/// A click's `target_id` ([`opaque`]); `None` when it is missing (reported with the click's
/// members) or breaks its form.
fn click_target(check: &mut Check, object: &Map<String, Value>, pointer: &str) -> Option<String> {
    let target_id = object.get("target_id")?;
    opaque(
        check,
        target_id,
        &at(pointer, "target_id"),
        MAX_REALTIME_REFERENCE_BYTES,
    )
}

/// A box's `x`, `y`, `width` and `height` of `object`: safe integers (`malformed` otherwise),
/// `x` and `y` at most [`MAX_REALTIME_CLICK_PIXELS`] in magnitude and, unless `signed`, at least
/// 0, `width` and `height` from 1 to [`MAX_REALTIME_CLICK_PIXELS`] (`realtime_out_of_limits`
/// otherwise).
fn read_box(
    check: &mut Check,
    object: &Map<String, Value>,
    pointer: &str,
    signed: bool,
) -> Option<RealtimeBox> {
    let low = if signed {
        -MAX_REALTIME_CLICK_PIXELS
    } else {
        0
    };
    let x = box_number(check, object, pointer, "x", low);
    let y = box_number(check, object, pointer, "y", low);
    let width = box_number(check, object, pointer, "width", 1);
    let height = box_number(check, object, pointer, "height", 1);
    Some(RealtimeBox {
        x: x?,
        y: y?,
        width: width?,
        height: height?,
    })
}

/// The number `name` of a box `object`, from `least` to [`MAX_REALTIME_CLICK_PIXELS`]; `None`
/// when it is missing (reported with the box's members) or breaks its form or its range.
fn box_number(
    check: &mut Check,
    object: &Map<String, Value>,
    pointer: &str,
    name: &str,
    least: i64,
) -> Option<i64> {
    let at_number = at(pointer, name);
    let number = check.integer(object.get(name)?, &at_number)?;
    if (least..=MAX_REALTIME_CLICK_PIXELS).contains(&number) {
        Some(number)
    } else {
        check.out_of_limits(at_number);
        None
    }
}

/// `read`, written once among `seen`: a second time is `realtime_duplicate` at `pointer` and
/// gives `None`.
fn once(
    check: &mut Check,
    read: Option<String>,
    seen: &mut BTreeSet<String>,
    pointer: String,
) -> Option<String> {
    let written = read?;
    if seen.insert(written.clone()) {
        Some(written)
    } else {
        check.issue(StandardPackProblem::RealtimeDuplicate, pointer);
        None
    }
}

/// The whole number `name` of `object` within `(least, most)`: `malformed` when it is no whole
/// number, `realtime_out_of_limits` outside the range; `None` when it is missing (reported with
/// the object's members) or breaks either.
fn member_in(
    check: &mut Check,
    object: &Map<String, Value>,
    pointer: &str,
    name: &str,
    (least, most): (u64, u64),
) -> Option<u64> {
    let at_number = at(pointer, name);
    let number = check.count(object.get(name)?, &at_number)?;
    if (least..=most).contains(&number) {
        Some(number)
    } else {
        check.out_of_limits(at_number);
        None
    }
}

/// A set id or a page id: 1 to [`MAX_STANDARD_PACK_PAGE_ID_BYTES`] bytes
/// (`realtime_out_of_limits` otherwise) of `[a-z][a-z0-9_]*` (`malformed` otherwise), as
/// `pages.json` writes a page id.
fn page_word(check: &mut Check, value: &Value, pointer: &str) -> Option<String> {
    let Some(word) = value.as_str() else {
        check.malformed(pointer);
        return None;
    };
    if word.is_empty() || word.len() > MAX_STANDARD_PACK_PAGE_ID_BYTES {
        check.out_of_limits(pointer);
        None
    } else if standard_pack_page_id(word) {
        Some(word.to_owned())
    } else {
        check.malformed(pointer);
        None
    }
}

/// A server, a package id or a target id: 1 to `most` bytes (`realtime_out_of_limits` otherwise)
/// without a control character (`malformed` otherwise), compared as an opaque string.
fn opaque(check: &mut Check, value: &Value, pointer: &str, most: usize) -> Option<String> {
    let Some(text) = value.as_str() else {
        check.malformed(pointer);
        return None;
    };
    if text.is_empty() || text.len() > most {
        check.out_of_limits(pointer);
        None
    } else if text.chars().any(char::is_control) {
        check.malformed(pointer);
        None
    } else {
        Some(text.to_owned())
    }
}

#[cfg(test)]
#[path = "standard_pack_realtime_tests.rs"]
mod tests;
