// SPDX-License-Identifier: AGPL-3.0-only

//! #517 LOOK (`contracts/lab-two-entries.md` §9.3, "A look"; `contracts/lab-operations.json`, the
//! rows `tap`, `swipe`, `long-tap` and `frame`): a press and the screen after it, or one frame, in
//! one answer, with a small JPEG of the screen beside it.
//!
//! - **After a press** (`tap`, `swipe`, `long-tap` with `--look`, never with `--record`): the
//!   plain press as without `--look`; once it was sent, the screen after it is taken until it is
//!   still by the recording's own loop with no recording (`actingcommand_lab::look_after`):
//!   `--after-ms` (default 100), `--interval-ms` (200), `--still-ms` (300), `--still-max-ms`
//!   (3000), each in the recording's range. A press that was not sent answers as without
//!   `--look`: nothing is captured and no image is made ([`after_press`]). A press that was sent
//!   always answers it: a look that could not be taken is its `look.failure`.
//! - **One frame** (`frame --look`, [`frame`]): served here, not by the core rows' code, which
//!   makes no image: one capture, or with `--still-ms` the loop as after a press without its
//!   wait; the answer is `frame`'s own (`width`, `height`, `verdict`, `capture_backend`,
//!   `frame`, `export` when `out` names a directory) with `look`.
//! - **The image** ([`image_of`]): the last capture as a JPEG whose long edge is `--look-edge`
//!   (320 to 1280, default 960; a smaller frame keeps its size), quality 75. Under an MCP server
//!   whose children carry [`IMAGE_MAX_BYTES_VARIABLE`], an image over that many bytes is encoded
//!   once more at half its long edge (`halved`). It is written into the `look` folder of the Lab
//!   frame directory, which keeps the newest [`KEPT_FILES`] files this module wrote
//!   ([`write_look_file`], [`prune_look_files`]); nothing of it enters the ledger.
//! - **The Lab pins** (`runtime_capture_backend::capture_runtime_look`): every capture of a look
//!   releases its frame's Lab pin through the Runtime once its frame was read, so that its frames
//!   take the ordinary retention of frames; a pin that could not be released is a warning,
//!   `look_frame_pin_kept`, with why.
//! - **The answer's `look`**: `{path, bytes, width, height, device_width, device_height, scale,
//!   halved, still, waited_ms, captures, after_ms, interval_ms, still_ms, still_max_ms,
//!   frames_released, warnings}` (`scale`: device pixels per image pixel), `unfinished` and
//!   `stopped_by` when a capture after the first stopped the loop; `warnings` holds
//!   `after_not_still` when the screen was not still at the bound.

