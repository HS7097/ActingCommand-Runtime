// SPDX-License-Identifier: AGPL-3.0-only

use image::buffer::ConvertBuffer;
use image::{
    DynamicImage, GrayImage, ImageBuffer, ImageError, ImageFormat, RgbImage, Rgba, imageops,
};
use imageproc::template_matching::{
    MatchTemplateMethod, find_extremes, match_template as match_template_map,
};
use std::error::Error;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

mod codes;
// How much of an area is near a color, and how two areas differ (`contracts/actinglab-capabilities.md`,
// "Colors of an area").
pub mod color_area;
pub mod color_digest;
// Workflow #396 REC-2; REC-7 masks; REC-5 scaled templates.
mod exact_score;
// Test plan v2.2 E-1 G8 (exec key 17): color_digest.v1.
#[cfg(test)]
mod gate_e1;
// Workflow #411 A58, #428 CFL-1: a region's fixed preprocessing chain before a recognition.
pub mod preprocess;
// Workflow #396 REC-5: the resampling primitive (Workflow #392 reuses it).
pub mod resample;
// Workflow #392 RM-1: the fixed Gaussian of a template's second comparison on a resampled scene.
pub mod smoothing;
// Workflow #411 B13: a matched window's brightness and contrast relative to its template.
mod window_luma;

pub use codes::ColorDigestErrorCode;
pub use exact_score::{
    ExactScoreMap, RegionSpectra, ScaledMatch, ScaledScoreMaps, ScaledSelection, score_milli,
};
pub use preprocess::{
    ColorSpace, PREPROCESS_ALGORITHM, Preprocess, PreprocessApplyError, PreprocessError,
    PreprocessErrorReason, PreprocessEvidence, PreprocessKind, PreprocessOutput, PreprocessStep,
    ThresholdValue,
};
pub use window_luma::{LumaRatios, LumaReference};

pub type RecognitionResult<T> = Result<T, RecognitionError>;

/// The limit of one template search; past it the search fails, never succeeds partially.
pub const TEMPLATE_MATCH_TIMEOUT: Duration = Duration::from_secs(5);
/// Workflow #392 RM-1: how far, in pixels of the scene, a second comparison on a resampled scene
/// widens each side of the region of a template compared at a fixed place (a region as large as
/// its template along either axis). This release's constant.
pub const SMOOTHED_WIDEN_PX: u32 = 1;
const FULL_FRAME_FAST_PATH_WORK_THRESHOLD: u64 = 50_000_000;
const FULL_FRAME_COARSE_WORK_TARGET: u64 = 5_000_000;
const FULL_FRAME_MAX_DOWNSAMPLE: u32 = 8;
const FULL_FRAME_MIN_COARSE_CANDIDATES: usize = 8;
const FULL_FRAME_MAX_COARSE_CANDIDATES: usize = 32;
const FULL_FRAME_REFINEMENT_WORK_TARGET: u64 = 25_000_000;
const FULL_FRAME_REFINE_RADIUS_MULTIPLIER: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecognitionErrorSeverity {
    Fatal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecognitionError {
    severity: RecognitionErrorSeverity,
    message: String,
    timing: Option<TemplateMatchTiming>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateMatchTimingStage {
    Exact,
    Coarse,
    Refinement,
    ImageprocReturned,
    JointTemplateColor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateMatchTimingIssue {
    DurationOverflow,
}

/// Where a template search reads the time its deadline is measured on (Workflow #396 REC-2).
/// The Runtime reads the system's monotonic clock; a test injects a clock that runs past the
/// limit.
#[derive(Clone)]
pub struct SearchClock(Arc<dyn Fn() -> Instant + Send + Sync>);

impl SearchClock {
    /// The system's monotonic clock.
    pub fn system() -> Self {
        Self(Arc::new(Instant::now))
    }

    pub fn new(now: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        Self(Arc::new(now))
    }

    fn now(&self) -> Instant {
        (self.0)()
    }
}

impl Default for SearchClock {
    fn default() -> Self {
        Self::system()
    }
}

impl fmt::Debug for SearchClock {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SearchClock")
    }
}

/// The original deadline owner's observation; None means conversion was unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateMatchTiming {
    pub stage: TemplateMatchTimingStage,
    pub elapsed_us: Option<u64>,
    pub limit_us: Option<u64>,
    pub incomplete: Option<TemplateMatchTimingIssue>,
}

impl RecognitionError {
    pub fn fatal(message: impl Into<String>) -> Self {
        Self {
            severity: RecognitionErrorSeverity::Fatal,
            message: message.into(),
            timing: None,
        }
    }

    pub fn severity(&self) -> RecognitionErrorSeverity {
        self.severity
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn timing(&self) -> Option<&TemplateMatchTiming> {
        self.timing.as_ref()
    }
}

impl fmt::Display for RecognitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.severity {
            RecognitionErrorSeverity::Fatal => {
                write!(f, "fatal recognition error: {}", self.message)
            }
        }
    }
}

impl Error for RecognitionError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TemplateMatch {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,

    /// Raw score returned by the current template matching method.
    pub raw_score: f32,

    /// Normalized score in 0.0..=1.0 for rule-layer thresholding.
    /// This is not a probability.
    pub score: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TemplateMatchSelection {
    pub best_template: TemplateMatch,
    pub accepted: Option<TemplateMatch>,
}

/// The result of [`Scene::match_template_all`] (Workflow #308, `repeated_anchor` layouts) and,
/// with each match's factor, of [`Scene::match_template_all_scaled`] (Workflow #404 FS-1).
#[derive(Debug, Clone, PartialEq)]
pub enum TemplateSearch<M = TemplateMatch> {
    /// Every accepted match after overlap suppression, in acceptance order: score descending,
    /// then the earlier declared factor, then `y` ascending, then `x` ascending.
    Complete(Vec<M>),
    /// The search reached its time limit before it had taken its last match: while it scored
    /// the positions, collected the matches, sorted them or suppressed overlaps. Nothing partial
    /// is returned; `found` counts the positions that had passed the threshold and the predicate
    /// by then.
    Incomplete { found: usize, limit: Duration },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchMetric {
    CrossCorrelationNormalized,
    CorrelationCoefficientNormalized,
}

/// Workflow #396 REC-7: the gray range of a template's own pixels that takes part in scoring
/// (a pack's `{"type": "range", "lower", "upper"}` mask). A template pixel whose gray value,
/// read as a search reads the template, lies in `lower..=upper` is scored; any other pixel is
/// ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateMask {
    pub lower: u8,
    pub upper: u8,
}

impl TemplateMask {
    /// Whether a template pixel of gray value `value` is scored.
    pub fn selects(self, value: u8) -> bool {
        (self.lower..=self.upper).contains(&value)
    }
}

/// Workflow #396 REC-7: the integer sums over a template's scored pixels (every pixel, or the
/// pixels its mask selects), read from its gray image as a search reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplatePixelSums {
    /// The number of scored pixels.
    pub count: u64,
    /// `sum(T)` over them.
    pub sum: u64,
    /// `sum(T^2)` over them.
    pub squared_sum: u64,
}

impl TemplatePixelSums {
    /// The sums of the template `template_png` decodes to.
    pub fn of_png(template_png: &[u8], mask: Option<TemplateMask>) -> RecognitionResult<Self> {
        Self::of_png_scaled(template_png, mask, resample::SCALE_IDENTITY_MILLI)
            .map(|(_, sums)| sums)
    }

    /// Workflow #396 REC-5: the size of the template `template_png` decodes to once resampled
    /// by `factor_milli` (1000: as declared), as every search resamples it, and the sums of its
    /// scored pixels.
    pub fn of_png_scaled(
        template_png: &[u8],
        mask: Option<TemplateMask>,
        factor_milli: u32,
    ) -> RecognitionResult<((u32, u32), Self)> {
        let template = scaled_template(&decode_template(template_png)?, factor_milli)?;
        let mut sums = Self {
            count: 0,
            sum: 0,
            squared_sum: 0,
        };
        for value in template.as_raw() {
            if mask.is_none_or(|mask| mask.selects(*value)) {
                let value = u64::from(*value);
                sums.count += 1;
                sums.sum += value;
                sums.squared_sum += value * value;
            }
        }
        Ok((template.dimensions(), sums))
    }

    /// The `ccorr_normed` score of this template at any window of one constant, non-zero
    /// brightness: `sum(T) / sqrt(count * sum(T^2))`, which does not depend on that brightness.
    /// 0 when every scored pixel is black (the score of every window is then 0).
    pub fn flat_field_score(&self) -> f64 {
        if self.squared_sum == 0 {
            return 0.0;
        }
        self.sum as f64 / (self.count as f64 * self.squared_sum as f64).sqrt()
    }

    /// Whether the scored pixels are not all of one value, as a `ccoeff_normed` template needs.
    pub fn has_variance(&self) -> bool {
        u128::from(self.count) * u128::from(self.squared_sum)
            > u128::from(self.sum) * u128::from(self.sum)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorMatch {
    pub distance: f32,
    pub mean: [u8; 3],
}

// Workflow #373 NAV-5: a Runtime may keep a frame's scene for a later evaluation of another
// package (M-373 §5.2 item 1).
#[derive(Debug, Clone)]
pub struct Scene {
    rgb: RgbImage,
    gray: GrayImage,
    /// Workflow #392 DA-2b-A: where a package's base regions lie in this scene, when the display
    /// adapter brought it from a translated frame; `None` for a scene whose pixels are the base's
    /// (every scene built from pixels).
    layout: Option<Arc<dyn SceneLayout>>,
    /// Workflow #392 RM-1: the size (width, height) of the frame the display adapter's frame gate
    /// resampled this scene from (a pure scale, F-3b and a translation alike); `None` for a scene
    /// whose pixels are a frame's own (every scene built from pixels, and the gate's identity).
    resampled_from: Option<(u32, u32)>,
    /// Workflow #392 RM-1: the smoothed gray regions the second comparisons on this scene searched,
    /// kept for the next one in the same region; the scene's own planes are never changed. Fix
    /// round 1 (the coordinator's ruling of 12-06, item 12): only a scene the frame gate resampled
    /// keeps them ([`Scene::with_resampled_from`] makes the store); every other scene has none and
    /// allocates nothing.
    smoothed: Option<SmoothedRegions>,
}

/// Workflow #392 RM-1: a scene's smoothed gray regions, by their bounds (left, top, width, height)
/// in the scene, each the same part of the whole gray plane smoothed ([`smoothing`]). Clones of a
/// scene share them, as they share its pixels.
#[derive(Clone, Default)]
struct SmoothedRegions(Arc<Mutex<Vec<SmoothedRegion>>>);

/// Workflow #392 RM-1: one smoothed region of a scene: its bounds (left, top, width, height) and
/// its pixels.
type SmoothedRegion = ((u32, u32, u32, u32), GrayImage);

impl fmt::Debug for SmoothedRegions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SmoothedRegions")
    }
}

