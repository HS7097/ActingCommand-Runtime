// SPDX-License-Identifier: AGPL-3.0-only

//! The exact score map of a template search (Workflow #396 REC-2, `contracts/resource-declarations.md`,
//! section Task schema `0.9` unique matches).
//!
//! Every position of the search region is scored with the same formula as the direct scorer
//! (`score_window`). Its dot product `sum(T * I)` is an integer: 8-bit gray values times integer
//! template values, at most `255^2 * 921,600`, far below `2^53`. The map sums it either directly,
//! in integers, or by an FFT cross-correlation whose result is rounded to the nearest integer.
//! The FFT's absolute error is far below one half for these sizes, so both give the same integer,
//! and the window sums come from the same exact integral images: the raw `f32` score of every
//! position is bit for bit the direct scorer's.
//!
//! Workflow #396 REC-7: a masked template scores only the pixels its mask selects. Its three
//! sums `sum_m(T * I)`, `sum_m(I)` and `sum_m(I^2)` are integers as well (at most
//! `255^2 * 921,600`), summed directly or by three FFT cross-correlations rounded to integers:
//! the masked template and the mask with the region, and the mask with the region's squares.
//!
//! Workflow #396 REC-5: a template that declares scale factors is resampled by each
//! ([`crate::resample`]) and searched over the same region, one map per factor sharing the
//! region's transforms and one search limit ([`ScaledScoreMaps`]).
//!
//! Workflow #404 FS-1: the whole-region enumeration of a `repeated_anchor` anchor takes every
//! position of these maps at or above its threshold ([`ScaledScoreMaps::matches_at_least`]) and
//! suppresses overlaps across the factors ([`ScaledScoreMaps::suppress_overlaps`]), both within
//! the same search limit.

use super::{
    IntegralImages, MatchMetric, RecognitionError, RecognitionResult, TemplateMask, TemplateMatch,
    TemplateMatchDeadline, TemplateMatchSelection, TemplateMatchTimingStage, TemplateStats,
    normalize_ncc_score, overlap_suppresses, score_from_sums,
};
use image::{GrayImage, Luma};
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::Arc;

/// The direct sums cost one multiply-add per template pixel and position; a transform costs
/// about this many of them per padded point and `log2` step.
const DIRECT_WORK_PER_TRANSFORM_UNIT: u64 = 4;

/// How the dot products of a map are summed. Both give the same integers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DotEngine {
    Direct,
    Transform,
}

/// The cheaper engine for this search; small searches sum directly.
pub(crate) fn choose_engine(search: &GrayImage, template: &GrayImage) -> DotEngine {
    let direct = super::estimated_work(
        search.width(),
        search.height(),
        template.width(),
        template.height(),
    );
    let points = (smooth_size(search.width() as usize) as u64)
        .saturating_mul(smooth_size(search.height() as usize) as u64);
    let steps = u64::from(u64::BITS - points.leading_zeros());
    let transform = points
        .saturating_mul(steps)
        .saturating_mul(DIRECT_WORK_PER_TRANSFORM_UNIT);
    if direct <= transform {
        DotEngine::Direct
    } else {
        DotEngine::Transform
    }
}

/// The smallest size of at least `minimum` whose only prime factors are 2, 3 and 5.
fn smooth_size(minimum: usize) -> usize {
    let mut size = minimum.max(1);
    loop {
        let mut rest = size;
        for factor in [2, 3, 5] {
            while rest.is_multiple_of(factor) {
                rest /= factor;
            }
        }
        if rest == 1 {
            return size;
        }
        size += 1;
    }
}

/// The forward transforms of the search regions of one frame. Every template searched in the
/// same region of the same frame shares the region's transform; the holder drops it with the
/// frame. Workflow #392 RM-1: the transforms of the smoothed regions the second comparisons on a
/// resampled frame search are kept apart, so that no search of a region's own pixels reads a
/// smoothed region's transform, nor the other way round.
#[derive(Debug, Default)]
pub struct RegionSpectra {
    entries: Vec<RegionSpectrum>,
    smoothed: Option<Box<RegionSpectra>>,
}

#[derive(Debug)]
struct RegionSpectrum {
    /// The region's left, top, width and height in the frame.
    bounds: (u32, u32, u32, u32),
    plane: Plane,
    values: Vec<Complex<f64>>,
}

/// What a transform reads of each pixel: its gray value, or (Workflow #396 REC-7, the window
/// sums of a masked template) its square.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plane {
    Gray,
    Squared,
}

impl RegionSpectra {
    /// Workflow #392 RM-1: the transforms of the smoothed regions, apart from these.
    pub(crate) fn smoothed(&mut self) -> &mut RegionSpectra {
        self.smoothed.get_or_insert_default()
    }