use crate::cli_result::CliResult;
use crate::commands::device_commands::{NOT_A_WHOLE_NUMBER, after_capture_ms, parse_after_ms};
use crate::runtime_capture_backend::{self, RuntimeCaptureEndpoint};
use crate::{
    CliError, CliOutcome, FlagArgs, GlobalOptions, app_state_root, current_unix_ms, hex_sha256,
    resolve_instance_id, runtime_state_root,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_lab::{
    AfterCapture, AttachFrameRequest, CapturedFrame, LabResult, LookTaken, RecordFramePorts,
    UserConfig, look_after, look_warnings,
};
use actingcommand_lab_ops::cli_line::{self, Exit};
use actingcommand_lab_ops::codes::ActingctlCode;
use actingcommand_lab_ops::{instance_selector, material_export};
use actingcommand_recognition::Scene;
use actingcommand_runtime_client::RuntimeClient;
use image::RgbImage;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The switch that asks for a look, and the long edge of its image.
pub(crate) const LOOK: &str = "--look";
pub(crate) const LOOK_EDGE: &str = "--look-edge";
/// The parameters of the `frame` row a look reads (the row's own names).
const LOOK_PARAM: &str = "look";
const LOOK_EDGE_PARAM: &str = "look_edge";
const INTERVAL_PARAM: &str = "interval_ms";
const STILL_PARAM: &str = "still_ms";
const STILL_MAX_PARAM: &str = "still_max_ms";
const INSTANCE_PARAM: &str = "instance";
const OUT_PARAM: &str = "out";
/// The image's long edge: its default and its range (the ruling of #517 LOOK).
const DEFAULT_EDGE: u32 = 960;
const MIN_EDGE: u32 = 320;
const MAX_EDGE: u32 = 1280;
/// The look's defaults after a press (the ruling: 100, 200, 300, 3000), and of one frame: no wait
/// and no stillness test unless `still_ms` is given.
const AFTER_MS: u64 = 100;
const INTERVAL_MS: u64 = 200;
const STILL_MS: u64 = 300;
const STILL_MAX_MS: u64 = 3_000;
/// The image's JPEG quality, the frame previews' (`lab2_cli::frame`).
const JPEG_QUALITY: u8 = 75;
/// The folder of the images below the Lab frame directory, and how many of its own files it keeps.
const FRAME_DIRECTORY: &str = "frames";
const LOOK_DIRECTORY: &str = "look";
pub(crate) const KEPT_FILES: usize = 200;
/// The names of this module's files: `look-<unix ms, 13 digits>-<16 hex digits>.jpg`.
const FILE_PREFIX: &str = "look-";
const FILE_EXTENSION: &str = ".jpg";
/// The variable an MCP server sets on its `serve` children: the most bytes the image it attaches
/// may take (its start option `--look-image-max-bytes`).
pub(crate) const IMAGE_MAX_BYTES_VARIABLE: &str = "ACTINGLAB_LOOK_IMAGE_MAX_BYTES";
/// The warnings of a look beside the recording's `after_not_still`.
const PIN_KEPT: &str = "look_frame_pin_kept";
const NOT_PRUNED: &str = "look_files_not_pruned";

/// What a look takes: how its screen is taken, the long edge of its image, and the most bytes the
/// image may take before it is encoded once more at half that edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LookRequest {
    pub(crate) after: AfterCapture,
    pub(crate) edge: u32,
    pub(crate) max_bytes: Option<u64>,
}

impl LookRequest {
    /// The look of `tap`, `swipe` or `long-tap` with `--look`, from its flags, checked before
    /// anything is pressed: `None` without `--look`, when `--look-edge` is refused as one taken
    /// with `--look` only (`look_only`; the four flags of the screen after it are the record
    /// gate's). Every value out of its range is `validation_failed` with `details{argument,
    /// reason, value, ...}`, as the recording refuses its own.
    pub(crate) fn of_press(flags: &FlagArgs) -> CliOutcome<Option<Self>> {
        if !flags.bool(LOOK) {
            if flags.optional(LOOK_EDGE).is_some() {
                return Err(look_only("look_edge", LOOK_EDGE));
            }
            return Ok(None);
        }
        let after = AfterCapture {
            after_ms: flags
                .optional("--after-ms")
                .map(|value| parse_after_ms(&value))
                .transpose()?
                .unwrap_or(AFTER_MS),
            interval_ms: Some(
                after_capture_ms(flags, "--interval-ms", "interval_ms")?.unwrap_or(INTERVAL_MS),
            ),
            still_ms: Some(after_capture_ms(flags, "--still-ms", "still_ms")?.unwrap_or(STILL_MS)),
            still_max_ms: after_capture_ms(flags, "--still-max-ms", "still_max_ms")?
                .unwrap_or(STILL_MAX_MS),
        };
        let edge = match flags.optional(LOOK_EDGE) {
            Some(value) => Some(value.parse::<u64>().map_err(|_| {
                CliError::usage(format!(
                    "{LOOK_EDGE} takes a whole number of pixels, got {value}"
                ))
                .with_details(json!({
                    "argument": "look_edge",
                    "reason": NOT_A_WHOLE_NUMBER,
                    "value": value
                }))
            })?),
            None => None,
        };
        Self::checked(after, edge).map(Some)
    }

    /// The look of `frame` with `look`, from the row's parameters: no wait, and no stillness
    /// test unless `still_ms` is given; `interval_ms` and `still_max_ms` as after a press.
    fn of_frame(params: &Map<String, Value>) -> CliOutcome<Self> {
        let after = AfterCapture {
            after_ms: 0,
            interval_ms: Some(whole(params, INTERVAL_PARAM)?.unwrap_or(INTERVAL_MS)),
            still_ms: Some(whole(params, STILL_PARAM)?.unwrap_or(0)),
            still_max_ms: whole(params, STILL_MAX_PARAM)?.unwrap_or(STILL_MAX_MS),
        };
        Self::checked(after, whole(params, LOOK_EDGE_PARAM)?)
    }