/// Workflow #392 DA-2b-A (`contracts/display-adapter.md` sections 4 and 8): what a scene the
/// display adapter brought from a translated frame (its scale frame, larger than the base) says
/// of where a package's base regions lie in it. The adapter's map is the one implementation; a
/// recognition evaluator asks it for every region it reads, and a scene without one is read in
/// base pixels, as before.
pub trait SceneLayout: fmt::Debug + Send + Sync {
    /// Two layouts of one key place every region alike.
    fn key(&self) -> SceneLayoutKey;

    /// `region`, in the package's base pixels, in the scene's pixels; a refusal is the display
    /// adapter's own outcome (`display_map_unresolved`). Workflow #522 S4b: `anchor` is the anchor
    /// the package declares for the region (`display_anchor`), with which the whole region moves
    /// and keeps its size (a positional box wholly inside the scene, else refused); `None` places
    /// it as before.
    fn place(
        &self,
        region: Rect,
        class: SceneRegionClass,
        anchor: Option<actingcommand_contract::DisplayAnchor>,
    ) -> Result<Rect, actingcommand_contract::outcome::Outcome>;
}

/// Workflow #392 DA-2b-A: the identity of a [`SceneLayout`]: the base's size, the anchor area and
/// the frame area in the scale space, which are all a region's place depends on. Workflow #522
/// S4b: and the kind of the rule the map was built by, since a search hint without an anchor is
/// placed otherwise under a rule by `factor` than under another rule that gives the same map.
pub type SceneLayoutKey = [i64; 11];

/// Workflow #392 DA-2b-A (`contracts/display-adapter.md` section 4): how a region is placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SceneRegionClass {
    /// A search hint (a template's area, a text to locate, a shared read's region): corner by
    /// corner, so it may stretch.
    SearchHint,
    /// A positional box (a plain text area, a colour probe, a slot, a still-frame region, an
    /// input box; Workflow #392 DA-2b-S fix round 1: a readable band and a scan's track, which a
    /// scan measures by): moved whole with the zone of its centre, its size kept.
    Positional,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenePixelFormat {
    Rgb8,
    Rgba8,
}

impl Scene {
    pub fn from_png(png: &[u8]) -> RecognitionResult<Scene> {
        let image = image::load_from_memory_with_format(png, ImageFormat::Png)
            .map_err(|err| decode_error("scene PNG", err))?;
        Ok(Self::from_image(image))
    }

    fn from_image(image: DynamicImage) -> Self {
        // Derive gray at the source depth before moving an existing RGB8 plane into the scene.
        let gray = image.to_luma8();
        Self {
            rgb: image.into_rgb8(),
            gray,
            layout: None,
            resampled_from: None,
            smoothed: None,
        }
    }

    pub fn from_pixels(
        width: u32,
        height: u32,
        pixels: &[u8],
        pixel_format: ScenePixelFormat,
    ) -> RecognitionResult<Scene> {
        match pixel_format {
            ScenePixelFormat::Rgb8 => Self::from_rgb8(width, height, pixels),
            ScenePixelFormat::Rgba8 => Self::from_rgba8(width, height, pixels),
        }
    }

    pub fn from_rgb8(width: u32, height: u32, pixels: &[u8]) -> RecognitionResult<Scene> {
        validate_pixels(width, height, pixels.len(), 3, "RGB8")?;
        let rgb = RgbImage::from_raw(width, height, pixels.to_vec())
            .ok_or_else(|| RecognitionError::fatal("failed to build RGB8 scene from raw pixels"))?;
        Ok(Self::from_image(DynamicImage::ImageRgb8(rgb)))
    }