    fn index_or_insert(
        &mut self,
        bounds: (u32, u32, u32, u32),
        plane: Plane,
        compute: impl FnOnce() -> RecognitionResult<Vec<Complex<f64>>>,
    ) -> RecognitionResult<usize> {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.bounds == bounds && entry.plane == plane)
        {
            return Ok(index);
        }
        let values = compute()?;
        self.entries.push(RegionSpectrum {
            bounds,
            plane,
            values,
        });
        Ok(self.entries.len() - 1)
    }
}

/// The planned transforms of one padded size: real rows, complex columns.
struct Transforms {
    width: usize,
    height: usize,
    columns: usize,
    row_forward: Arc<dyn RealToComplex<f64>>,
    row_inverse: Arc<dyn ComplexToReal<f64>>,
    column_forward: Arc<dyn Fft<f64>>,
    column_inverse: Arc<dyn Fft<f64>>,
}

impl Transforms {
    /// Transforms padded to the smallest 2-3-5 smooth sizes that hold the region: on every
    /// position where the template lies inside the region, the circular correlation is the
    /// linear one.
    fn new(region_width: u32, region_height: u32) -> Self {
        let width = smooth_size(region_width as usize);
        let height = smooth_size(region_height as usize);
        let mut real = RealFftPlanner::<f64>::new();
        let mut complex = FftPlanner::<f64>::new();
        Self {
            width,
            height,
            columns: width / 2 + 1,
            row_forward: real.plan_fft_forward(width),
            row_inverse: real.plan_fft_inverse(width),
            column_forward: complex.plan_fft_forward(height),
            column_inverse: complex.plan_fft_inverse(height),
        }
    }

    /// The forward transform of `plane` of `image` padded with zeros, column after column: the
    /// value of frequency column `k` and row `y` is at `k * height + y`.
    fn forward(
        &self,
        image: &GrayImage,
        plane: Plane,
        deadline: &TemplateMatchDeadline,
        stage: TemplateMatchTimingStage,
    ) -> RecognitionResult<Vec<Complex<f64>>> {
        let label = deadline_label(stage);
        let image_width = image.width() as usize;
        let mut spectrum = vec![Complex::new(0.0_f64, 0.0); self.columns * self.height];
        let mut row = vec![0.0_f64; self.width];
        let mut row_spectrum = vec![Complex::new(0.0_f64, 0.0); self.columns];
        for (y, pixels) in image.as_raw().chunks_exact(image_width).enumerate() {
            deadline.check(label, stage)?;
            row.fill(0.0);
            for (slot, value) in row.iter_mut().zip(pixels) {
                let value = f64::from(*value);
                *slot = match plane {
                    Plane::Gray => value,
                    Plane::Squared => value * value,
                };
            }
            self.row_forward
                .process(&mut row, &mut row_spectrum)
                .map_err(transform_error)?;
            for (k, value) in row_spectrum.iter().enumerate() {
                spectrum[k * self.height + y] = *value;
            }
        }
        deadline.check(label, stage)?;
        self.column_forward.process(&mut spectrum);
        Ok(spectrum)
    }

    /// The correlation sums `sum(T * I)` of every valid position, row-major, each rounded to
    /// the nearest integer.
    fn correlate(
        &self,
        region: &[Complex<f64>],
        template: &[Complex<f64>],
        positions: (usize, usize),
        deadline: &TemplateMatchDeadline,
        stage: TemplateMatchTimingStage,
    ) -> RecognitionResult<Vec<f64>> {
        let label = deadline_label(stage);
        let (columns, rows) = positions;
        let mut product = region
            .iter()
            .zip(template)
            .map(|(region, template)| *region * template.conj())
            .collect::<Vec<_>>();
        deadline.check(label, stage)?;
        self.column_inverse.process(&mut product);
        // Both directions are unnormalized.
        let scale = 1.0 / (self.width as f64 * self.height as f64);
        let mut row_spectrum = vec![Complex::new(0.0_f64, 0.0); self.columns];
        let mut row = vec![0.0_f64; self.width];
        let mut sums = Vec::with_capacity(columns * rows);
        for y in 0..rows {
            deadline.check(label, stage)?;
            for (k, slot) in row_spectrum.iter_mut().enumerate() {
                *slot = product[k * self.height + y];
            }
            // The sums are real; these imaginary parts hold only the transform's rounding.
            row_spectrum[0].im = 0.0;
            if self.width.is_multiple_of(2) {
                row_spectrum[self.columns - 1].im = 0.0;
            }
            self.row_inverse
                .process(&mut row_spectrum, &mut row)
                .map_err(transform_error)?;
            sums.extend(row[..columns].iter().map(|value| {
                let sum = (value * scale).round();
                // Every sum is a non-negative integer; rounding noise never makes it -0.0.
                if sum > 0.0 { sum } else { 0.0 }
            }));
        }
        Ok(sums)
    }
}

