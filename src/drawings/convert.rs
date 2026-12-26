//! Детали файла становятся фигурами редактора: с заливкой, обводкой и местом в кадре.
use super::gradient::{Frame, Laid, laid};
use crate::model::{
    drawing::{Drawing, DrawingFile, DrawnPart},
    mask::MaskVector,
    settings::FrameSize,
    shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
};
use effect_catalog::KnobValues;
use figures::{Knot, Outlines, Piece, Track};
use property::{Gradient, KnobKind, KnobValue};
use std::{collections::BTreeSet, path::Path};
use svg_picture::{Cap, Course, Join, Paint, Part, Picture, ReadError, Skipped, SpareFonts};

/// Насколько листы разной формы ещё считаются одинаковыми: доля стороны.
const SAME_FORM: f64 = 0.01;
/// Насколько середина круглого градиента может отойти от середины детали: доля её стороны.
const CENTERED: f64 = 0.1;
/// В таких долях хранится увеличение: число в файле проекта остаётся точным.
const MILLION: f64 = 1e6;

/// Прочитанный и переведённый рисунок.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReadDrawing {
    picture: Picture,
    path: String,
    print: u64,
}

/// Отпечаток содержимого файла: по нему видно, что файл стал другим.
pub(crate) fn print_of(content: &[u8]) -> u64 {
    // FNV-1a: стандартный хеш вправе смениться с новой версией Rust, и все графики сочли бы файл новым.
    let add = |print: u64, byte: &u8| (print ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    content.iter().fold(0xcbf2_9ce4_8422_2325, add)
}

impl ReadDrawing {
    pub(crate) fn read(path: &Path, content: &[u8], fonts: &SpareFonts) -> Result<Self, ReadError> {
        Ok(Self {
            picture: svg_picture::read(content, fonts)?,
            path: path.to_string_lossy().into_owned(),
            print: print_of(content),
        })
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    pub(crate) const fn print(&self) -> u64 {
        self.print
    }

    /// Шрифты, которых на компьютере нет: их надписи набраны другими.
    pub(crate) const fn replaced_fonts(&self) -> &BTreeSet<String> {
        &self.picture.replaced_fonts
    }

    /// Что в файле есть, а в редактор не попадёт.
    pub(crate) fn skipped(&self) -> BTreeSet<Skipped> {
        let mut skipped = self.picture.skipped.clone();
        let is_shifted = self.picture.parts.iter().any(|part| {
            let paints = [
                part.fill.as_ref(),
                part.line.as_ref().map(|line| &line.paint),
            ];
            paints
                .into_iter()
                .flatten()
                .any(|paint| off_center(paint, part))
        });
        if is_shifted {
            skipped.insert(Skipped::Gradients);
        }
        skipped
    }

    /// Рисунок, вписанный в кадр. Лист той же формы, что и кадр, занимает его целиком: такой рисуют
    /// нарочно под этот кадр. Остальные занимают долю `share`.
    pub(crate) fn fitted(&self, frame: FrameSize, share: f32) -> Drawing {
        let frame = [f64::from(frame.width()), f64::from(frame.height())];
        let ratio = [0, 1].map(|axis| frame[axis] / self.picture.size[axis].max(f64::EPSILON));
        let is_same_form = (ratio[0] / ratio[1] - 1.0).abs() <= SAME_FORM;
        let share = if is_same_form { 1.0 } else { f64::from(share) };
        self.scaled(ratio[0].min(ratio[1]) * share)
    }

    /// Тот же рисунок на месте прежнего: увеличен ровно так же, как `before`.
    pub(crate) fn instead_of(&self, before: &DrawingFile) -> Drawing {
        let mut drawing = self.scaled(before.scale_millionths as f64 / MILLION);
        drawing.file.is_followed = before.is_followed;
        drawing
    }

    fn scaled(&self, scale: f64) -> Drawing {
        let millionths = (scale * MILLION).round().max(1.0);
        let scale = millionths / MILLION;
        let parts = self.picture.parts.iter();
        let parts: Vec<DrawnPart> = parts
            .filter_map(|part| drawn(part, self.picture.size, scale))
            .collect();
        let name = Path::new(&self.path).file_name();
        Drawing {
            name: name.map_or_else(|| self.path.clone(), |name| name.to_string_lossy().into()),
            file: DrawingFile {
                path: self.path.clone(),
                print: self.print,
                is_followed: true,
                scale_millionths: millionths as u64,
                names: parts.iter().map(|part| part.name.clone()).collect(),
            },
            parts,
        }
    }
}

/// `None` — у детали нет ни одной точки на своём месте.
fn drawn(part: &Part, sheet: [f64; 2], scale: f64) -> Option<DrawnPart> {
    let pieces = part.pieces.iter().map(|piece| Piece {
        tracks: piece
            .tracks
            .iter()
            .map(|track| grown(track, scale))
            .collect(),
        rule: piece.rule,
    });
    let (outlines, middle) = Outlines::centered(pieces.collect())?;
    let frame = Frame {
        center: middle.map(|side| side / scale),
        size: outlines.size().map(|side| side / scale),
    };
    let mut shape = Shape::traced(outlines);
    let mut values = Values::default();
    match &part.fill {
        Some(paint) => values.fill(paint, frame),
        None => values.choose(ShapeKnob::Fill, "none"),
    }
    if let Some(line) = &part.line {
        values.line(line, frame, scale);
    }
    shape.edit(ShapeEdit::Values(values.0));
    let place = [0, 1].map(|axis| (middle[axis] - sheet[axis] * scale / 2.0) as f32);
    Some(DrawnPart {
        name: part.name.clone(),
        shape,
        place: MaskVector::new(place[0], place[1]),
    })
}

fn grown(track: &Track, scale: f64) -> Track {
    let larger = |place: [f64; 2]| place.map(|part| part * scale);
    let knots = track.knots.iter().map(|knot| Knot {
        at: larger(knot.at),
        before: larger(knot.before),
        after: larger(knot.after),
        lifts: knot.lifts,
    });
    Track {
        knots: knots.collect(),
        is_closed: track.is_closed,
    }
}

/// Значения ручек, которые даёт файл.
#[derive(Default)]
struct Values(KnobValues);

/// Что вышло из краски файла.
enum Ink {
    Flat([f32; 4]),
    Flowing(Laid),
}

impl Values {
    fn set(&mut self, knob: ShapeKnob, value: impl Into<KnobValue>) {
        self.0.insert(knob.id(), value.into());
    }

    fn choose(&mut self, knob: ShapeKnob, option: &str) {
        let described = ShapeKind::Drawing.knob(knob.id()).map(property::Knob::kind);
        let Some(KnobKind::Choice(choice)) = described else {
            return;
        };
        let mut options = choice.options().iter();
        if let Some(option) = options.find(|one| one.id.as_str() == option) {
            self.0.insert(knob.id(), KnobValue::Choice(option.id));
        }
    }

    fn fill(&mut self, paint: &Paint, frame: Frame) {
        match ink(paint, frame) {
            Ink::Flat(color) => {
                self.choose(ShapeKnob::Fill, "color");
                self.set(ShapeKnob::FillColor, KnobValue::Color(color));
            }
            Ink::Flowing(Laid { colors, angle }) => {
                self.choose(ShapeKnob::Fill, "gradient");
                self.set(ShapeKnob::FillGradient, KnobValue::Gradient(colors));
                match angle {
                    Some(angle) => {
                        self.choose(ShapeKnob::GradientCourse, "linear");
                        self.set(ShapeKnob::GradientAngle, angle);
                    }
                    None => self.choose(ShapeKnob::GradientCourse, "radial"),
                }
            }
        }
    }

    fn line(&mut self, line: &svg_picture::Line, frame: Frame, scale: f64) {
        self.set(ShapeKnob::Outline, KnobValue::Flag(true));
        match ink(&line.paint, frame) {
            Ink::Flat(color) => {
                self.choose(ShapeKnob::LineInk, "color");
                self.set(ShapeKnob::OutlineColor, KnobValue::Color(color));
            }
            // У нас цвета текут вдоль линии, а не поперёк фигуры: порядок остаётся, места — нет.
            Ink::Flowing(Laid { colors, .. }) => {
                self.choose(ShapeKnob::LineInk, "gradient");
                self.set(ShapeKnob::LineGradient, KnobValue::Gradient(colors));
            }
        }
        let pixels = |length: f64| (length * scale) as f32;
        self.set(ShapeKnob::OutlineWidth, pixels(line.width));
        self.choose(ShapeKnob::OutlineSide, "center");
        let corners = match line.join {
            Join::Sharp => "sharp",
            Join::Round => "round",
            Join::Cut => "cut",
        };
        self.choose(ShapeKnob::OutlineCorners, corners);
        let cap = match line.cap {
            Cap::Flat => "flat",
            Cap::Round => "round",
            Cap::Square => "square",
        };
        self.choose(ShapeKnob::LineCap, cap);
        // Чередование длиннее пары у нас не записать: берётся его начало.
        if let Some(dash) = line.dashes.first() {
            self.set(ShapeKnob::Dashed, KnobValue::Flag(true));
            self.set(ShapeKnob::Dash, pixels(*dash));
            let gap = line.dashes.get(1).unwrap_or(dash);
            self.set(ShapeKnob::DashGap, pixels(*gap));
            self.set(ShapeKnob::DashShift, pixels(line.dash_shift));
        }
    }
}

fn ink(paint: &Paint, frame: Frame) -> Ink {
    match paint {
        Paint::Color(color) => Ink::Flat(*color),
        Paint::Gradient { stops, course } => laid(stops, course, frame).map_or_else(
            || {
                let last = stops.last().map_or([0.0; 4], |stop| stop.color);
                Ink::Flat(last)
            },
            Ink::Flowing,
        ),
    }
}

/// Стоит ли круглый градиент не посередине детали: такой мы ставим в середину.
fn off_center(paint: &Paint, part: &Part) -> bool {
    let Paint::Gradient {
        course: Course::Circle { center, .. },
        ..
    } = paint
    else {
        return false;
    };
    let Some((outlines, middle)) = Outlines::centered(part.pieces.clone()) else {
        return false;
    };
    (0..2).any(|axis| (center[axis] - middle[axis]).abs() > outlines.size()[axis] * CENTERED)
}

/// Больше цветов ручка не берёт; проверено при сборке градиента.
const _: () = assert!(Gradient::MOST_STOPS > 2);