    pub fn from_rgba8(width: u32, height: u32, pixels: &[u8]) -> RecognitionResult<Scene> {
        validate_pixels(width, height, pixels.len(), 4, "RGBA8")?;
        let rgba =
            ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, pixels).ok_or_else(|| {
                RecognitionError::fatal("failed to build RGBA8 scene from raw pixels")
            })?;
        // image 0.25.10 drops alpha before applying the same RGB luma transform. ConvertBuffer
        // only drops alpha here; keep DynamicImage's color-space-aware conversion for gray.
        Ok(Self::from_image(DynamicImage::ImageRgb8(rgba.convert())))
    }

    /// Workflow #392 DA-2b-A: this scene, brought by the display adapter from a translated
    /// frame, with the layout that places a package's base regions in it.
    pub fn with_layout(mut self, layout: Arc<dyn SceneLayout>) -> Self {
        self.layout = Some(layout);
        self
    }

    /// Workflow #392 DA-2b-A: where a package's base regions lie in this scene; `None` when its
    /// pixels are the base's.
    pub fn layout(&self) -> Option<&dyn SceneLayout> {
        self.layout.as_deref()
    }

    /// Workflow #392 RM-1 (`contracts/display-adapter.md` section 8): this scene, which the display
    /// adapter's frame gate resampled from a frame of `size` (width, height). Its pixels are not
    /// changed; a template evaluation may compare a template that did not reach its bar on it once
    /// more, both sides smoothed ([`Self::smoothed_match_template_with_metric`] and the two beside
    /// it). The scene keeps the smoothed regions those comparisons search from here on; a scene
    /// that is not marked keeps none.
    pub fn with_resampled_from(mut self, size: (u32, u32)) -> Self {
        self.resampled_from = Some(size);
        self.smoothed.get_or_insert_default();
        self
    }

    /// Workflow #392 RM-1: the size of the frame the frame gate resampled this scene from; `None`
    /// for a scene whose pixels are a frame's own.
    pub fn resampled_from(&self) -> Option<(u32, u32)> {
        self.resampled_from
    }

    pub fn width(&self) -> u32 {
        self.rgb.width()
    }

    pub fn height(&self) -> u32 {
        self.rgb.height()
    }

    pub fn rgb8_pixels(&self) -> &[u8] {
        self.rgb.as_raw()
    }

    pub fn match_template(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
    ) -> RecognitionResult<TemplateMatch> {
        self.match_template_with_metric(
            template_png,
            region,
            MatchMetric::CrossCorrelationNormalized,
        )
    }

    pub fn match_template_with_metric(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
        metric: MatchMetric,
    ) -> RecognitionResult<TemplateMatch> {
        let (search, template, offset_x, offset_y) =
            self.prepare_template_match(template_png, region)?;
        best_template_match(&search, &template, metric, offset_x, offset_y)
    }

    /// Workflow #392 RM-1 (`contracts/display-adapter.md` section 8): the second comparison of
    /// [`Self::match_template_with_metric`] on a resampled scene, by the same search over the same
    /// region, both sides smoothed by the one kernel ([`smoothing`]): the region's gray plane,
    /// smoothed where its pixels reach past it into the scene, and the template alone. A template
    /// as large as its region along either axis (one compared at a fixed place) is searched in the
    /// region widened by a pixel on each side, within the scene. The scene's own planes do not
    /// change, and the smoothed region is kept with the scene for the next one.
    pub fn smoothed_match_template_with_metric(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
        metric: MatchMetric,
    ) -> RecognitionResult<TemplateMatch> {
        let (search, template, offset_x, offset_y) =
            self.prepare_smoothed_match(template_png, region)?;
        best_template_match(&search, &template, metric, offset_x, offset_y)
    }

    /// Select the highest scoring candidate that also satisfies the same-frame predicate.
    /// Ties retain the first (y, x) position. An incomplete search returns an error.
    pub fn match_template_with_filter(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
        metric: MatchMetric,
        threshold: f32,
        accept: impl FnMut(TemplateMatch) -> RecognitionResult<bool>,
    ) -> RecognitionResult<TemplateMatchSelection> {
        if !threshold.is_finite() || !(0.0..=1.0).contains(&threshold) {
            return Err(RecognitionError::fatal(
                "template threshold must be in 0..=1",
            ));
        }
        let (search, template, offset_x, offset_y) =
            self.prepare_template_match(template_png, region)?;
        select_template_match(
            &search, &template, metric, offset_x, offset_y, threshold, accept,
        )
    }

    /// Workflow #392 RM-1: the second comparison of [`Self::match_template_with_filter`] on a
    /// resampled scene, both sides smoothed and the region widened as
    /// [`Self::smoothed_match_template_with_metric`] smooths and widens them; `accept` reads what it
    /// reads of the scene (its colour, its brightness) on the scene's own pixels.
    pub fn smoothed_match_template_with_filter(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
        metric: MatchMetric,
        threshold: f32,
        accept: impl FnMut(TemplateMatch) -> RecognitionResult<bool>,
    ) -> RecognitionResult<TemplateMatchSelection> {
        if !threshold.is_finite() || !(0.0..=1.0).contains(&threshold) {
            return Err(RecognitionError::fatal(
                "template threshold must be in 0..=1",
            ));
        }
        let (search, template, offset_x, offset_y) =
            self.prepare_smoothed_match(template_png, region)?;
        select_template_match(
            &search, &template, metric, offset_x, offset_y, threshold, accept,
        )
    }

    /// Workflow #396 REC-2: the exact score of every position of `template_png` in `region`
    /// (the whole frame when `None`), within the 5 s search limit read on `clock`. `stage`
    /// names the search a passed limit reports: `Exact`, or `JointTemplateColor` when the
    /// selection also checks a relative color. The region's transforms are kept in `spectra`
    /// for the next template searched in the same region of this frame. REC-7: with `mask`,
    /// only the template pixels it selects are scored.
    #[allow(clippy::too_many_arguments)]
    pub fn exact_score_map(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
        metric: MatchMetric,
        stage: TemplateMatchTimingStage,
        mask: Option<TemplateMask>,
        spectra: &mut RegionSpectra,
        clock: &SearchClock,
    ) -> RecognitionResult<ExactScoreMap> {
        let (search, template, offset_x, offset_y) =
            self.prepare_template_match(template_png, region)?;
        let deadline = TemplateMatchDeadline::with_clock(TEMPLATE_MATCH_TIMEOUT, clock.clone());
        let engine = exact_score::choose_engine(&search, &template);
        ExactScoreMap::compute(
            exact_score::ScoreSearch {
                search: &search,
                template: &template,
                metric,
                mask,
                mask_source: None,
                offset_x,
                offset_y,
            },
            engine,
            Some(spectra),
            deadline,
            stage,
        )
    }

    /// Every position of the template in `region` whose score reaches `threshold` and that
    /// `accept` admits, after overlap suppression: [`Scene::match_template_all_scaled`] with no
    /// mask and the declared template alone (factor 1000), its own region transforms and the
    /// system's monotonic clock.
    pub fn match_template_all(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
        metric: MatchMetric,
        threshold: f32,
        suppress_iou_milli: u16,
        mut accept: impl FnMut(TemplateMatch) -> RecognitionResult<bool>,
    ) -> RecognitionResult<TemplateSearch> {
        Ok(
            match self.match_template_all_scaled(
                template_png,
                region,
                metric,
                None,
                &[resample::SCALE_IDENTITY_MILLI],
                threshold,
                suppress_iou_milli,
                |found| accept(found.matched),
                &mut RegionSpectra::default(),
                &SearchClock::system(),
            )? {
                TemplateSearch::Complete(matches) => TemplateSearch::Complete(
                    matches.into_iter().map(|found| found.matched).collect(),
                ),
                TemplateSearch::Incomplete { found, limit } => {
                    TemplateSearch::Incomplete { found, limit }
                }
            },
        )
    }

    /// Workflow #404 FS-1: every match of `template_png` in `region` (the whole frame when
    /// `None`), resampled by each of `factors_milli` (1000: as declared) and, with `mask`,
    /// scoring only the template pixels it selects, after overlap suppression across the
    /// factors.
    ///
    /// Every position is scored on the exact score map of each factor
    /// ([`Scene::exact_score_maps`]): the cheaper of the direct and the transform engine, with
    /// the direct scorer's scores bit for bit, never through the downsampled pyramid. A
    /// position is a match when its normalized score reaches `threshold` and `accept` admits it;
    /// `accept` is asked map by map in the order of the factors, row-major in each
    /// ([`ScaledScoreMaps::matches_at_least`]). The matches are taken greedily by score
    /// descending, then the earlier factor, then `y`, then `x`, and a match is suppressed when
    /// `1000 * intersection > suppress_iou_milli * union` with one already taken, over the
    /// resampled boxes in integer arithmetic ([`ScaledScoreMaps::suppress_overlaps`]): one object
    /// found at several factors is one match, and `0` suppresses any overlap. Scoring,
    /// collecting, sorting and suppressing count against one 5 s limit read on `clock`; a search
    /// that runs out of it is [`TemplateSearch::Incomplete`], never a partial list. The region's
    /// transforms are kept in `spectra` and shared by every factor.
    #[allow(clippy::too_many_arguments)]
    pub fn match_template_all_scaled(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
        metric: MatchMetric,
        mask: Option<TemplateMask>,
        factors_milli: &[u32],
        threshold: f32,
        suppress_iou_milli: u16,
        mut accept: impl FnMut(ScaledMatch) -> RecognitionResult<bool>,
        spectra: &mut RegionSpectra,
        clock: &SearchClock,
    ) -> RecognitionResult<TemplateSearch<ScaledMatch>> {
        if !threshold.is_finite() || !(0.0..=1.0).contains(&threshold) {
            return Err(RecognitionError::fatal(
                "template threshold must be in 0..=1",
            ));
        }
        if suppress_iou_milli > 999 {
            return Err(RecognitionError::fatal(
                "template overlap suppression must be in 0..=999 milli",
            ));
        }
        let incomplete = |found| TemplateSearch::Incomplete {
            found,
            limit: TEMPLATE_MATCH_TIMEOUT,
        };
        // Only a passed limit carries timing; every other error stays an error.
        let maps = match self.exact_score_maps(
            template_png,
            region,
            metric,
            TemplateMatchTimingStage::Exact,
            mask,
            factors_milli,
            spectra,
            clock,
        ) {
            Ok(maps) => maps,
            Err(error) if error.timing().is_some() => return Ok(incomplete(0)),
            Err(error) => return Err(error),
        };
        let mut found = 0_usize;
        let matches = match maps.matches_at_least(threshold, |candidate| {
            let admitted = accept(candidate)?;
            found += usize::from(admitted);
            Ok(admitted)
        }) {
            Ok(matches) => matches,
            Err(error) if error.timing().is_some() => return Ok(incomplete(found)),
            Err(error) => return Err(error),
        };
        let found = matches.len();
        match maps.suppress_overlaps(matches, suppress_iou_milli) {
            Ok(taken) => Ok(TemplateSearch::Complete(taken)),
            Err(error) if error.timing().is_some() => Ok(incomplete(found)),
            Err(error) => Err(error),
        }
    }

    /// Workflow #396 REC-5: the exact score maps of `template_png` resampled by each of
    /// `factors_milli` (1000: as declared) with [`resample::resample`], in that order, over the
    /// same `region` (the whole frame when `None`) and within one 5 s search limit read on
    /// `clock`. Every resampled template must fit the region; the declared one need not when
    /// 1000 is not among the factors. The region's transforms are kept in `spectra` and shared by
    /// every factor; with `mask`, each resampled template scores the pixels it selects.
    #[allow(clippy::too_many_arguments)]
    pub fn exact_score_maps(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
        metric: MatchMetric,
        stage: TemplateMatchTimingStage,
        mask: Option<TemplateMask>,
        factors_milli: &[u32],
        spectra: &mut RegionSpectra,
        clock: &SearchClock,
    ) -> RecognitionResult<ScaledScoreMaps> {
        let declared = decode_template(template_png)?;
        let (search, offset_x, offset_y) = self.search_region(region)?;
        let deadline = TemplateMatchDeadline::with_clock(TEMPLATE_MATCH_TIMEOUT, clock.clone());
        let mut maps = Vec::with_capacity(factors_milli.len());
        for factor in factors_milli.iter().copied() {
            let template = scaled_template(&declared, factor)?;
            ensure_template_fits(&template, &search)?;
            let engine = exact_score::choose_engine(&search, &template);
            maps.push(
                ExactScoreMap::compute(
                    exact_score::ScoreSearch {
                        search: &search,
                        template: &template,
                        metric,
                        mask,
                        mask_source: None,
                        offset_x,
                        offset_y,
                    },
                    engine,
                    Some(&mut *spectra),
                    deadline.clone(),
                    stage,
                )?
                .with_scale(factor),
            );
        }
        ScaledScoreMaps::new(maps)
    }

    /// Workflow #392 RM-1 (`contracts/display-adapter.md` section 8): the second comparison of
    /// [`Self::exact_score_maps`] on a resampled scene, by the same maps over the same region, both
    /// sides smoothed by the one kernel ([`smoothing`]): the region's gray plane (smoothed where its
    /// pixels reach past it into the scene) and each resampled template alone, resampled first.
    /// A mask scores the pixels it selects of each resampled template before it was smoothed, so it
    /// scores the same pixels as the first comparison. When the region is as large as the largest
    /// resampled template along either axis (a template compared at a fixed place) it is widened by
    /// a pixel on each side, within the scene. The smoothed region's transforms are kept in
    /// `spectra` apart from the region's own ([`RegionSpectra`]).
    #[allow(clippy::too_many_arguments)]
    pub fn smoothed_exact_score_maps(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
        metric: MatchMetric,
        stage: TemplateMatchTimingStage,
        mask: Option<TemplateMask>,
        factors_milli: &[u32],
        spectra: &mut RegionSpectra,
        clock: &SearchClock,
    ) -> RecognitionResult<ScaledScoreMaps> {
        let declared = decode_template(template_png)?;
        let templates = factors_milli
            .iter()
            .map(|factor| scaled_template(&declared, *factor).map(|template| (*factor, template)))
            .collect::<RecognitionResult<Vec<_>>>()?;
        let largest = templates
            .iter()
            .fold((0, 0), |(width, height), (_, template)| {
                (width.max(template.width()), height.max(template.height()))
            });
        let bounds = self.smoothed_bounds(region, largest)?;
        let search = self.smoothed_region(bounds)?;
        let spectra = spectra.smoothed();
        let deadline = TemplateMatchDeadline::with_clock(TEMPLATE_MATCH_TIMEOUT, clock.clone());
        let mut maps = Vec::with_capacity(templates.len());
        for (factor, template) in &templates {
            let smoothed = smoothing::smooth_gray(template)?;
            ensure_template_fits(&smoothed, &search)?;
            let engine = exact_score::choose_engine(&search, &smoothed);
            maps.push(
                ExactScoreMap::compute(
                    exact_score::ScoreSearch {
                        search: &search,
                        template: &smoothed,
                        metric,
                        mask,
                        mask_source: Some(template),
                        offset_x: bounds.x,
                        offset_y: bounds.y,
                    },
                    engine,
                    Some(&mut *spectra),
                    deadline.clone(),
                    stage,
                )?
                .with_scale(*factor),
            );
        }
        ScaledScoreMaps::new(maps)
    }

    fn prepare_template_match(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
    ) -> RecognitionResult<(GrayImage, GrayImage, u32, u32)> {
        let template = decode_template(template_png)?;
        let (search, offset_x, offset_y) = self.search_region(region)?;
        ensure_template_fits(&template, &search)?;
        Ok((search, template, offset_x, offset_y))
    }

    /// Workflow #392 RM-1: [`Self::prepare_template_match`] of a second comparison: the smoothed
    /// gray image of `region`, widened for a template that fills it along either axis
    /// ([`Self::smoothed_bounds`]), the template smoothed alone, and the searched part's place.
    fn prepare_smoothed_match(
        &self,
        template_png: &[u8],
        region: Option<Rect>,
    ) -> RecognitionResult<(GrayImage, GrayImage, u32, u32)> {
        let template = decode_template(template_png)?;
        let bounds = self.smoothed_bounds(region, template.dimensions())?;
        let search = self.smoothed_region(bounds)?;
        let template = smoothing::smooth_gray(&template)?;
        ensure_template_fits(&template, &search)?;
        Ok((search, template, bounds.x, bounds.y))
    }

    /// Workflow #392 RM-1: the part of the scene a second comparison searches: `region` (the whole
    /// scene when `None`), refused as a first comparison refuses it; when it is as large as
    /// `template` (width, height) along either axis, a template compared at a fixed place, it is
    /// widened by [`SMOOTHED_WIDEN_PX`] on each side, cut at the scene's edges.
    fn smoothed_bounds(
        &self,
        region: Option<Rect>,
        template: (u32, u32),
    ) -> RecognitionResult<Bounds> {
        let bounds = match region {
            Some(rect) => validate_rect(rect, self.width(), self.height())?,
            None => Bounds {
                x: 0,
                y: 0,
                width: self.width(),
                height: self.height(),
            },
        };
        if bounds.width != template.0 && bounds.height != template.1 {
            return Ok(bounds);
        }
        let left = bounds.x.saturating_sub(SMOOTHED_WIDEN_PX);
        let top = bounds.y.saturating_sub(SMOOTHED_WIDEN_PX);
        let right = bounds
            .x
            .saturating_add(bounds.width)
            .saturating_add(SMOOTHED_WIDEN_PX)
            .min(self.width());
        let bottom = bounds
            .y
            .saturating_add(bounds.height)
            .saturating_add(SMOOTHED_WIDEN_PX)
            .min(self.height());
        Ok(Bounds {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }

    /// Workflow #392 RM-1: the gray plane's part `bounds` smoothed ([`smoothing::smooth_region`]),
    /// from the scene's regions smoothed before when one has these bounds; otherwise smoothed now
    /// and, on a scene the frame gate resampled, kept (fix round 1: a scene that is not marked
    /// keeps nothing).
    fn smoothed_region(&self, bounds: Bounds) -> RecognitionResult<GrayImage> {
        let key = (bounds.x, bounds.y, bounds.width, bounds.height);
        let Some(store) = &self.smoothed else {
            return smoothing::smooth_region(&self.gray, key);
        };
        let mut regions = store.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, smoothed)) = regions.iter().find(|(known, _)| *known == key) {
            return Ok(smoothed.clone());
        }
        let smoothed = smoothing::smooth_region(&self.gray, key)?;
        regions.push((key, smoothed.clone()));
        Ok(smoothed)
    }

    /// The gray image of `region` (the whole frame when `None`) and its place in the frame.
    fn search_region(&self, region: Option<Rect>) -> RecognitionResult<(GrayImage, u32, u32)> {
        Ok(match region {
            Some(rect) => {
                let bounds = validate_rect(rect, self.width(), self.height())?;
                (
                    imageops::crop_imm(&self.gray, bounds.x, bounds.y, bounds.width, bounds.height)
                        .to_image(),
                    bounds.x,
                    bounds.y,
                )
            }
            None => (self.gray.clone(), 0, 0),
        })
    }

    pub fn compare_color(&self, region: Rect, expected: [u8; 3]) -> RecognitionResult<ColorMatch> {
        let bounds = validate_rect(region, self.width(), self.height())?;
        let mut sum = [0_u64; 3];

        for y in bounds.y..bounds.y + bounds.height {
            for x in bounds.x..bounds.x + bounds.width {
                let pixel = self.rgb.get_pixel(x, y);
                sum[0] += u64::from(pixel[0]);
                sum[1] += u64::from(pixel[1]);
                sum[2] += u64::from(pixel[2]);
            }
        }

        let count = u64::from(bounds.width) * u64::from(bounds.height);
        let mean = [
            (sum[0] / count) as u8,
            (sum[1] / count) as u8,
            (sum[2] / count) as u8,
        ];
        let distance = euclidean_distance(mean, expected);

        Ok(ColorMatch { distance, mean })
    }
}