fn transform_error(error: realfft::FftError) -> RecognitionError {
    RecognitionError::fatal(format!("template correlation transform failed: {error:?}"))
}

fn deadline_label(stage: TemplateMatchTimingStage) -> &'static str {
    match stage {
        TemplateMatchTimingStage::JointTemplateColor => "joint template/color match",
        _ => "template match",
    }
}

/// The integer sums `sum(T * I)` of every valid position, row-major, summed directly.
fn direct_sums(
    search: &GrayImage,
    template: &GrayImage,
    positions: (usize, usize),
    deadline: &TemplateMatchDeadline,
    stage: TemplateMatchTimingStage,
) -> RecognitionResult<Vec<f64>> {
    let label = deadline_label(stage);
    let (columns, rows) = positions;
    let search_width = search.width() as usize;
    let template_width = template.width() as usize;
    let search_pixels = search.as_raw();
    let mut sums = Vec::with_capacity(columns * rows);
    for y in 0..rows {
        deadline.check(label, stage)?;
        for x in 0..columns {
            let mut sum = 0_u64;
            for (ty, template_row) in template.as_raw().chunks_exact(template_width).enumerate() {
                let start = (y + ty) * search_width + x;
                for (image, value) in search_pixels[start..start + template_width]
                    .iter()
                    .zip(template_row)
                {
                    sum += u64::from(*image) * u64::from(*value);
                }
            }
            sums.push(sum as f64);
        }
    }
    Ok(sums)
}

/// Workflow #396 REC-7: the three sums of a masked template at every valid position,
/// row-major, over the template pixels the mask selects.
pub(crate) struct MaskedSums {
    /// `sum_m(T * I)`.
    pub(crate) products: Vec<f64>,
    /// `sum_m(I)`.
    pub(crate) image: Vec<f64>,
    /// `sum_m(I^2)`.
    pub(crate) squared: Vec<f64>,
}

/// The masked sums of every valid position, summed directly in integers. Workflow #392 RM-1: the
/// mask selects by the values of `selection` (the template itself, or the template before a
/// second comparison smoothed it), the same size as `template`.
fn direct_masked_sums(
    search: &GrayImage,
    template: &GrayImage,
    selection: &GrayImage,
    mask: TemplateMask,
    positions: (usize, usize),
    deadline: &TemplateMatchDeadline,
    stage: TemplateMatchTimingStage,
) -> RecognitionResult<MaskedSums> {
    let label = deadline_label(stage);
    let (columns, rows) = positions;
    let search_width = search.width() as usize;
    let template_width = template.width() as usize;
    // Each selected template pixel: its offset inside a window of the search, and its value.
    let mut selected = Vec::new();
    for (ty, (template_row, selection_row)) in template
        .as_raw()
        .chunks_exact(template_width)
        .zip(selection.as_raw().chunks_exact(template_width))
        .enumerate()
    {
        for (tx, (value, by)) in template_row.iter().zip(selection_row).enumerate() {
            if mask.selects(*by) {
                selected.push((ty * search_width + tx, u64::from(*value)));
            }
        }
    }
    let search_pixels = search.as_raw();
    let mut sums = MaskedSums {
        products: Vec::with_capacity(columns * rows),
        image: Vec::with_capacity(columns * rows),
        squared: Vec::with_capacity(columns * rows),
    };
    for y in 0..rows {
        deadline.check(label, stage)?;
        for x in 0..columns {
            let origin = y * search_width + x;
            let (mut products, mut image, mut squared) = (0_u64, 0_u64, 0_u64);
            for (offset, value) in &selected {
                let pixel = u64::from(search_pixels[origin + offset]);
                products += pixel * value;
                image += pixel;
                squared += pixel * pixel;
            }
            sums.products.push(products as f64);
            sums.image.push(image as f64);
            sums.squared.push(squared as f64);
        }
    }
    Ok(sums)
}

/// One template search: the region's gray image and its place in the frame.
pub(crate) struct ScoreSearch<'a> {
    pub(crate) search: &'a GrayImage,
    pub(crate) template: &'a GrayImage,
    pub(crate) metric: MatchMetric,
    /// Workflow #396 REC-7: the template pixels scored; all when `None`.
    pub(crate) mask: Option<TemplateMask>,
    /// Workflow #392 RM-1: the image of the template's size whose gray values `mask` selects the
    /// scored pixels by: the template before a second comparison smoothed it, so that the mask
    /// scores the same pixels in both comparisons; `None`, the template itself.
    pub(crate) mask_source: Option<&'a GrayImage>,
    pub(crate) offset_x: u32,
    pub(crate) offset_y: u32,
}