    /// `after` checked as the recording checks its own, and the edge `edge` (default 960) in 320
    /// to 1280; the image's bound from [`IMAGE_MAX_BYTES_VARIABLE`] when it is set.
    fn checked(after: AfterCapture, edge: Option<u64>) -> CliOutcome<Self> {
        actingcommand_lab::record_after_capture_check(&after)?;
        let edge = edge.unwrap_or(u64::from(DEFAULT_EDGE));
        let edge = u32::try_from(edge)
            .ok()
            .filter(|edge| (MIN_EDGE..=MAX_EDGE).contains(edge))
            .ok_or_else(|| {
                CliError::usage(format!(
                    "{LOOK_EDGE} (MCP look_edge) must be in {MIN_EDGE}..={MAX_EDGE}, got {edge}"
                ))
                .with_details(json!({
                    "argument": "look_edge",
                    "reason": "range",
                    "value": edge,
                    "min": MIN_EDGE,
                    "max": MAX_EDGE
                }))
            })?;
        Ok(Self {
            after,
            edge,
            max_bytes: image_max_bytes()?,
        })
    }
}

/// `validation_failed` for the flag `flag` given without `--look`, which alone takes it.
fn look_only(argument: &str, flag: &str) -> CliError {
    CliError::usage(format!(
        "{flag} is accepted only with tap, swipe or long-tap --look"
    ))
    .with_details(json!({"argument": argument, "reason": "look_only"}))
}

/// The whole number the `frame` row's parameter `name` gives, when it is given: a JSON number the
/// CLI's words or the MCP front give; anything else, or a negative number, is `validation_failed`
/// with `details{argument, reason: "wrong_type", value}`.
fn whole(params: &Map<String, Value>, name: &str) -> CliOutcome<Option<u64>> {
    match params.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_u64().map(Some).ok_or_else(|| {
            CliError::usage(format!(
                "{name} takes a whole number of milliseconds or pixels, got {value}"
            ))
            .with_details(json!({
                "argument": name,
                "reason": NOT_A_WHOLE_NUMBER,
                "value": value
            }))
        }),
    }
}

/// The image's bound an MCP server gives its children ([`IMAGE_MAX_BYTES_VARIABLE`]): `None`
/// without the variable (the command line attaches no image, so it bounds none); a value that is
/// no whole number of at least one byte is `validation_failed`, before anything is sent.
fn image_max_bytes() -> CliOutcome<Option<u64>> {
    let Some(value) = std::env::var_os(IMAGE_MAX_BYTES_VARIABLE) else {
        return Ok(None);
    };
    value
        .to_str()
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|bytes| *bytes > 0)
        .map(Some)
        .ok_or_else(|| {
            CliError::usage(format!(
                "{IMAGE_MAX_BYTES_VARIABLE} must be a whole number of bytes, at least 1"
            ))
            .with_details(json!({"variable": IMAGE_MAX_BYTES_VARIABLE}))
        })
}

/// The answer of a press with `--look`: a press that was not sent (`pressed` an error) is answered
/// as it is, and `look` is never called, so nothing is captured and no image is made; a press that
/// was sent gets the look's block as its member `look`.
pub(crate) fn after_press(
    pressed: CliOutcome<Value>,
    look: impl FnOnce() -> Value,
) -> CliOutcome<Value> {
    let mut answer = pressed?;
    let block = look();
    if let Value::Object(members) = &mut answer {
        members.insert("look".to_owned(), block);
    }
    Ok(answer)
}

/// The look after a press on the instance `global` and `config` name: its block, or `{failure:
/// {code, message}}` when it could not be taken (the press stands).
pub(crate) fn look_after_press(
    global: &GlobalOptions,
    config: &UserConfig,
    request: &LookRequest,
) -> Value {
    let taken = (|| -> CliOutcome<Value> {
        let instance = resolve_instance_id(global, config)?;
        let endpoint = RuntimeCaptureEndpoint::new(instance, runtime_state_root()?);
        let mut frames = LookFrames::new(&endpoint);
        let taken = look_after(&mut frames, &request.after)?;
        block(&taken, &frames, request)
    })();
    taken.unwrap_or_else(|error| failure(&error))
}