/// The best match of `template` in `search`, whose top-left corner lies at (`offset_x`,
/// `offset_y`) in the frame, under `metric`: a small `ccorr_normed` search by imageproc, a small
/// `ccoeff_normed` one by the exact score map, a large one of either through the pyramid.
fn best_template_match(
    search: &GrayImage,
    template: &GrayImage,
    metric: MatchMetric,
    offset_x: u32,
    offset_y: u32,
) -> RecognitionResult<TemplateMatch> {
    let use_fast_path = should_use_fast_path(search, template);
    let deadline = TemplateMatchDeadline::new(TEMPLATE_MATCH_TIMEOUT);

    match metric {
        MatchMetric::CrossCorrelationNormalized => {
            if use_fast_path {
                full_frame_pyramid_match(search, template, metric, offset_x, offset_y)
            } else {
                // The bounded ccorr path preserves the existing imageproc semantics.
                let response = match_template_map(
                    search,
                    template,
                    MatchTemplateMethod::CrossCorrelationNormalized,
                );
                deadline.check(
                    "ccorr_normed template match",
                    TemplateMatchTimingStage::ImageprocReturned,
                )?;
                let extremes = find_extremes(&response);
                template_match_from_candidate(
                    MatchCandidate {
                        x: extremes.max_value_location.0,
                        y: extremes.max_value_location.1,
                        raw_score: extremes.max_value,
                    },
                    template,
                    offset_x,
                    offset_y,
                )
            }
        }
        MatchMetric::CorrelationCoefficientNormalized => {
            if use_fast_path {
                full_frame_pyramid_match(search, template, metric, offset_x, offset_y)
            } else {
                // Workflow #396 REC-2: the exact score map gives the direct scorer's
                // scores bit for bit.
                let engine = exact_score::choose_engine(search, template);
                ExactScoreMap::compute(
                    exact_score::ScoreSearch {
                        search,
                        template,
                        metric,
                        mask: None,
                        mask_source: None,
                        offset_x,
                        offset_y,
                    },
                    engine,
                    None,
                    deadline,
                    TemplateMatchTimingStage::Exact,
                )?
                .best()
            }
        }
    }
}

/// The highest scoring candidate of `template` in `search` (at `offset_x`, `offset_y` in the
/// frame) that reaches `threshold` and that `accept` admits, and the best overall, on the exact
/// score map of the whole search. Ties retain the first (y, x) position.
fn select_template_match(
    search: &GrayImage,
    template: &GrayImage,
    metric: MatchMetric,
    offset_x: u32,
    offset_y: u32,
    threshold: f32,
    accept: impl FnMut(TemplateMatch) -> RecognitionResult<bool>,
) -> RecognitionResult<TemplateMatchSelection> {
    let deadline = TemplateMatchDeadline::new(TEMPLATE_MATCH_TIMEOUT);
    // Evaluate the full declared ROI within the existing deadline. A grayscale
    // shortlist cannot exclude a lower scoring candidate whose color is valid.
    // Workflow #396 REC-2: the exact score map gives the direct scorer's scores bit for
    // bit, and the selection visits the positions in the same order.
    let engine = exact_score::choose_engine(search, template);
    ExactScoreMap::compute(
        exact_score::ScoreSearch {
            search,
            template,
            metric,
            mask: None,
            mask_source: None,
            offset_x,
            offset_y,
        },
        engine,
        None,
        deadline,
        TemplateMatchTimingStage::JointTemplateColor,
    )?
    .select(threshold, accept)
}

/// A template no larger than the search area it is searched in.
fn ensure_template_fits(template: &GrayImage, search: &GrayImage) -> RecognitionResult<()> {
    if template.width() > search.width() || template.height() > search.height() {
        return Err(RecognitionError::fatal(format!(
            "template {}x{} exceeds search area {}x{}",
            template.width(),
            template.height(),
            search.width(),
            search.height()
        )));
    }
    Ok(())
}

/// Workflow #396 REC-5: a template's gray image resampled by `factor_milli` to
/// `round(width * factor / 1000)` by `round(height * factor / 1000)`; 1000 keeps it as declared.
fn scaled_template(template: &GrayImage, factor_milli: u32) -> RecognitionResult<GrayImage> {
    if factor_milli == resample::SCALE_IDENTITY_MILLI {
        return Ok(template.clone());
    }
    let width = resample::scaled_length(template.width(), factor_milli);
    let height = resample::scaled_length(template.height(), factor_milli);
    if width == 0 || height == 0 {
        return Err(RecognitionError::fatal(format!(
            "template {}x{} scaled by {factor_milli} milli has no pixel",
            template.width(),
            template.height()
        )));
    }
    resample::resample(template, width, height)
}

fn exact_metric_match(
    search: &GrayImage,
    template: &GrayImage,
    metric: MatchMetric,
    offset_x: u32,
    offset_y: u32,
    window: SearchWindow,
    deadline: &TemplateMatchDeadline,
) -> RecognitionResult<TemplateMatch> {
    let candidate = WindowScorer::new(search, template, metric)?
        .candidates(window, 1, deadline, TemplateMatchTimingStage::Exact)?
        .into_iter()
        .next()
        .ok_or_else(|| RecognitionError::fatal("template match produced no candidates"))?;
    template_match_from_candidate(candidate, template, offset_x, offset_y)
}

fn full_frame_pyramid_match(
    search: &GrayImage,
    template: &GrayImage,
    metric: MatchMetric,
    offset_x: u32,
    offset_y: u32,
) -> RecognitionResult<TemplateMatch> {
    let deadline = TemplateMatchDeadline::new(TEMPLATE_MATCH_TIMEOUT);
    full_frame_pyramid_match_with_deadline(search, template, metric, offset_x, offset_y, &deadline)
}