impl<'a> ScoreSearch<'a> {
    fn positions(&self) -> (usize, usize) {
        (
            (self.search.width() - self.template.width() + 1) as usize,
            (self.search.height() - self.template.height() + 1) as usize,
        )
    }

    /// Workflow #392 RM-1: the image the mask selects by ([`Self::mask_source`]), refused when it
    /// is not of the template's size.
    fn selection(&self) -> RecognitionResult<&'a GrayImage> {
        let selection = self.mask_source.unwrap_or(self.template);
        if selection.dimensions() != self.template.dimensions() {
            return Err(RecognitionError::fatal(
                "a template mask's selection is not of the template's size",
            ));
        }
        Ok(selection)
    }
}

/// The dot products of every valid position, row-major, from `engine`.
pub(crate) fn dot_sums(
    search: &ScoreSearch<'_>,
    engine: DotEngine,
    spectra: Option<&mut RegionSpectra>,
    deadline: &TemplateMatchDeadline,
    stage: TemplateMatchTimingStage,
) -> RecognitionResult<Vec<f64>> {
    let positions = search.positions();
    match engine {
        DotEngine::Direct => {
            direct_sums(search.search, search.template, positions, deadline, stage)
        }
        DotEngine::Transform => {
            let transforms = Transforms::new(search.search.width(), search.search.height());
            let bounds = (
                search.offset_x,
                search.offset_y,
                search.search.width(),
                search.search.height(),
            );
            let owned;
            let region: &[Complex<f64>] = match spectra {
                Some(cache) => {
                    let index = cache.index_or_insert(bounds, Plane::Gray, || {
                        transforms.forward(search.search, Plane::Gray, deadline, stage)
                    })?;
                    cache.entries[index].values.as_slice()
                }
                None => {
                    owned = transforms.forward(search.search, Plane::Gray, deadline, stage)?;
                    owned.as_slice()
                }
            };
            let template = transforms.forward(search.template, Plane::Gray, deadline, stage)?;
            transforms.correlate(region, &template, positions, deadline, stage)
        }
    }
}

/// Workflow #396 REC-7: the masked sums of every valid position, row-major, from `engine`. The
/// transform engine correlates the masked template and the mask with the region's gray values,
/// and the mask with their squares: two forward transforms of the template, three inverse ones,
/// and the region's two transforms shared through `spectra`.
pub(crate) fn masked_sums(
    search: &ScoreSearch<'_>,
    mask: TemplateMask,
    engine: DotEngine,
    spectra: Option<&mut RegionSpectra>,
    deadline: &TemplateMatchDeadline,
    stage: TemplateMatchTimingStage,
) -> RecognitionResult<MaskedSums> {
    let positions = search.positions();
    let selection = search.selection()?;
    match engine {
        DotEngine::Direct => direct_masked_sums(
            search.search,
            search.template,
            selection,
            mask,
            positions,
            deadline,
            stage,
        ),
        DotEngine::Transform => {
            let transforms = Transforms::new(search.search.width(), search.search.height());
            let bounds = (
                search.offset_x,
                search.offset_y,
                search.search.width(),
                search.search.height(),
            );
            let masked =
                GrayImage::from_fn(search.template.width(), search.template.height(), |x, y| {
                    let value = search.template.get_pixel(x, y)[0];
                    let selected = mask.selects(selection.get_pixel(x, y)[0]);
                    Luma([if selected { value } else { 0 }])
                });
            let selected =
                GrayImage::from_fn(search.template.width(), search.template.height(), |x, y| {
                    Luma([u8::from(mask.selects(selection.get_pixel(x, y)[0]))])
                });
            let mut owned = RegionSpectra::default();
            let cache = spectra.unwrap_or(&mut owned);
            let gray = cache.index_or_insert(bounds, Plane::Gray, || {
                transforms.forward(search.search, Plane::Gray, deadline, stage)
            })?;
            let squares = cache.index_or_insert(bounds, Plane::Squared, || {
                transforms.forward(search.search, Plane::Squared, deadline, stage)
            })?;
            let masked = transforms.forward(&masked, Plane::Gray, deadline, stage)?;
            let selected = transforms.forward(&selected, Plane::Gray, deadline, stage)?;
            let gray = cache.entries[gray].values.as_slice();
            let squares = cache.entries[squares].values.as_slice();
            Ok(MaskedSums {
                products: transforms.correlate(gray, &masked, positions, deadline, stage)?,
                image: transforms.correlate(gray, &selected, positions, deadline, stage)?,
                squared: transforms.correlate(squares, &selected, positions, deadline, stage)?,
            })
        }
    }
}