/// `{failure: {code, message}}`: the look's own failure, in place of its block.
fn failure(error: &CliError) -> Value {
    json!({"failure": {"code": error.code, "message": error.message}})
}

/// Whether a call of `frame` asks for a look (its `look` true): served by [`frame`], not by the
/// core rows' code.
pub(crate) fn frame_asked(row: &str, params: &Map<String, Value>) -> bool {
    row == "frame" && params.get(LOOK_PARAM) == Some(&Value::Bool(true))
}

/// `frame --look`: the instance `params` names (an alias, an instance_id or an ADB port, as the
/// core row resolves it), one frame taken as [`LookRequest::of_frame`] says, written whole to
/// `out` when given (`<sha256>.png`, as `frame --out` writes it), its answer `frame`'s with
/// `look`: `instance_frame_exported` with `out`, else `instance_observed`. A failure is the line
/// of actinglab's own commands' failures.
pub(crate) fn frame(params: &Map<String, Value>) -> Exit {
    match frame_answer(params) {
        Ok((members, exported)) => {
            let code = if exported {
                ActingctlCode::InstanceFrameExported
            } else {
                ActingctlCode::InstanceObserved
            };
            cli_line::success(members, &Outcome::new(code))
        }
        Err(error) => crate::own_line::exit(&CliResult::err("frame".to_owned(), error, true)),
    }
}

fn frame_answer(params: &Map<String, Value>) -> CliOutcome<(Map<String, Value>, bool)> {
    let request = LookRequest::of_frame(params)?;
    let selector = params
        .get(INSTANCE_PARAM)
        .and_then(Value::as_str)
        .ok_or_else(|| CliError::usage("frame --look requires its instance"))?;
    let out = params
        .get(OUT_PARAM)
        .and_then(Value::as_str)
        .map(PathBuf::from);
    let state_root = runtime_state_root()?;
    let client = RuntimeClient::connect(crate::lab_client_config(&state_root))
        .map_err(|error| CliError::device(error.to_string()))?;
    let status = client
        .status()
        .map_err(|error| CliError::device(error.to_string()))?;
    let alias = instance_selector::select(status.instances(), selector)
        .map_err(|miss| {
            CliError::usage(format!("frame --look: {selector} names no one instance"))
                .with_details(json!({"selector": selector, "miss": miss.code().as_str()}))
        })?
        .instance_alias()
        .to_owned();
    drop(client);
    let endpoint = RuntimeCaptureEndpoint::new(alias, state_root);
    let mut frames = LookFrames::new(&endpoint);
    let taken = look_after(&mut frames, &request.after)?;
    let look = block(&taken, &frames, &request)?;
    let sha256 = format!("sha256:{}", hex_sha256(&taken.png));
    let mut members = match frames.observed(&sha256) {
        Some(Value::Object(members)) => members,
        _ => Map::new(),
    };
    let exported = match &out {
        Some(directory) => {
            let export = material_export::write(directory, &sha256, "png", &taken.png).map_err(
                |failure| {
                    CliError::device(format!(
                        "frame --look could not write the frame to {}",
                        directory.display()
                    ))
                    .with_details(cli_line::outcome_value(
                        &failure.outcome(),
                        actingcommand_contract::outcome::Detail::Full,
                    ))
                },
            )?;
            members.insert("export".to_owned(), export);
            true
        }
        None => {
            members.insert("export".to_owned(), Value::Null);
            false
        }
    };
    members.insert("look".to_owned(), look);
    Ok((members, exported))
}

/// The Runtime's captures of a look and the caller's clock: each capture one `ObserveReadonly`
/// read on the endpoint's instance, its frame read back verified and its Lab pin released
/// (`runtime_capture_backend::capture_runtime_look`); how many pins were released and why each
/// other was kept; and each capture's frame as `frame` answers it, by its sha256.
struct LookFrames<'a> {
    endpoint: &'a RuntimeCaptureEndpoint,
    origin: Instant,
    released: u32,
    kept: Vec<String>,
    observed: Vec<(String, Value)>,
}

impl<'a> LookFrames<'a> {
    fn new(endpoint: &'a RuntimeCaptureEndpoint) -> Self {
        Self {
            endpoint,
            origin: Instant::now(),
            released: 0,
            kept: Vec::new(),
            observed: Vec::new(),
        }
    }

