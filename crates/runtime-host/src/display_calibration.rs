// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C3: the complete value of one instance's calibration fact.
//! Rows are oldest first. No prefix of a damaged record is used.

use actingcommand_contract::{
    CaptureInsets, CaptureRotation, DisplayArea, FactContent, FactScalar, FactValue,
};
use std::collections::BTreeMap;

pub(crate) const KEY: &str = "display.calibration";
const SCHEMA: &str = "actingcommand.display-calibration-record.v1";
const LIMIT: usize = 16;
type Fields = BTreeMap<String, FactScalar>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Shape {
    pub width: u32,
    pub height: u32,
    pub rotation: Option<CaptureRotation>,
    pub insets: Option<CaptureInsets>,
    pub anchor_area: DisplayArea,
    pub digest: String,
    pub generation: u32,
}

pub(crate) struct Measurement {
    pub shape: Shape,
    pub factor_milli: u32,
    pub score_milli: u32,
    pub misplaced_px: u32,
    pub page: String,
    pub run: String,
    pub measured_at_unix_ms: u64,
}

/// Why the stored record cannot be used. Keep the cause and row number typed
/// until a diagnostic needs the JSON pointer carried by the existing warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CalibrationDefect {
    WrongSource,
    NotRecordList,
    InvalidHeader,
    InvalidRowCount,
    InvalidMeasurement { row: usize },
    DuplicateShape { row: usize },
}

impl CalibrationDefect {
    pub fn pointer(self) -> String {
        match self {
            Self::WrongSource => "/source_detector".into(),
            Self::NotRecordList => "/content".into(),
            Self::InvalidHeader | Self::InvalidRowCount => "/0".into(),
            Self::InvalidMeasurement { row } | Self::DuplicateShape { row } => format!("/{row}"),
        }
    }
}

#[derive(Default)]
pub(crate) struct Calibrations(Vec<Measurement>);

impl Calibrations {
    pub fn factor(&self, shape: &Shape) -> Option<u32> {
        self.0
            .iter()
            .find(|row| &row.shape == shape)
            .map(|row| row.factor_milli)
    }

    pub fn add(&mut self, row: Measurement) {
        self.0.retain(|other| other.shape != row.shape);
        if self.0.len() == LIMIT {
            self.0.remove(0);
        }
        self.0.push(row);
    }

    fn header() -> Fields {
        Fields::from([
            ("row".into(), FactScalar::String("header".into())),
            ("schema_version".into(), FactScalar::String(SCHEMA.into())),
        ])
    }

    pub fn value(&self) -> FactValue {
        FactValue::RecordList(
            std::iter::once(Self::header())
                .chain(self.0.iter().map(Measurement::fields))
                .collect(),
        )
    }

    pub fn read(content: &FactContent) -> Result<Self, CalibrationDefect> {
        let FactContent::Inline {
            value: FactValue::RecordList(rows),
        } = content
        else {
            return Err(CalibrationDefect::NotRecordList);
        };
        if !(2..=LIMIT + 1).contains(&rows.len()) {
            return Err(CalibrationDefect::InvalidRowCount);
        }
        if rows.first() != Some(&Self::header()) {
            return Err(CalibrationDefect::InvalidHeader);
        }
        let mut record = Self::default();
        for (i, fields) in rows.iter().enumerate().skip(1) {
            let row = Measurement::read(fields)
                .ok_or(CalibrationDefect::InvalidMeasurement { row: i })?;
            if record.factor(&row.shape).is_some() {
                return Err(CalibrationDefect::DuplicateShape { row: i });
            }
            record.0.push(row);
        }
        Ok(record)
    }
}

impl Measurement {
    fn fields(&self) -> Fields {
        use FactScalar::{Integer, String as Text, TimestampMs};
        let shape = &self.shape;
        let rotation = match shape.rotation {
            None => "unknown",
            Some(CaptureRotation::R0) => "r0",
            Some(CaptureRotation::R90) => "r90",
            Some(CaptureRotation::R180) => "r180",
            Some(CaptureRotation::R270) => "r270",
        };
        let anchor = match shape.anchor_area {
            DisplayArea::Screen => "screen",
            DisplayArea::SafeArea => "safe_area",
        };
        let mut row = Fields::from([
            ("width".into(), Integer(shape.width.into())),
            ("height".into(), Integer(shape.height.into())),
            ("rotation".into(), Text(rotation.into())),
            ("anchor_area".into(), Text(anchor.into())),
            ("digest".into(), Text(shape.digest.clone())),
            ("generation".into(), Integer(shape.generation.into())),
            ("factor_milli".into(), Integer(self.factor_milli.into())),
            ("score_milli".into(), Integer(self.score_milli.into())),
            ("misplaced_px".into(), Integer(self.misplaced_px.into())),
            ("page".into(), Text(self.page.clone())),
            ("run".into(), Text(self.run.clone())),
            (
                "measured_at_unix_ms".into(),
                TimestampMs(self.measured_at_unix_ms),
            ),
        ]);
        if let Some(i) = shape.insets {
            for (key, value) in [
                ("left", i.left),
                ("top", i.top),
                ("right", i.right),
                ("bottom", i.bottom),
            ] {
                row.insert(key.into(), Integer(value.into()));
            }
        }
        row
    }

    fn read(row: &Fields) -> Option<Self> {
        let number = |key: &str| match row.get(key)? {
            FactScalar::Integer(n) => u32::try_from(*n).ok(),
            _ => None,
        };
        let text = |key: &str| match row.get(key)? {
            FactScalar::String(s) if !s.is_empty() => Some(s.as_str()),
            _ => None,
        };
        let rotation = match text("rotation")? {
            "unknown" => None,
            "r0" => Some(CaptureRotation::R0),
            "r90" => Some(CaptureRotation::R90),
            "r180" => Some(CaptureRotation::R180),
            "r270" => Some(CaptureRotation::R270),
            _ => return None,
        };
        let anchor_area = match text("anchor_area")? {
            "screen" => DisplayArea::Screen,
            "safe_area" => DisplayArea::SafeArea,
            _ => return None,
        };
        let insets = match row.len() {
            12 if anchor_area == DisplayArea::Screen => None,
            16 => Some(CaptureInsets {
                left: number("left")?,
                top: number("top")?,
                right: number("right")?,
                bottom: number("bottom")?,
            }),
            _ => return None,
        };
        let shape = Shape {
            width: number("width")?,
            height: number("height")?,
            rotation,
            insets,
            anchor_area,
            digest: text("digest")?.into(),
            generation: number("generation")?,
        };
        let FactScalar::TimestampMs(measured_at_unix_ms) = *row.get("measured_at_unix_ms")? else {
            return None;
        };
        let factor_milli = number("factor_milli")?;
        let score_milli = number("score_milli")?;
        let misplaced_px = number("misplaced_px")?;
        let run = text("run")?;
        if shape.width == 0
            || shape.height == 0
            || shape.digest.len() != 64
            || !shape.digest.bytes().all(|b| b.is_ascii_hexdigit())
            || !(1_000..=8_000).contains(&factor_milli)
            || score_milli > 1_000
            || misplaced_px > actingcommand_execution_kernel::CALIBRATION_TOLERANCE_PX
            || measured_at_unix_ms == 0
            || serde_json::from_value::<actingcommand_contract::RunId>(serde_json::Value::String(
                run.into(),
            ))
            .is_err()
        {
            return None;
        }
        Some(Self {
            shape,
            factor_milli,
            score_milli,
            misplaced_px,
            page: text("page")?.into(),
            run: run.into(),
            measured_at_unix_ms,
        })
    }
}