/// The raw score of every position of one template search, from exact integer sums.
pub struct ExactScoreMap {
    offset_x: u32,
    offset_y: u32,
    template_width: u32,
    template_height: u32,
    columns: u32,
    raw_scores: Vec<f32>,
    deadline: TemplateMatchDeadline,
    stage: TemplateMatchTimingStage,
    /// Workflow #396 REC-5: the factor the template was resampled by (1000: as declared).
    scale_milli: u32,
}

/// Workflow #396 REC-5: a position of one of a template's score maps, with the factor its
/// template was resampled by; `matched` is the resampled template's box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaledMatch {
    pub matched: TemplateMatch,
    pub scale_milli: u32,
}

/// Workflow #396 REC-5: the best position over a template's score maps and the best one its
/// acceptance admits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaledSelection {
    pub best: ScaledMatch,
    pub accepted: Option<ScaledMatch>,
}

/// Workflow #396 REC-5: the exact score maps of one template resampled by each declared factor,
/// in the declared order, over one search region and within one search limit. A higher raw
/// score wins; an equal one keeps the earlier factor, then the earlier `(y, x)` position.
pub struct ScaledScoreMaps {
    maps: Vec<ExactScoreMap>,
}

impl ScaledScoreMaps {
    pub(crate) fn new(maps: Vec<ExactScoreMap>) -> RecognitionResult<Self> {
        if maps.is_empty() {
            return Err(RecognitionError::fatal(
                "a scaled template search needs at least one factor",
            ));
        }
        Ok(Self { maps })
    }

    /// The maps, in the declared order of their factors.
    pub fn maps(&self) -> &[ExactScoreMap] {
        &self.maps
    }

    /// The highest raw score over every factor.
    pub fn best(&self) -> RecognitionResult<ScaledMatch> {
        best_of(&self.maps)
    }

    /// The highest raw score over every factor, and the highest whose normalized score reaches
    /// `threshold` and that `accept` admits.
    pub fn select(
        &self,
        threshold: f32,
        accept: impl FnMut(ScaledMatch) -> RecognitionResult<bool>,
    ) -> RecognitionResult<ScaledSelection> {
        select_of(&self.maps, threshold, accept)
    }

    /// The best second place to `best` over every factor (see [`ExactScoreMap::second_within`]);
    /// a position of another factor counts when its box does not intersect `best`'s.
    pub fn second_within(
        &self,
        best: TemplateMatch,
        margin_milli: u32,
        accept: impl FnMut(ScaledMatch) -> RecognitionResult<bool>,
    ) -> RecognitionResult<Option<ScaledMatch>> {
        second_of(&self.maps, best, margin_milli, accept)
    }

    /// Workflow #404 FS-1: every position over every factor whose normalized score reaches
    /// `threshold` and that `accept` admits, map by map in the declared order of the factors and
    /// row-major in each; `accept` is asked in that order, for those positions only. Each row
    /// counts against the search limit.
    pub fn matches_at_least(
        &self,
        threshold: f32,
        mut accept: impl FnMut(ScaledMatch) -> RecognitionResult<bool>,
    ) -> RecognitionResult<Vec<ScaledMatch>> {
        if !threshold.is_finite() || !(0.0..=1.0).contains(&threshold) {
            return Err(RecognitionError::fatal(
                "template threshold must be in 0..=1",
            ));
        }
        let mut found = Vec::new();
        for map in &self.maps {
            for (y, row) in map
                .raw_scores
                .chunks_exact(map.columns as usize)
                .enumerate()
            {
                map.deadline.check(map.label(), map.stage)?;
                for (x, raw_score) in row.iter().copied().enumerate() {
                    if normalize_ncc_score(raw_score) < threshold {
                        continue;
                    }
                    let candidate =
                        map.scaled_candidate(y * map.columns as usize + x, raw_score)?;
                    if accept(candidate)? {
                        found.push(candidate);
                    }
                }
            }
            map.deadline.check(map.label(), map.stage)?;
        }
        Ok(found)
    }