    /// The frame of the capture whose PNG's sha256 is `sha256`, as `frame` answers it.
    fn observed(&self, sha256: &str) -> Option<Value> {
        self.observed
            .iter()
            .rev()
            .find(|(of, _)| of == sha256)
            .map(|(_, observed)| observed.clone())
    }
}

impl RecordFramePorts for LookFrames<'_> {
    fn wait(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn capture(&mut self) -> LabResult<CapturedFrame> {
        let looked = runtime_capture_backend::capture_runtime_look(self.endpoint)
            .map_err(|error| CliError::device(error.to_string()))?;
        match looked.released {
            Ok(()) => self.released += 1,
            Err(why) => self.kept.push(why),
        }
        let png = looked
            .frame
            .png_for_artifact()
            .map_err(|error| CliError::device(error.to_string()))?;
        if let Some(observed) = looked.observed {
            self.observed
                .push((format!("sha256:{}", hex_sha256(&png)), observed));
        }
        Ok(CapturedFrame {
            frame: AttachFrameRequest {
                png,
                source: "lab_capture".to_owned(),
                runtime_artifact: None,
                capture_backend: Some(looked.frame.backend_name.as_str().to_owned()),
                freshness: None,
            },
            input_frame: looked.input_frame,
        })
    }

    fn elapsed(&mut self) -> Duration {
        self.origin.elapsed()
    }
}

/// The look's block of what `taken` took through `frames` for `request`: its image made and
/// written ([`image_of`], [`write_look_file`], [`prune_look_files`]) and how its screen was taken.
fn block(taken: &LookTaken, frames: &LookFrames<'_>, request: &LookRequest) -> CliOutcome<Value> {
    let scene = Scene::from_png(&taken.png)
        .map_err(|error| CliError::device(format!("failed to read the look's frame: {error}")))?;
    let image = image_of(&scene, request.edge, request.max_bytes)
        .map_err(|error| CliError::device(format!("failed to encode the look's image: {error}")))?;
    let directory = look_directory()?;
    let path = write_look_file(&directory, current_unix_ms(), &image.jpeg).map_err(|error| {
        CliError::new(
            crate::ErrorKind::DeviceInstance,
            crate::codes::ActinglabCode::LabFrameExportFailed.as_str(),
            format!(
                "failed to write the look's image into {}",
                directory.display()
            ),
            &[],
        )
        .with_details(
            json!({"path": directory.display().to_string(), "raw_text": error.to_string()}),
        )
    })?;
    let mut warnings = look_warnings(taken);
    if !frames.kept.is_empty() {
        warnings.push(PIN_KEPT.to_owned());
    }
    let pruned = prune_look_files(&directory, KEPT_FILES);
    if pruned.is_err() {
        warnings.push(NOT_PRUNED.to_owned());
    }
    let record = &taken.record;
    let mut look = json!({
        "path": path.display().to_string(),
        "bytes": image.jpeg.len(),
        "width": image.width,
        "height": image.height,
        "device_width": scene.width(),
        "device_height": scene.height(),
        "scale": f64::from(scene.width().max(scene.height()))
            / f64::from(image.width.max(image.height)),
        "halved": image.halved,
        "still": record.still,
        "waited_ms": record.waited_ms,
        "captures": record.captures,
        "after_ms": record.after_ms,
        "interval_ms": record.interval_ms,
        "still_ms": record.still_ms,
        "still_max_ms": record.still_max_ms,
        "frames_released": frames.released,
        "warnings": warnings,
    });
    if !frames.kept.is_empty() {
        look["pins_kept"] = json!(frames.kept);
    }
    if let Err(error) = pruned {
        look["prune_error"] = json!(error.to_string());
    }
    if let Some(stopped) = &taken.stopped_by {
        look["unfinished"] = json!(true);
        look["stopped_by"] = json!({"code": stopped.code, "message": stopped.message});
    }
    Ok(look)
}

/// The look's folder: `look` in the Lab frame directory, `%LOCALAPPDATA%\ActingCommand\actinglab\
/// frames\look`.
fn look_directory() -> CliOutcome<PathBuf> {
    Ok(app_state_root()?.join(FRAME_DIRECTORY).join(LOOK_DIRECTORY))
}