fn full_frame_pyramid_match_with_deadline(
    search: &GrayImage,
    template: &GrayImage,
    metric: MatchMetric,
    offset_x: u32,
    offset_y: u32,
    deadline: &TemplateMatchDeadline,
) -> RecognitionResult<TemplateMatch> {
    let factor = choose_downsample_factor(search, template);
    if factor <= 1 {
        return exact_metric_match(
            search,
            template,
            metric,
            offset_x,
            offset_y,
            SearchWindow::full(search, template),
            deadline,
        );
    }

    let coarse_search = downsample_gray(search, factor);
    let coarse_template = downsample_gray(template, factor);
    if coarse_template.width() > coarse_search.width()
        || coarse_template.height() > coarse_search.height()
    {
        return exact_metric_match(
            search,
            template,
            metric,
            offset_x,
            offset_y,
            SearchWindow::full(search, template),
            deadline,
        );
    }

    let coarse_candidates = WindowScorer::new(&coarse_search, &coarse_template, metric)?
        .candidates(
            SearchWindow::full(&coarse_search, &coarse_template),
            refinement_candidate_limit(template, factor),
            deadline,
            TemplateMatchTimingStage::Coarse,
        )?;
    let full_window = SearchWindow::full(search, template);
    let radius = factor * FULL_FRAME_REFINE_RADIUS_MULTIPLIER;
    let mut refined = Vec::new();
    if !coarse_candidates.is_empty() {
        // All refinement windows use the same full-resolution pixels. Rank each
        // window separately, in coarse order, even when their positions overlap.
        let scorer = WindowScorer::new(search, template, metric)?;
        for candidate in coarse_candidates {
            let approx_x = candidate.x.saturating_mul(factor);
            let approx_y = candidate.y.saturating_mul(factor);
            let window = full_window.around(approx_x, approx_y, radius);
            let best =
                scorer.candidates(window, 1, deadline, TemplateMatchTimingStage::Refinement)?;
            refined.extend(best);
        }
    }

    let candidate = refined
        .into_iter()
        .max_by(|a, b| a.raw_score.total_cmp(&b.raw_score))
        .ok_or_else(|| {
            RecognitionError::fatal("full-frame template match produced no candidates")
        })?;
    template_match_from_candidate(candidate, template, offset_x, offset_y)
}

/// Whether `taken` suppresses `candidate`: `1000 * intersection > suppress_iou_milli * union`,
/// with areas in integer pixels.
fn overlap_suppresses(
    taken: &TemplateMatch,
    candidate: &TemplateMatch,
    suppress_iou_milli: u16,
) -> bool {
    let area = |rect: &TemplateMatch| i64::from(rect.width) * i64::from(rect.height);
    let width = (i64::from(taken.x) + i64::from(taken.width))
        .min(i64::from(candidate.x) + i64::from(candidate.width))
        - i64::from(taken.x).max(i64::from(candidate.x));
    let height = (i64::from(taken.y) + i64::from(taken.height))
        .min(i64::from(candidate.y) + i64::from(candidate.height))
        - i64::from(taken.y).max(i64::from(candidate.y));
    let intersection = width.max(0) * height.max(0);
    let union = area(taken) + area(candidate) - intersection;
    1000 * intersection > i64::from(suppress_iou_milli) * union
}

fn refinement_candidate_limit(template: &GrayImage, factor: u32) -> usize {
    let diameter = u64::from(factor.saturating_mul(2).saturating_add(1));
    let work_per_candidate = diameter
        .saturating_mul(diameter)
        .saturating_mul(u64::from(template.width()))
        .saturating_mul(u64::from(template.height()))
        .max(1);
    let budget_limit = FULL_FRAME_REFINEMENT_WORK_TARGET / work_per_candidate;
    usize::try_from(budget_limit)
        .unwrap_or(FULL_FRAME_MAX_COARSE_CANDIDATES)
        .clamp(
            FULL_FRAME_MIN_COARSE_CANDIDATES,
            FULL_FRAME_MAX_COARSE_CANDIDATES,
        )
}

fn template_match_from_candidate(
    candidate: MatchCandidate,
    template: &GrayImage,
    offset_x: u32,
    offset_y: u32,
) -> RecognitionResult<TemplateMatch> {
    let x = i32::try_from(offset_x + candidate.x)
        .map_err(|_| RecognitionError::fatal("template match x coordinate exceeds i32 range"))?;
    let y = i32::try_from(offset_y + candidate.y)
        .map_err(|_| RecognitionError::fatal("template match y coordinate exceeds i32 range"))?;

    Ok(TemplateMatch {
        x,
        y,
        width: i32::try_from(template.width())
            .map_err(|_| RecognitionError::fatal("template match width exceeds i32 range"))?,
        height: i32::try_from(template.height())
            .map_err(|_| RecognitionError::fatal("template match height exceeds i32 range"))?,
        raw_score: candidate.raw_score,
        score: normalize_ncc_score(candidate.raw_score),
    })
}

struct WindowScorer<'a> {
    search: &'a GrayImage,
    template: TemplateStats,
    integrals: IntegralImages,
    metric: MatchMetric,
}

impl<'a> WindowScorer<'a> {
    fn new(
        search: &'a GrayImage,
        template: &GrayImage,
        metric: MatchMetric,
    ) -> RecognitionResult<Self> {
        Ok(Self {
            search,
            template: TemplateStats::new(template, metric)?,
            integrals: IntegralImages::new(search),
            metric,
        })
    }

    fn candidates(
        &self,
        window: SearchWindow,
        limit: usize,
        deadline: &TemplateMatchDeadline,
        stage: TemplateMatchTimingStage,
    ) -> RecognitionResult<Vec<MatchCandidate>> {
        let limit = limit.max(1);
        let mut candidates = Vec::new();

        for y in window.min_y..=window.max_y {
            deadline.check("template match", stage)?;
            for x in window.min_x..=window.max_x {
                let raw_score = score_window(
                    self.search,
                    &self.template,
                    &self.integrals,
                    self.metric,
                    x,
                    y,
                );
                push_candidate(&mut candidates, MatchCandidate { x, y, raw_score }, limit);
            }
        }

        if candidates.is_empty() {
            candidates.push(MatchCandidate {
                x: window.min_x,
                y: window.min_y,
                raw_score: 0.0,
            });
        }
        Ok(candidates)
    }
}

fn score_window(
    search: &GrayImage,
    template: &TemplateStats,
    integrals: &IntegralImages,
    metric: MatchMetric,
    x: u32,
    y: u32,
) -> f32 {
    let image_sum = integrals.sum(x, y, template.width, template.height);
    let image_sq_sum = integrals.squared_sum(x, y, template.width, template.height);
    let dot = dot_product(search, template, x, y);
    score_from_sums(template, metric, dot, image_sum, image_sq_sum)
}

/// The raw score of one position from its exact sums: `dot` is `sum(T * I)`, `image_sum` and
/// `image_sq_sum` are the window's `sum(I)` and `sum(I^2)`.
fn score_from_sums(
    template: &TemplateStats,
    metric: MatchMetric,
    dot: f64,
    image_sum: f64,
    image_sq_sum: f64,
) -> f32 {
    let raw = match metric {
        MatchMetric::CrossCorrelationNormalized => {
            let denominator = (image_sq_sum * template.squared_sum).sqrt();
            if denominator <= f64::EPSILON {
                0.0
            } else {
                dot / denominator
            }
        }
        MatchMetric::CorrelationCoefficientNormalized => {
            let count = template.count;
            let window_norm_sq = image_sq_sum - (image_sum * image_sum / count);
            if window_norm_sq <= f64::EPSILON {
                0.0
            } else {
                let numerator = dot - template.mean * image_sum;
                numerator / (window_norm_sq.sqrt() * template.centered_norm_sq.sqrt())
            }
        }
    };

    if raw.is_finite() { raw as f32 } else { 0.0 }
}

fn dot_product(search: &GrayImage, template: &TemplateStats, x: u32, y: u32) -> f64 {
    let search_width = search.width() as usize;
    let x = x as usize;
    let y = y as usize;
    let template_width = template.width as usize;
    let template_height = template.height as usize;
    let search_pixels = search.as_raw();
    let mut dot = 0.0;

    for ty in 0..template_height {
        let search_start = (y + ty) * search_width + x;
        let template_start = ty * template_width;
        let search_row = &search_pixels[search_start..search_start + template_width];
        let template_row = &template.values[template_start..template_start + template_width];
        for (image, template) in search_row.iter().zip(template_row.iter()) {
            dot += f64::from(*image) * template;
        }
    }
    dot
}

fn push_candidate(candidates: &mut Vec<MatchCandidate>, candidate: MatchCandidate, limit: usize) {
    candidates.push(candidate);
    candidates.sort_by(|a, b| b.raw_score.total_cmp(&a.raw_score));
    candidates.truncate(limit);
}

fn should_use_fast_path(search: &GrayImage, template: &GrayImage) -> bool {
    estimated_work(
        search.width(),
        search.height(),
        template.width(),
        template.height(),
    ) > FULL_FRAME_FAST_PATH_WORK_THRESHOLD
}

fn choose_downsample_factor(search: &GrayImage, template: &GrayImage) -> u32 {
    let mut factor = 1;
    while factor < FULL_FRAME_MAX_DOWNSAMPLE {
        let next = factor * 2;
        let work = estimated_work(
            scaled_dim(search.width(), next),
            scaled_dim(search.height(), next),
            scaled_dim(template.width(), next),
            scaled_dim(template.height(), next),
        );
        factor = next;
        if work <= FULL_FRAME_COARSE_WORK_TARGET {
            break;
        }
    }
    factor
}

fn downsample_gray(image: &GrayImage, factor: u32) -> GrayImage {
    imageops::resize(
        image,
        scaled_dim(image.width(), factor),
        scaled_dim(image.height(), factor),
        imageops::FilterType::Triangle,
    )
}

fn scaled_dim(value: u32, factor: u32) -> u32 {
    value.div_ceil(factor).max(1)
}