    /// Workflow #404 FS-1: `matches`, positions of these maps, taken greedily by normalized score
    /// descending, then the earlier factor, then `y`, then `x`. A match is suppressed when
    /// `1000 * intersection > suppress_iou_milli * union` with one already taken, over the
    /// resampled boxes in integer arithmetic, so one object found at several factors is taken
    /// once and `0` suppresses any overlap. The sort and every match's suppression count against
    /// the search limit: the limit is checked before and after the sort, before each match and
    /// after the last.
    pub fn suppress_overlaps(
        &self,
        matches: Vec<ScaledMatch>,
        suppress_iou_milli: u16,
    ) -> RecognitionResult<Vec<ScaledMatch>> {
        if suppress_iou_milli > 999 {
            return Err(RecognitionError::fatal(
                "template overlap suppression must be in 0..=999 milli",
            ));
        }
        let Some(first) = self.maps.first() else {
            return Err(RecognitionError::fatal(
                "a scaled template search needs at least one factor",
            ));
        };
        let (deadline, label, stage) = (&first.deadline, first.label(), first.stage);
        // Each match with the declared position of its factor; the factors are distinct.
        let mut ranked = matches
            .into_iter()
            .map(|found| {
                let factor = self
                    .maps
                    .iter()
                    .position(|map| map.scale_milli == found.scale_milli)
                    .unwrap_or(self.maps.len());
                (factor, found)
            })
            .collect::<Vec<_>>();
        deadline.check(label, stage)?;
        ranked.sort_by(|(a_factor, a), (b_factor, b)| {
            b.matched
                .score
                .total_cmp(&a.matched.score)
                .then(a_factor.cmp(b_factor))
                .then(a.matched.y.cmp(&b.matched.y))
                .then(a.matched.x.cmp(&b.matched.x))
        });
        deadline.check(label, stage)?;
        let mut taken: Vec<ScaledMatch> = Vec::new();
        for (_, candidate) in ranked {
            deadline.check(label, stage)?;
            if !taken.iter().any(|taken| {
                overlap_suppresses(&taken.matched, &candidate.matched, suppress_iou_milli)
            }) {
                taken.push(candidate);
            }
        }
        deadline.check(label, stage)?;
        Ok(taken)
    }
}

/// The highest raw score of `maps`; equal raw scores keep the earlier map, then the earlier
/// `(y, x)` position.
fn best_of(maps: &[ExactScoreMap]) -> RecognitionResult<ScaledMatch> {
    let mut best: Option<(usize, usize, f32)> = None;
    for (map_index, map) in maps.iter().enumerate() {
        for (y, row) in map
            .raw_scores
            .chunks_exact(map.columns as usize)
            .enumerate()
        {
            map.deadline.check(map.label(), map.stage)?;
            for (x, raw_score) in row.iter().enumerate() {
                if best.is_none_or(|(_, _, best)| raw_score.total_cmp(&best) == Ordering::Greater) {
                    best = Some((map_index, y * map.columns as usize + x, *raw_score));
                }
            }
        }
    }
    let (map_index, index, raw_score) =
        best.ok_or_else(|| RecognitionError::fatal("template match produced no candidates"))?;
    maps[map_index].scaled_candidate(index, raw_score)
}

/// The highest raw score of `maps`, and the highest whose normalized score reaches `threshold`
/// and that `accept` admits; positions are visited map by map in row-major order, and equal
/// raw scores keep the first visited.
fn select_of(
    maps: &[ExactScoreMap],
    threshold: f32,
    mut accept: impl FnMut(ScaledMatch) -> RecognitionResult<bool>,
) -> RecognitionResult<ScaledSelection> {
    if !threshold.is_finite() || !(0.0..=1.0).contains(&threshold) {
        return Err(RecognitionError::fatal(
            "template threshold must be in 0..=1",
        ));
    }
    let mut best: Option<ScaledMatch> = None;
    let mut accepted: Option<ScaledMatch> = None;
    for map in maps {
        for (y, row) in map
            .raw_scores
            .chunks_exact(map.columns as usize)
            .enumerate()
        {
            map.deadline.check(map.label(), map.stage)?;
            for (x, raw_score) in row.iter().copied().enumerate() {
                let candidate = map.scaled_candidate(y * map.columns as usize + x, raw_score)?;
                if best.is_none_or(|best| raw_score > best.matched.raw_score) {
                    best = Some(candidate);
                }
                if candidate.matched.score >= threshold
                    && accepted.is_none_or(|best| raw_score > best.matched.raw_score)
                    && accept(candidate)?
                {
                    accepted = Some(candidate);
                }
            }
        }
        map.deadline.check(map.label(), map.stage)?;
    }
    Ok(ScaledSelection {
        best: best
            .ok_or_else(|| RecognitionError::fatal("template match produced no candidates"))?,
        accepted,
    })
}