/// A look's image: the JPEG, its size, and whether it was encoded once more at half its long edge.
#[derive(Debug)]
pub(crate) struct LookImage {
    pub(crate) jpeg: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) halved: bool,
}

/// The image of `scene`: a JPEG whose long edge is `edge` (a frame no larger keeps its size, the
/// other edge keeps the aspect), and, when it takes more than `max_bytes`, encoded once more at
/// half that long edge (`halved`), which is the image then, whatever it takes.
pub(crate) fn image_of(
    scene: &Scene,
    edge: u32,
    max_bytes: Option<u64>,
) -> Result<LookImage, String> {
    let (jpeg, width, height) = encoded(scene, edge)?;
    let over = |jpeg: &[u8]| {
        max_bytes.is_some_and(|max| u64::try_from(jpeg.len()).unwrap_or(u64::MAX) > max)
    };
    if !over(&jpeg) {
        return Ok(LookImage {
            jpeg,
            width,
            height,
            halved: false,
        });
    }
    let (jpeg, width, height) = encoded(scene, (width.max(height) / 2).max(1))?;
    Ok(LookImage {
        jpeg,
        width,
        height,
        halved: true,
    })
}

/// `scene` as a JPEG whose long edge is at most `edge`, and its width and height.
fn encoded(scene: &Scene, edge: u32) -> Result<(Vec<u8>, u32, u32), String> {
    let (width, height) = sized(scene.width(), scene.height(), edge);
    let image = RgbImage::from_raw(scene.width(), scene.height(), scene.rgb8_pixels().to_vec())
        .ok_or_else(|| "the frame's pixels do not fill its size".to_owned())?;
    let image = if image.dimensions() == (width, height) {
        image
    } else {
        imageops::resize(&image, width, height, FilterType::Triangle)
    };
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
        .encode_image(&image)
        .map_err(|error| error.to_string())?;
    Ok((jpeg, width, height))
}

/// A `width` × `height` frame's size with its long edge at most `edge`, the other edge keeping
/// the aspect, rounded to the nearest pixel and at least one.
fn sized(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= edge || long == 0 {
        return (width, height);
    }
    let scaled = |pixels: u32| {
        let value = (u64::from(pixels) * u64::from(edge) + u64::from(long) / 2) / u64::from(long);
        u32::try_from(value).unwrap_or(edge).max(1)
    };
    (scaled(width), scaled(height))
}

/// `jpeg` written into `directory` as `look-<stamp_ms, 13 digits>-<the first 16 hex digits of its
/// sha256>.jpg`, through a partial file of this process renamed into place, so that the names
/// order the files by the time they were written.
pub(crate) fn write_look_file(
    directory: &Path,
    stamp_ms: u64,
    jpeg: &[u8],
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    let digest = hex_sha256(jpeg);
    let name = format!(
        "{FILE_PREFIX}{stamp_ms:013}-{}{FILE_EXTENSION}",
        &digest[..16]
    );
    let path = directory.join(&name);
    let partial = directory.join(format!("{name}.{}.part", std::process::id()));
    fs::write(&partial, jpeg)?;
    fs::rename(&partial, &path)?;
    Ok(path)
}

/// Whether `name` is the name of a file [`write_look_file`] writes.
fn look_file(name: &str) -> bool {
    let Some(stem) = name
        .strip_prefix(FILE_PREFIX)
        .and_then(|rest| rest.strip_suffix(FILE_EXTENSION))
    else {
        return false;
    };
    let Some((stamp, digest)) = stem.split_once('-') else {
        return false;
    };
    stamp.len() == 13
        && stamp.bytes().all(|byte| byte.is_ascii_digit())
        && digest.len() == 16
        && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Removes from `directory` the oldest files [`write_look_file`] wrote beyond the newest `keep`,
/// by their names' order; every other file is left as it is. How many it removed.
pub(crate) fn prune_look_files(directory: &Path, keep: usize) -> std::io::Result<usize> {
    let mut names = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if let Some(name) = entry.file_name().to_str()
            && look_file(name)
            && entry.file_type()?.is_file()
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    let excess = names.len().saturating_sub(keep);
    for name in &names[..excess] {
        fs::remove_file(directory.join(name))?;
    }
    Ok(excess)
}