fn estimated_work(
    search_width: u32,
    search_height: u32,
    template_width: u32,
    template_height: u32,
) -> u64 {
    if template_width > search_width || template_height > search_height {
        return 0;
    }
    let output_width = u64::from(search_width - template_width + 1);
    let output_height = u64::from(search_height - template_height + 1);
    output_width * output_height * u64::from(template_width) * u64::from(template_height)
}

#[derive(Debug, Clone, Copy)]
struct SearchWindow {
    min_x: u32,
    max_x: u32,
    min_y: u32,
    max_y: u32,
}

impl SearchWindow {
    fn full(search: &GrayImage, template: &GrayImage) -> Self {
        Self {
            min_x: 0,
            max_x: search.width() - template.width(),
            min_y: 0,
            max_y: search.height() - template.height(),
        }
    }

    fn around(self, x: u32, y: u32, radius: u32) -> Self {
        Self {
            min_x: x.saturating_sub(radius).max(self.min_x),
            max_x: x.saturating_add(radius).min(self.max_x),
            min_y: y.saturating_sub(radius).max(self.min_y),
            max_y: y.saturating_add(radius).min(self.max_y),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct MatchCandidate {
    x: u32,
    y: u32,
    raw_score: f32,
}

struct TemplateStats {
    width: u32,
    height: u32,
    count: f64,
    values: Vec<f64>,
    mean: f64,
    squared_sum: f64,
    centered_norm_sq: f64,
}

impl TemplateStats {
    fn new(template: &GrayImage, metric: MatchMetric) -> RecognitionResult<Self> {
        let values = template
            .as_raw()
            .iter()
            .map(|value| f64::from(*value))
            .collect::<Vec<_>>();
        let count = values.len() as f64;
        let sum: f64 = values.iter().sum();
        let squared_sum: f64 = values.iter().map(|value| value * value).sum();
        let mean = sum / count;
        let centered_norm_sq = squared_sum - (sum * sum / count);
        if metric == MatchMetric::CorrelationCoefficientNormalized
            && centered_norm_sq <= f64::EPSILON
        {
            return Err(RecognitionError::fatal(
                "ccoeff_normed template must have non-zero variance",
            ));
        }
        Ok(Self {
            width: template.width(),
            height: template.height(),
            count,
            values,
            mean,
            squared_sum,
            centered_norm_sq,
        })
    }

    /// Workflow #396 REC-7: the statistics over the pixels `mask` selects; `values` holds 0 for
    /// every other pixel. Workflow #392 RM-1: the mask selects by the values of `selection`, of the
    /// template's size (the template itself, or the template before a second comparison smoothed
    /// it).
    fn masked(
        template: &GrayImage,
        selection: &GrayImage,
        mask: TemplateMask,
        metric: MatchMetric,
    ) -> RecognitionResult<Self> {
        let values = template
            .as_raw()
            .iter()
            .zip(selection.as_raw())
            .map(|(value, by)| {
                if mask.selects(*by) {
                    f64::from(*value)
                } else {
                    0.0
                }
            })
            .collect::<Vec<_>>();
        let selected = selection
            .as_raw()
            .iter()
            .filter(|value| mask.selects(**value))
            .count();
        if selected == 0 {
            return Err(RecognitionError::fatal(
                "template mask selects no template pixel",
            ));
        }
        let count = selected as f64;
        let sum: f64 = values.iter().sum();
        let squared_sum: f64 = values.iter().map(|value| value * value).sum();
        let mean = sum / count;
        let centered_norm_sq = squared_sum - (sum * sum / count);
        if metric == MatchMetric::CorrelationCoefficientNormalized
            && centered_norm_sq <= f64::EPSILON
        {
            return Err(RecognitionError::fatal(
                "ccoeff_normed template must have non-zero variance inside its mask",
            ));
        }
        Ok(Self {
            width: template.width(),
            height: template.height(),
            count,
            values,
            mean,
            squared_sum,
            centered_norm_sq,
        })
    }
}

struct IntegralImages {
    stride: usize,
    sum: Vec<f64>,
    squared_sum: Vec<f64>,
}

impl IntegralImages {
    fn new(image: &GrayImage) -> Self {
        let width = image.width() as usize;
        let height = image.height() as usize;
        let stride = width + 1;
        let mut sum = vec![0.0; stride * (height + 1)];
        let mut squared_sum = vec![0.0; stride * (height + 1)];
        let pixels = image.as_raw();

        for y in 0..height {
            let mut row_sum = 0.0;
            let mut row_squared_sum = 0.0;
            for x in 0..width {
                let value = f64::from(pixels[y * width + x]);
                row_sum += value;
                row_squared_sum += value * value;
                let current = (y + 1) * stride + x + 1;
                let above = y * stride + x + 1;
                sum[current] = sum[above] + row_sum;
                squared_sum[current] = squared_sum[above] + row_squared_sum;
            }
        }

        Self {
            stride,
            sum,
            squared_sum,
        }
    }

    fn sum(&self, x: u32, y: u32, width: u32, height: u32) -> f64 {
        self.rect_sum(&self.sum, x, y, width, height)
    }

    fn squared_sum(&self, x: u32, y: u32, width: u32, height: u32) -> f64 {
        self.rect_sum(&self.squared_sum, x, y, width, height)
    }

    fn rect_sum(&self, data: &[f64], x: u32, y: u32, width: u32, height: u32) -> f64 {
        let x1 = x as usize;
        let y1 = y as usize;
        let x2 = x1 + width as usize;
        let y2 = y1 + height as usize;
        data[y2 * self.stride + x2] - data[y1 * self.stride + x2] - data[y2 * self.stride + x1]
            + data[y1 * self.stride + x1]
    }
}

#[derive(Clone)]
struct TemplateMatchDeadline {
    started: Instant,
    timeout: Duration,
    clock: SearchClock,
}

impl TemplateMatchDeadline {
    fn new(timeout: Duration) -> Self {
        Self::with_clock(timeout, SearchClock::system())
    }

    fn with_clock(timeout: Duration, clock: SearchClock) -> Self {
        Self {
            started: clock.now(),
            timeout,
            clock,
        }
    }

    fn check(&self, label: &str, stage: TemplateMatchTimingStage) -> RecognitionResult<()> {
        let elapsed = self.clock.now().saturating_duration_since(self.started);
        if elapsed > self.timeout {
            let mut error = RecognitionError::fatal(format!(
                "{label} exceeded {} ms deadline",
                self.timeout.as_millis()
            ));
            let elapsed_us = u64::try_from(elapsed.as_micros()).ok();
            let limit_us = u64::try_from(self.timeout.as_micros()).ok();
            error.timing = Some(TemplateMatchTiming {
                stage,
                elapsed_us,
                limit_us,
                incomplete: (elapsed_us.is_none() || limit_us.is_none())
                    .then_some(TemplateMatchTimingIssue::DurationOverflow),
            });
            return Err(error);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
struct Bounds {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

fn validate_rect(rect: Rect, frame_width: u32, frame_height: u32) -> RecognitionResult<Bounds> {
    if rect.x < 0 || rect.y < 0 {
        return Err(RecognitionError::fatal(format!(
            "rect coordinates must be non-negative: ({}, {})",
            rect.x, rect.y
        )));
    }
    if rect.width <= 0 || rect.height <= 0 {
        return Err(RecognitionError::fatal(format!(
            "rect dimensions must be positive: {}x{}",
            rect.width, rect.height
        )));
    }

    let x = rect.x as u32;
    let y = rect.y as u32;
    let width = rect.width as u32;
    let height = rect.height as u32;
    let right = x
        .checked_add(width)
        .ok_or_else(|| RecognitionError::fatal("rect x + width overflows u32"))?;
    let bottom = y
        .checked_add(height)
        .ok_or_else(|| RecognitionError::fatal("rect y + height overflows u32"))?;

    if right > frame_width || bottom > frame_height {
        return Err(RecognitionError::fatal(format!(
            "rect {}x{} at ({}, {}) exceeds frame {}x{}",
            width, height, x, y, frame_width, frame_height
        )));
    }

    Ok(Bounds {
        x,
        y,
        width,
        height,
    })
}

fn validate_pixels(
    width: u32,
    height: u32,
    len: usize,
    bytes_per_pixel: usize,
    label: &str,
) -> RecognitionResult<()> {
    if width == 0 || height == 0 {
        return Err(RecognitionError::fatal(format!(
            "{label} scene dimensions must be non-zero: {width}x{height}"
        )));
    }
    let expected = usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|pixels| pixels.checked_mul(bytes_per_pixel))
        .ok_or_else(|| {
            RecognitionError::fatal(format!(
                "{label} scene dimensions overflow: {width}x{height}"
            ))
        })?;
    if len != expected {
        return Err(RecognitionError::fatal(format!(
            "{label} scene pixel length mismatch for {width}x{height}: got {len}, expected {expected}"
        )));
    }
    Ok(())
}

fn decode_error(label: &str, err: ImageError) -> RecognitionError {
    RecognitionError::fatal(format!("failed to decode {label}: {err}"))
}

/// A template's gray image, as every search reads it.
fn decode_template(template_png: &[u8]) -> RecognitionResult<GrayImage> {
    let template = image::load_from_memory_with_format(template_png, ImageFormat::Png)
        .map_err(|err| decode_error("template PNG", err))?
        .to_luma8();
    if template.width() == 0 || template.height() == 0 {
        return Err(RecognitionError::fatal(
            "template dimensions must be non-zero",
        ));
    }
    Ok(template)
}

fn euclidean_distance(mean: [u8; 3], expected: [u8; 3]) -> f32 {
    let dr = f32::from(mean[0]) - f32::from(expected[0]);
    let dg = f32::from(mean[1]) - f32::from(expected[1]);
    let db = f32::from(mean[2]) - f32::from(expected[2]);
    (dr * dr + dg * dg + db * db).sqrt()
}

// CrossCorrelationNormalized on non-negative pixels is already a [0, 1] metric; P4a only normalizes scores and leaves thresholds to callers.
fn normalize_ncc_score(raw: f32) -> f32 {
    if raw.is_nan() {
        0.0
    } else {
        raw.clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, GrayImage, ImageBuffer, Luma, Rgb};
    use std::io::Cursor;

    #[test]
    fn scene_from_rgb8_uses_raw_pixels() {
        let pixels = [255, 0, 0, 0, 255, 0];
        let scene = Scene::from_rgb8(2, 1, &pixels).expect("rgb scene");

        assert_eq!(scene.width(), 2);
        assert_eq!(scene.height(), 1);
        assert_eq!(scene.rgb8_pixels(), pixels);
        let rgb = RgbImage::from_raw(2, 1, pixels.to_vec()).expect("source");
        let png = Scene::from_png(&encode_png(&rgb)).expect("PNG scene");
        assert_eq!(scene.gray, DynamicImage::ImageRgb8(rgb).to_luma8());
        assert_eq!(png.rgb, scene.rgb);
        assert_eq!(png.gray, scene.gray);
    }

    #[test]
    fn scene_from_rgba8_uses_raw_pixels() {
        for pixels in [
            [255, 0, 0, 255, 0, 255, 0, 128],
            [13, 95, 243, 0, 240, 171, 76, 31],
        ] {
            let scene = Scene::from_rgba8(1, 2, &pixels).expect("rgba scene");
            let source = DynamicImage::ImageRgba8(
                image::RgbaImage::from_raw(1, 2, pixels.to_vec()).expect("source"),
            );
            assert_eq!(scene.width(), 1);
            assert_eq!(scene.height(), 2);
            assert_eq!(scene.rgb, source.to_rgb8());
            assert_eq!(scene.gray, source.to_luma8());
        }
    }

    #[test]
    fn scene_from_pixels_rejects_bad_length() {
        for format in [ScenePixelFormat::Rgb8, ScenePixelFormat::Rgba8] {
            let err = Scene::from_pixels(2, 2, &[0, 1, 2], format).expect_err("bad length");
            assert_eq!(err.severity(), RecognitionErrorSeverity::Fatal);
        }
    }

    #[test]
    fn template_match_finds_non_uniform_template() {
        let template = template_image();
        let scene = scene_with_template(200, 150, &template);

        let matched = scene
            .match_template(&encode_png(&template), None)
            .expect("template match");

        assert_eq!((matched.x, matched.y), (200, 150));
        assert_eq!((matched.width, matched.height), (24, 18));
        assert!(
            matched.raw_score >= 0.99,
            "raw_score was {}",
            matched.raw_score
        );
        assert!(matched.score >= 0.99, "score was {}", matched.score);
        assert_score_is_normalized(matched.score);
    }

    #[test]
    fn frame_without_template_scores_lower() {
        let scene =
            Scene::from_png(&encode_png(&blank_image(320, 240, [30, 31, 32]))).expect("scene");
        let template = template_image();

        let matched = scene
            .match_template(&encode_png(&template), None)
            .expect("template match");

        assert!(matched.score < 0.95, "score was {}", matched.score);
        assert_score_is_normalized(matched.score);
    }

    #[test]
    fn template_match_respects_region_and_returns_full_frame_coordinates() {
        let template = template_image();
        let scene = scene_with_template(200, 150, &template);
        let region = Rect {
            x: 180,
            y: 130,
            width: 80,
            height: 70,
        };

        let matched = scene
            .match_template(&encode_png(&template), Some(region))
            .expect("template match");

        assert_eq!((matched.x, matched.y), (200, 150));
        assert!(
            matched.raw_score >= 0.99,
            "raw_score was {}",
            matched.raw_score
        );
        assert!(matched.score >= 0.99, "score was {}", matched.score);
        assert_score_is_normalized(matched.score);
    }

    #[test]
    fn ccoeff_template_match_finds_non_uniform_template() {
        let template = template_image();
        let scene = scene_with_template(200, 150, &template);

        let matched = scene
            .match_template_with_metric(
                &encode_png(&template),
                None,
                MatchMetric::CorrelationCoefficientNormalized,
            )
            .expect("template match");

        assert_eq!((matched.x, matched.y), (200, 150));
        assert!(
            matched.raw_score >= 0.99,
            "raw_score was {}",
            matched.raw_score
        );
        assert!(matched.score >= 0.99, "score was {}", matched.score);
        assert_score_is_normalized(matched.score);
    }

    #[test]
    fn full_frame_ccoeff_large_template_returns_exact_match() {
        let template = patterned_image(180, 28);
        let scene = scene_with_large_template(270, 190, &template);
        let started = Instant::now();

        let matched = scene
            .match_template_with_metric(
                &encode_png(&template),
                None,
                MatchMetric::CorrelationCoefficientNormalized,
            )
            .expect("template match");

        assert_eq!((matched.x, matched.y), (270, 190));
        assert!(matched.score >= 0.99, "score was {}", matched.score);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "full-frame ccoeff match took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn full_frame_ccorr_large_template_returns_exact_match() {
        let template = patterned_image(180, 28);
        let scene = scene_with_large_template(270, 190, &template);
        let started = Instant::now();

        let matched = scene
            .match_template_with_metric(
                &encode_png(&template),
                None,
                MatchMetric::CrossCorrelationNormalized,
            )
            .expect("template match");

        assert_eq!((matched.x, matched.y), (270, 190));
        assert!(matched.score >= 0.99, "score was {}", matched.score);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "full-frame ccorr match took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn full_frame_refines_true_best_beyond_legacy_top_four() {
        let template = checkerboard_gray(8, 8);
        let inverse =
            ImageBuffer::from_fn(8, 8, |x, y| Luma([if (x + y) % 2 == 0 { 255 } else { 0 }]));
        let mut search = GrayImage::from_pixel(80, 8, Luma([127]));
        for x in [0, 12, 24, 36, 48] {
            imageops::replace(&mut search, &inverse, x, 0);
        }
        let true_x = 61;
        imageops::replace(&mut search, &template, i64::from(true_x), 0);
        let factor = choose_downsample_factor(&search, &template);
        assert_eq!(factor, 2);
        let coarse_search = downsample_gray(&search, factor);
        let coarse_template = downsample_gray(&template, factor);
        let deadline = TemplateMatchDeadline::new(Duration::from_secs(1));
        let coarse_window = SearchWindow::full(&coarse_search, &coarse_template);
        let coarse_count = usize::try_from(
            u64::from(coarse_window.max_x - coarse_window.min_x + 1)
                * u64::from(coarse_window.max_y - coarse_window.min_y + 1),
        )
        .expect("coarse candidate count");
        let ranked = WindowScorer::new(
            &coarse_search,
            &coarse_template,
            MatchMetric::CrossCorrelationNormalized,
        )
        .expect("coarse scorer")
        .candidates(
            coarse_window,
            coarse_count,
            &deadline,
            TemplateMatchTimingStage::Coarse,
        )
        .expect("coarse candidates");
        let full_window = SearchWindow::full(&search, &template);
        let radius = factor * FULL_FRAME_REFINE_RADIUS_MULTIPLIER;
        let first_covering_rank = ranked
            .iter()
            .position(|candidate| {
                let window = full_window.around(
                    candidate.x.saturating_mul(factor),
                    candidate.y.saturating_mul(factor),
                    radius,
                );
                window.min_x <= true_x && true_x <= window.max_x
            })
            .expect("a coarse candidate covers the true match");

        assert!(
            first_covering_rank >= 4,
            "first covering rank={first_covering_rank}, ranked={ranked:?}"
        );
        assert!(first_covering_rank < refinement_candidate_limit(&template, factor));

        let matched = full_frame_pyramid_match_with_deadline(
            &search,
            &template,
            MatchMetric::CrossCorrelationNormalized,
            0,
            0,
            &deadline,
        )
        .expect("bounded refinement");

        assert_eq!((matched.x, matched.y), (true_x as i32, 0));
        assert!(matched.raw_score >= 0.99);
    }

    #[test]
    fn full_frame_refinement_deadline_remains_fatal() {
        let template = checkerboard_gray(8, 8);
        let search = GrayImage::from_pixel(64, 8, Luma([127]));
        let run = |deadline: &TemplateMatchDeadline| {
            full_frame_pyramid_match_with_deadline(
                &search,
                &template,
                MatchMetric::CrossCorrelationNormalized,
                0,
                0,
                deadline,
            )
        };
        let deadline = TemplateMatchDeadline::new(Duration::ZERO);
        std::thread::sleep(Duration::from_millis(1));

        let err = run(&deadline).expect_err("expired deadline must fail");

        assert_eq!(err.severity(), RecognitionErrorSeverity::Fatal);
        assert!(err.message().contains("deadline"));
        let timing = err.timing().expect("original deadline check observation");
        assert_eq!(timing.stage, TemplateMatchTimingStage::Coarse);
        assert_eq!(timing.limit_us, Some(0));
        assert!(timing.elapsed_us.is_some_and(|elapsed| elapsed > 0));
        assert_eq!(timing.incomplete, None);

        // One tick for the coarse row and one for each of its 29 refinement
        // windows. All positions tie: the last window wins, at its first
        // x (28 * 2 - 2).
        let now = Mutex::new(Instant::now());
        let clock = SearchClock::new(move || {
            let mut now = now.lock().expect("test clock");
            *now += Duration::from_millis(1);
            *now
        });
        let deadline = TemplateMatchDeadline::with_clock(Duration::from_millis(30), clock.clone());
        let matched = run(&deadline).expect("the last row is still within the deadline");
        assert_eq!((matched.x, matched.y), (54, 0));

        // Expire on the last window, after all the others returned candidates.
        let deadline = TemplateMatchDeadline::with_clock(Duration::from_millis(29), clock);
        let err =
            run(&deadline).expect_err("an earlier candidate must not survive an expired deadline");
        assert_eq!(err.severity(), RecognitionErrorSeverity::Fatal);
        let timing = err.timing().expect("refinement deadline observation");
        assert_eq!(timing.stage, TemplateMatchTimingStage::Refinement);
        assert_eq!(timing.limit_us, Some(29_000));
        assert_eq!(timing.elapsed_us, Some(30_000));
        assert_eq!(timing.incomplete, None);
    }

    #[test]
    fn bounded_ccoeff_template_match_returns_full_frame_coordinates() {
        let template = template_image();
        let scene = scene_with_template(200, 150, &template);
        let region = Rect {
            x: 180,
            y: 130,
            width: 80,
            height: 70,
        };

        let matched = scene
            .match_template_with_metric(
                &encode_png(&template),
                Some(region),
                MatchMetric::CorrelationCoefficientNormalized,
            )
            .expect("template match");

        assert_eq!((matched.x, matched.y), (200, 150));
        assert!(matched.score >= 0.99, "score was {}", matched.score);
    }

    #[test]
    fn large_explicit_region_ccoeff_uses_fast_path() {
        let template = patterned_image(180, 28);
        let scene = scene_with_large_template(270, 190, &template);
        let region = Rect {
            x: 0,
            y: 0,
            width: 640,
            height: 360,
        };
        let started = Instant::now();

        let matched = scene
            .match_template_with_metric(
                &encode_png(&template),
                Some(region),
                MatchMetric::CorrelationCoefficientNormalized,
            )
            .expect("template match");

        assert_eq!((matched.x, matched.y), (270, 190));
        assert!(matched.score >= 0.99, "score was {}", matched.score);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "large explicit-region ccoeff match took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn ccoeff_rejects_zero_variance_template() {
        let scene =
            Scene::from_png(&encode_png(&blank_image(40, 40, [30, 31, 32]))).expect("scene");
        let template = blank_image(8, 8, [255, 255, 255]);

        let err = scene
            .match_template_with_metric(
                &encode_png(&template),
                None,
                MatchMetric::CorrelationCoefficientNormalized,
            )
            .expect_err("zero variance template rejected");

        assert_eq!(err.severity(), RecognitionErrorSeverity::Fatal);
        assert!(err.message().contains("non-zero variance"));
    }

    #[test]
    fn template_match_excluded_region_returns_point_inside_region() {
        let template = template_image();
        let scene = scene_with_template(200, 150, &template);
        let region = Rect {
            x: 10,
            y: 12,
            width: 100,
            height: 90,
        };

        let matched = scene
            .match_template(&encode_png(&template), Some(region))
            .expect("template match");

        assert!(matched.x >= region.x);
        assert!(matched.y >= region.y);
        assert!(matched.x < region.x + region.width);
        assert!(matched.y < region.y + region.height);
        assert_score_is_normalized(matched.score);
    }

    #[test]
    fn normalize_ncc_score_uses_identity_clamp_semantics() {
        assert_eq!(normalize_ncc_score(0.0), 0.0);
        assert_eq!(normalize_ncc_score(0.5), 0.5);
        assert_eq!(normalize_ncc_score(1.0), 1.0);
        assert_eq!(normalize_ncc_score(-0.2), 0.0);
        assert_eq!(normalize_ncc_score(1.3), 1.0);
        assert_eq!(normalize_ncc_score(f32::NAN), 0.0);
    }

    #[test]
    fn invalid_rects_are_fatal() {
        let scene = Scene::from_png(&encode_png(&blank_image(100, 80, [0, 0, 0]))).expect("scene");
        let invalid = [
            Rect {
                x: -1,
                y: 0,
                width: 10,
                height: 10,
            },
            Rect {
                x: 0,
                y: -1,
                width: 10,
                height: 10,
            },
            Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 10,
            },
            Rect {
                x: 0,
                y: 0,
                width: 10,
                height: 0,
            },
            Rect {
                x: 95,
                y: 0,
                width: 10,
                height: 10,
            },
            Rect {
                x: 0,
                y: 75,
                width: 10,
                height: 10,
            },
        ];

        for rect in invalid {
            let err = scene
                .compare_color(rect, [0, 0, 0])
                .expect_err("invalid rect rejected");
            assert_eq!(err.severity(), RecognitionErrorSeverity::Fatal);
        }
    }

    #[test]
    fn template_larger_than_frame_or_region_is_fatal() {
        let scene = Scene::from_png(&encode_png(&blank_image(40, 40, [0, 0, 0]))).expect("scene");
        let template = blank_image(50, 50, [255, 255, 255]);

        let err = scene
            .match_template(&encode_png(&template), None)
            .expect_err("large template rejected");
        assert_eq!(err.severity(), RecognitionErrorSeverity::Fatal);

        let scene = Scene::from_png(&encode_png(&blank_image(100, 100, [0, 0, 0]))).expect("scene");
        let err = scene
            .match_template(
                &encode_png(&template),
                Some(Rect {
                    x: 0,
                    y: 0,
                    width: 30,
                    height: 30,
                }),
            )
            .expect_err("large template rejected for region");
        assert_eq!(err.severity(), RecognitionErrorSeverity::Fatal);
    }

    #[test]
    fn bad_png_is_fatal() {
        let err = Scene::from_png(b"not png").expect_err("bad scene rejected");
        assert_eq!(err.severity(), RecognitionErrorSeverity::Fatal);

        let scene = Scene::from_png(&encode_png(&blank_image(100, 100, [0, 0, 0]))).expect("scene");
        let err = scene
            .match_template(b"not png", None)
            .expect_err("bad template rejected");
        assert_eq!(err.severity(), RecognitionErrorSeverity::Fatal);
    }

    #[test]
    fn compare_color_returns_mean_and_distance() {
        let scene = Scene::from_png(&encode_png(&blank_image(20, 20, [255, 0, 0]))).expect("scene");
        let region = Rect {
            x: 0,
            y: 0,
            width: 20,
            height: 20,
        };

        let red = scene.compare_color(region, [255, 0, 0]).expect("red");
        assert_eq!(red.mean, [255, 0, 0]);
        assert!(red.distance <= f32::EPSILON);

        let blue = scene.compare_color(region, [0, 0, 255]).expect("blue");
        assert!(blue.distance > 300.0, "distance was {}", blue.distance);
    }

    #[test]
    fn template_search_takes_every_instance_by_score_then_position() {
        let template = noise_image(16, 12);
        let mut frame = blank_image(160, 120, [30, 31, 32]);
        for (x, y) in [(100, 20), (60, 80), (20, 20)] {
            imageops::replace(&mut frame, &template, x, y);
        }
        let scene = Scene::from_png(&encode_png(&frame)).expect("scene");
        let png = encode_png(&template);
        let search = |accept: fn(TemplateMatch) -> RecognitionResult<bool>| match scene
            .match_template_all(
                &png,
                None,
                MatchMetric::CorrelationCoefficientNormalized,
                0.9,
                0,
                accept,
            )
            .expect("search")
        {
            TemplateSearch::Complete(matches) => matches
                .iter()
                .map(|matched| (matched.x, matched.y, matched.width, matched.height))
                .collect::<Vec<_>>(),
            TemplateSearch::Incomplete { .. } => panic!("a small search finishes in time"),
        };

        // Equal scores are taken by y, then x.
        assert_eq!(
            search(|_| Ok(true)),
            [(20, 20, 16, 12), (100, 20, 16, 12), (60, 80, 16, 12)]
        );
        // The predicate decides per position, as the relative color check does.
        assert_eq!(
            search(|matched| Ok(matched.x != 100)),
            [(20, 20, 16, 12), (60, 80, 16, 12)]
        );
    }

    #[test]
    fn template_overlap_suppression_is_integer_iou_above_the_declared_milli() {
        let at = |x: i32, y: i32| TemplateMatch {
            x,
            y,
            width: 10,
            height: 10,
            raw_score: 1.0,
            score: 1.0,
        };
        // Offset by 5 px: intersection 50, union 150, IoU 333.3 milli.
        for (suppress_iou_milli, suppressed) in [(0, true), (333, true), (334, false), (999, false)]
        {
            assert_eq!(
                overlap_suppresses(&at(0, 0), &at(5, 0), suppress_iou_milli),
                suppressed,
                "{suppress_iou_milli}"
            );
        }
        // Touching rectangles do not overlap, so even 0 keeps both.
        assert!(!overlap_suppresses(&at(0, 0), &at(10, 0), 0));
        assert!(!overlap_suppresses(&at(0, 0), &at(0, 10), 0));
        // One pixel of overlap suppresses at 0.
        assert!(overlap_suppresses(&at(0, 0), &at(9, 9), 0));
    }

    fn blank_image(width: u32, height: u32, color: [u8; 3]) -> RgbImage {
        ImageBuffer::from_pixel(width, height, Rgb(color))
    }

    /// Deterministic pixel noise: a shifted copy of it correlates with it near zero.
    fn noise_image(width: u32, height: u32) -> RgbImage {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut image = RgbImage::new(width, height);
        for pixel in image.pixels_mut() {
            let mut channel = || {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (state >> 56) as u8
            };
            *pixel = Rgb([channel(), channel(), channel()]);
        }
        image
    }

    fn template_image() -> RgbImage {
        patterned_image(24, 18)
    }

    fn patterned_image(width: u32, height: u32) -> RgbImage {
        let mut image = RgbImage::new(width, height);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = Rgb([
                ((x * 9 + y * 3) % 251) as u8,
                ((x * 5 + y * 13 + 17) % 239) as u8,
                ((x * 7 + y * 11 + 29) % 227) as u8,
            ]);
        }
        image
    }

    fn scene_with_template(x: u32, y: u32, template: &RgbImage) -> Scene {
        let mut frame = blank_image(320, 240, [30, 31, 32]);
        imageops::replace(&mut frame, template, i64::from(x), i64::from(y));
        Scene::from_png(&encode_png(&frame)).expect("scene")
    }

    fn scene_with_large_template(x: u32, y: u32, template: &RgbImage) -> Scene {
        let mut frame = blank_image(640, 360, [30, 31, 32]);
        imageops::replace(&mut frame, template, i64::from(x), i64::from(y));
        Scene::from_png(&encode_png(&frame)).expect("scene")
    }

    fn encode_png(image: &RgbImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(image.clone())
            .write_to(&mut out, ImageFormat::Png)
            .expect("encode PNG");
        out.into_inner()
    }

    fn assert_score_is_normalized(score: f32) {
        assert!((0.0..=1.0).contains(&score), "score was {score}");
    }

    fn checkerboard_gray(width: u32, height: u32) -> GrayImage {
        ImageBuffer::from_fn(width, height, |x, y| {
            Luma([if (x + y) % 2 == 0 { 0 } else { 255 }])
        })
    }
}