/// The best second place to `best` in `maps`: among the positions whose box does not intersect
/// `best`'s and whose normalized score in milli is at least `best`'s minus `margin_milli`, the
/// first that `accept` admits, asked from the highest raw score down (equal raw scores by map,
/// then in `(y, x)` order).
fn second_of(
    maps: &[ExactScoreMap],
    best: TemplateMatch,
    margin_milli: u32,
    mut accept: impl FnMut(ScaledMatch) -> RecognitionResult<bool>,
) -> RecognitionResult<Option<ScaledMatch>> {
    let floor = i64::from(score_milli(best.score)) - i64::from(margin_milli);
    let (best_left, best_top) = (i64::from(best.x), i64::from(best.y));
    let best_right = best_left + i64::from(best.width);
    let best_bottom = best_top + i64::from(best.height);
    let mut eligible = Vec::new();
    for (map_index, map) in maps.iter().enumerate() {
        let width = i64::from(map.template_width);
        let height = i64::from(map.template_height);
        for (y, row) in map
            .raw_scores
            .chunks_exact(map.columns as usize)
            .enumerate()
        {
            map.deadline.check(map.label(), map.stage)?;
            let top = i64::from(map.offset_y) + y as i64;
            let apart_rows = top >= best_bottom || best_top >= top + height;
            for (x, raw_score) in row.iter().copied().enumerate() {
                let left = i64::from(map.offset_x) + x as i64;
                if !apart_rows && left < best_right && best_left < left + width {
                    continue;
                }
                if i64::from(score_milli(normalize_ncc_score(raw_score))) < floor {
                    continue;
                }
                eligible.push(Ranked {
                    raw_score,
                    map: map_index,
                    index: y * map.columns as usize + x,
                });
            }
        }
    }
    let mut ranked = BinaryHeap::from(eligible);
    let Some(first) = maps.first() else {
        return Ok(None);
    };
    let row = first.columns as usize;
    let mut asked = 0_usize;
    while let Some(next) = ranked.pop() {
        let map = &maps[next.map];
        if asked.is_multiple_of(row) {
            map.deadline.check(map.label(), map.stage)?;
        }
        asked += 1;
        let candidate = map.scaled_candidate(next.index, next.raw_score)?;
        if accept(candidate)? {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

impl ExactScoreMap {
    pub(crate) fn compute(
        search: ScoreSearch<'_>,
        engine: DotEngine,
        spectra: Option<&mut RegionSpectra>,
        deadline: TemplateMatchDeadline,
        stage: TemplateMatchTimingStage,
    ) -> RecognitionResult<Self> {
        let label = deadline_label(stage);
        let (columns, rows) = search.positions();
        let mut raw_scores = Vec::with_capacity(columns * rows);
        let stats = match search.mask {
            // Workflow #396 REC-7: the window sums are those of the selected pixels too.
            Some(mask) => {
                let stats = TemplateStats::masked(
                    search.template,
                    search.selection()?,
                    mask,
                    search.metric,
                )?;
                let sums = masked_sums(&search, mask, engine, spectra, &deadline, stage)?;
                for ((products, images), squares) in sums
                    .products
                    .chunks_exact(columns)
                    .zip(sums.image.chunks_exact(columns))
                    .zip(sums.squared.chunks_exact(columns))
                {
                    deadline.check(label, stage)?;
                    for ((product, image), squared) in products.iter().zip(images).zip(squares) {
                        raw_scores.push(score_from_sums(
                            &stats,
                            search.metric,
                            *product,
                            *image,
                            *squared,
                        ));
                    }
                }
                stats
            }
            None => {
                let stats = TemplateStats::new(search.template, search.metric)?;
                let sums = dot_sums(&search, engine, spectra, &deadline, stage)?;
                let integrals = IntegralImages::new(search.search);
                for (y, row) in sums.chunks_exact(columns).enumerate() {
                    deadline.check(label, stage)?;
                    for (x, dot) in row.iter().enumerate() {
                        let (x, y) = (x as u32, y as u32);
                        raw_scores.push(score_from_sums(
                            &stats,
                            search.metric,
                            *dot,
                            integrals.sum(x, y, stats.width, stats.height),
                            integrals.squared_sum(x, y, stats.width, stats.height),
                        ));
                    }
                }
                stats
            }
        };
        Ok(Self {
            offset_x: search.offset_x,
            offset_y: search.offset_y,
            template_width: stats.width,
            template_height: stats.height,
            columns: columns as u32,
            raw_scores,
            deadline,
            stage,
            scale_milli: crate::resample::SCALE_IDENTITY_MILLI,
        })
    }

    /// The raw scores, row-major over the positions of the search region.
    #[cfg(test)]
    pub(crate) fn raw_scores(&self) -> &[f32] {
        &self.raw_scores
    }

    fn label(&self) -> &'static str {
        deadline_label(self.stage)
    }

    fn candidate(&self, index: usize, raw_score: f32) -> RecognitionResult<TemplateMatch> {
        let columns = self.columns as usize;
        let x = i32::try_from(self.offset_x + (index % columns) as u32).map_err(|_| {
            RecognitionError::fatal("template match x coordinate exceeds i32 range")
        })?;
        let y = i32::try_from(self.offset_y + (index / columns) as u32).map_err(|_| {
            RecognitionError::fatal("template match y coordinate exceeds i32 range")
        })?;
        Ok(TemplateMatch {
            x,
            y,
            width: i32::try_from(self.template_width)
                .map_err(|_| RecognitionError::fatal("template match width exceeds i32 range"))?,
            height: i32::try_from(self.template_height)
                .map_err(|_| RecognitionError::fatal("template match height exceeds i32 range"))?,
            raw_score,
            score: normalize_ncc_score(raw_score),
        })
    }

    /// Workflow #396 REC-5: this map's position `index` as a match of its resampled template.
    fn scaled_candidate(&self, index: usize, raw_score: f32) -> RecognitionResult<ScaledMatch> {
        Ok(ScaledMatch {
            matched: self.candidate(index, raw_score)?,
            scale_milli: self.scale_milli,
        })
    }

    /// Workflow #396 REC-5: this map as the map of its template resampled by `scale_milli`.
    pub(crate) fn with_scale(mut self, scale_milli: u32) -> Self {
        self.scale_milli = scale_milli;
        self
    }

    /// Workflow #396 REC-5: the factor the template was resampled by (1000: as declared).
    pub fn scale_milli(&self) -> u32 {
        self.scale_milli
    }

    /// The highest raw score; equal raw scores keep the first `(y, x)` position.
    pub fn best(&self) -> RecognitionResult<TemplateMatch> {
        best_of(std::slice::from_ref(self)).map(|found| found.matched)
    }

    /// The highest raw score overall, and the highest whose normalized score reaches
    /// `threshold` and that `accept` admits (`contracts/template-relative-color.md`). Positions
    /// are visited in row-major order; equal raw scores keep the first `(y, x)` position.
    pub fn select(
        &self,
        threshold: f32,
        mut accept: impl FnMut(TemplateMatch) -> RecognitionResult<bool>,
    ) -> RecognitionResult<TemplateMatchSelection> {
        let selection = select_of(std::slice::from_ref(self), threshold, |found| {
            accept(found.matched)
        })?;
        Ok(TemplateMatchSelection {
            best_template: selection.best.matched,
            accepted: selection.accepted.map(|found| found.matched),
        })
    }

    /// The best second place to `best`: among the positions whose box does not intersect
    /// `best`'s and whose normalized score in milli is at least `best`'s minus `margin_milli`,
    /// the first that `accept` admits, asked from the highest raw score down (equal raw scores
    /// in `(y, x)` order). A score below the threshold counts when it is within the margin.
    pub fn second_within(
        &self,
        best: TemplateMatch,
        margin_milli: u32,
        mut accept: impl FnMut(TemplateMatch) -> RecognitionResult<bool>,
    ) -> RecognitionResult<Option<TemplateMatch>> {
        second_of(std::slice::from_ref(self), best, margin_milli, |found| {
            accept(found.matched)
        })
        .map(|second| second.map(|found| found.matched))
    }
}

/// A position of one of a template's maps ranked by raw score, higher first; equal scores rank
/// the earlier map first, then the earlier position.
struct Ranked {
    raw_score: f32,
    map: usize,
    index: usize,
}

impl Ord for Ranked {
    fn cmp(&self, other: &Self) -> Ordering {
        self.raw_score
            .total_cmp(&other.raw_score)
            .then_with(|| other.map.cmp(&self.map))
            .then_with(|| other.index.cmp(&self.index))
    }
}

impl PartialOrd for Ranked {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Ranked {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Ranked {}

/// A normalized score (`0..=1`) in milli, rounded down.
pub fn score_milli(score: f32) -> u32 {
    let milli = (f64::from(score) * 1000.0).floor();
    if milli.is_nan() || milli <= 0.0 {
        0
    } else if milli >= 1000.0 {
        1000
    } else {
        milli as u32
    }
}

#[cfg(test)]
#[path = "exact_score_tests.rs"]
mod tests;

// Workflow #396 REC-7.
#[cfg(test)]
#[path = "exact_score_mask_tests.rs"]
mod mask_tests;

// Workflow #396 REC-5.
#[cfg(test)]
#[path = "exact_score_scale_tests.rs"]
mod scale_tests;

// Workflow #404 FS-1.
#[cfg(test)]
#[path = "exact_score_all_tests.rs"]
mod all_tests;
