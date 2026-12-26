//! Фигура в один момент времени.
use super::{PenPath, Shape, ShapeBuild, ShapeKind};
use crate::model::repaint::Shade;
use crate::model::{mask::MaskVector, physics::LimpCourse, project::LaidArea, time::Time};
use figures::{Between, Cap, Dashes, Figure, Join, Knot, Line, Side, Tip, Track};
use property::{Form, Gradient, Id, KnobValue};
use std::sync::LazyLock;

/// Ручки, которые программа знает по имени.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKnob {
    /// Вид фигуры или точки пера.
    Form,
    Fill,
    FillColor,
    FillGradient,
    GradientCourse,
    GradientAngle,
    Width,
    Height,
    Padding,
    Corners,
    CornerRadii,
    EachCorner,
    Hole,
    Sweep,
    Start,
    Sides,
    Tips,
    Waist,
    NotchCorners,
    Tail,
    TailWidth,
    Outline,
    OutlineColor,
    OutlineWidth,
    OutlineSide,
    OutlineCorners,
    OutlineScales,
    From,
    To,
    Bend,
    Closed,
    LineInk,
    LineGradient,
    LineCap,
    DrawFrom,
    DrawTo,
    Dashed,
    Dash,
    DashGap,
    DashShift,
    TaperStart,
    TaperEnd,
    TipStart,
    TipEnd,
    TipSize,
}

impl ShapeKnob {
    pub const SIZE: [Self; 2] = [Self::Width, Self::Height];
    /// Ручки, которые ставят линию на место.
    pub const ENDS: [Self; 3] = [Self::From, Self::To, Self::Bend];

    const ALL: [(Self, &'static str); 45] = [
        (Self::Form, "form"),
        (Self::Fill, "fill"),
        (Self::FillColor, "fill_color"),
        (Self::FillGradient, "fill_gradient"),
        (Self::GradientCourse, "gradient_course"),
        (Self::GradientAngle, "gradient_angle"),
        (Self::Width, "width"),
        (Self::Height, "height"),
        (Self::Padding, "padding"),
        (Self::Corners, "corners"),
        (Self::CornerRadii, "corner_radii"),
        (Self::EachCorner, "each_corner"),
        (Self::Hole, "hole"),
        (Self::Sweep, "sweep"),
        (Self::Start, "start"),
        (Self::Sides, "sides"),
        (Self::Tips, "tips"),
        (Self::Waist, "waist"),
        (Self::NotchCorners, "notch_corners"),
        (Self::Tail, "tail"),
        (Self::TailWidth, "tail_width"),
        (Self::Outline, "outline"),
        (Self::OutlineColor, "outline_color"),
        (Self::OutlineWidth, "outline_width"),
        (Self::OutlineSide, "outline_side"),
        (Self::OutlineCorners, "outline_corners"),
        (Self::OutlineScales, "outline_scales"),
        (Self::From, "from"),
        (Self::To, "to"),
        (Self::Bend, "bend"),
        (Self::Closed, "closed"),
        (Self::LineInk, "line_ink"),
        (Self::LineGradient, "line_gradient"),
        (Self::LineCap, "line_cap"),
        (Self::DrawFrom, "draw_from"),
        (Self::DrawTo, "draw_to"),
        (Self::Dashed, "dashed"),
        (Self::Dash, "dash"),
        (Self::DashGap, "dash_gap"),
        (Self::DashShift, "dash_shift"),
        (Self::TaperStart, "taper_start"),
        (Self::TaperEnd, "taper_end"),
        (Self::TipStart, "tip_start"),
        (Self::TipEnd, "tip_end"),
        (Self::TipSize, "tip_size"),
    ];

    /// Постоянное имя ручки: им она названа в описании и в файле проекта.
    pub fn id(self) -> Id {
        static IDS: LazyLock<[Id; ShapeKnob::ALL.len()]> = LazyLock::new(|| {
            ShapeKnob::ALL.map(|(_, name)| {
                #[expect(clippy::expect_used, reason = "имена встроены и проверены тестом")]
                let id = Id::new(name).expect("имя ручки годное");
                id
            })
        });
        IDS[self as usize]
    }
}

/// Цвета — какими их видно на экране, с непрозрачностью.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeFill {
    Color([f32; 4]),
    Linear { colors: Gradient, angle: f32 },
    Radial(Gradient),
}

/// Чем нарисована линия.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeLineInk {
    Color([f32; 4]),
    /// Цвета сменяют друг друга вдоль линии.
    Along(Gradient),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeOutline {
    pub ink: ShapeLineInk,
    /// Линия без оглядки на масштаб клипа.
    pub line: Line,
    /// Растёт ли линия вместе с масштабом клипа.
    pub scales: bool,
}

/// Конец линии.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineEnd {
    Start,
    Finish,
}

impl LineEnd {
    pub const BOTH: [Self; 2] = [Self::Start, Self::Finish];

    pub const fn knob(self) -> ShapeKnob {
        match self {
            Self::Start => ShapeKnob::From,
            Self::Finish => ShapeKnob::To,
        }
    }
}

/// Куда линию увели предметы и физика, в точках клипа.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EndShifts {
    /// Насколько уехали начало и конец.
    pub ends: [MaskVector; 2],
    /// Ход верёвки или пружины вместо нарисованного. `None` — линия такая, какой её провели.
    pub course: Option<LimpCourse>,
}

/// Что рисовать.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeForm {
    pub figure: Figure,
    /// Где стоит рамка фигуры относительно середины клипа и какая она.
    pub area: LaidArea,
    pub fill: Option<ShapeFill>,
    pub outline: Option<ShapeOutline>,
}

/// Чтение ручек на один момент.
struct Reader<'a> {
    shape: &'a Shape,
    moment: Moment,
}

#[derive(Debug, Clone, Copy)]
enum Moment {
    /// Время от начала клипа.
    At(Time),
    /// Постоянные значения, как будто ключей и связей нет.
    Constant,
}

impl Reader<'_> {
    fn value(&self, knob: ShapeKnob) -> Option<KnobValue> {
        match self.moment {
            Moment::At(at) => self.shape.value_at(knob.id(), at),
            Moment::Constant => self.shape.constant(knob.id()).cloned(),
        }
    }

    /// Ручки, которой у этого вида нет, в этом виде и не спрашивают; ноль — безобидный ответ.
    fn number(&self, knob: ShapeKnob) -> f32 {
        let value = self.value(knob);
        value.and_then(|value| value.number()).unwrap_or_default()
    }

    fn pixels(&self, knob: ShapeKnob) -> f64 {
        f64::from(self.number(knob))
    }

    fn share(&self, knob: ShapeKnob) -> f64 {
        self.pixels(knob) / 100.0
    }

    fn vector(&self, knob: ShapeKnob) -> MaskVector {
        let value = self.value(knob);
        match value.as_ref().and_then(KnobValue::vector) {
            Some(&[x, y]) => MaskVector::new(x, y),
            _ => MaskVector::ZERO,
        }
    }

    fn count(&self, knob: ShapeKnob) -> u32 {
        self.number(knob).round().max(0.0) as u32
    }

    fn is_on(&self, knob: ShapeKnob) -> bool {
        self.value(knob) == Some(KnobValue::Flag(true))
    }

    fn color(&self, knob: ShapeKnob) -> [f32; 4] {
        match self.value(knob) {
            Some(KnobValue::Color(color)) => color,
            _ => [0.0; 4],
        }
    }

    fn choice(&self, knob: ShapeKnob) -> &'static str {
        match self.value(knob) {
            Some(KnobValue::Choice(id)) => id.as_str(),
            _ => "",
        }
    }

    fn form(&self) -> Option<Form> {
        match self.value(ShapeKnob::Form)? {
            KnobValue::Form(form) => Some(form),
            _ => None,
        }
    }

    /// Фигура, точки которой отсчитаны от `center`. `None` — файл испорчен: рисовать нечего.
    fn figure(&self, center: MaskVector, shifts: &EndShifts) -> Option<Figure> {
        if let Some(course) = &shifts.course {
            return Some(Figure::Track(counted_from(&smooth(course), center)));
        }
        match self.shape.kind() {
            // У рисунка и линии ключей формы не бывает.
            ShapeKind::Drawing => Some(Figure::Outlines(self.shape.outlines()?.clone())),
            ShapeKind::Line | ShapeKind::Arrow => {
                Some(Figure::Track(counted_from(&self.arc(shifts), center)))
            }
            _ => self.formed(&self.form()?, center),
        }
    }

    fn formed(&self, form: &Form, center: MaskVector) -> Option<Figure> {
        match form {
            Form::Named(name) => self.named(ShapeKind::from_key(name.as_str())?),
            Form::Drawn(_) => {
                let track = PenPath::of(form)?.track(self.is_on(ShapeKnob::Closed));
                Some(Figure::Track(counted_from(&track, center)))
            }
            Form::Between(passage) => {
                let [from, to] = [&passage.from, &passage.to].map(|form| self.formed(form, center));
                let share = f64::from(passage.share);
                Some(Figure::Between(Box::new(Between::new(from?, to?, share))))
            }
        }
    }

    /// Фигура с шириной и высотой. `None` — это не она.
    fn named(&self, kind: ShapeKind) -> Option<Figure> {
        Some(match kind {
            ShapeKind::Rectangle => Figure::Rectangle {
                corners: self.corners(),
            },
            ShapeKind::Ellipse => Figure::Ellipse {
                hole: self.share(ShapeKnob::Hole),
                start_degrees: self.pixels(ShapeKnob::Start),
                sweep_degrees: self.pixels(ShapeKnob::Sweep),
            },
            ShapeKind::Polygon => Figure::Polygon {
                sides: self.count(ShapeKnob::Sides),
                rounding: self.pixels(ShapeKnob::Corners),
            },
            ShapeKind::Star => Figure::Star {
                tips: self.count(ShapeKnob::Tips),
                waist: self.share(ShapeKnob::Waist),
                tip_rounding: self.pixels(ShapeKnob::Corners),
                notch_rounding: self.pixels(ShapeKnob::NotchCorners),
            },
            ShapeKind::Callout => Figure::Callout {
                rounding: self.pixels(ShapeKnob::Corners),
                tail: point_of(self.vector(ShapeKnob::Tail)),
                tail_width: self.pixels(ShapeKnob::TailWidth),
            },
            ShapeKind::Drawing | ShapeKind::Line | ShapeKind::Arrow | ShapeKind::Path => {
                return None;
            }
        })
    }

    /// Линия в точках клипа.
    fn arc(&self, shifts: &EndShifts) -> Track {
        let [start, finish] = LineEnd::BOTH.map(|end| self.vector(end.knob()));
        let [start_shift, finish_shift] = shifts.ends;
        Track::arc(
            point_of(start.plus(start_shift)),
            point_of(finish.plus(finish_shift)),
            point_of(self.vector(ShapeKnob::Bend)),
        )
    }

    /// Линия или путь в точках клипа. `None` — у фигуры ширина и высота.
    fn course(&self, shifts: &EndShifts) -> Option<Figure> {
        let is_box = self.shape.kind().build() == ShapeBuild::Box;
        let figure = (!is_box).then(|| self.figure(MaskVector::ZERO, shifts));
        figure.flatten()
    }

    fn corners(&self) -> [f64; 4] {
        if self.is_on(ShapeKnob::EachCorner)
            && let Some(KnobValue::Vector4(radii)) = self.value(ShapeKnob::CornerRadii)
        {
            return radii.map(f64::from);
        }
        [self.pixels(ShapeKnob::Corners); 4]
    }

    fn fill(&self) -> Option<ShapeFill> {
        match self.choice(ShapeKnob::Fill) {
            "color" => Some(ShapeFill::Color(self.color(ShapeKnob::FillColor))),
            "gradient" => {
                let Some(KnobValue::Gradient(colors)) = self.value(ShapeKnob::FillGradient) else {
                    return None;
                };
                Some(match self.choice(ShapeKnob::GradientCourse) {
                    "radial" => ShapeFill::Radial(colors),
                    _ => ShapeFill::Linear {
                        colors,
                        angle: self.number(ShapeKnob::GradientAngle),
                    },
                })
            }
            _ => None,
        }
    }

    fn outline(&self) -> Option<ShapeOutline> {
        let is_line = self.shape.kind().build() != ShapeBuild::Box;
        if !is_line && !self.is_on(ShapeKnob::Outline) {
            return None;
        }
        let gradient = match self.value(ShapeKnob::LineGradient) {
            Some(KnobValue::Gradient(colors)) if self.choice(ShapeKnob::LineInk) == "gradient" => {
                Some(colors)
            }
            _ => None,
        };
        let color = || ShapeLineInk::Color(self.color(ShapeKnob::OutlineColor));
        let tip = |knob| match self.choice(knob) {
            "arrow" => Tip::Arrow,
            "triangle" => Tip::Triangle,
            "dot" => Tip::Dot,
            "bar" => Tip::Bar,
            _ => Tip::None,
        };
        let dashes = self.is_on(ShapeKnob::Dashed).then(|| Dashes {
            dash: self.pixels(ShapeKnob::Dash),
            gap: self.pixels(ShapeKnob::DashGap),
            shift: self.pixels(ShapeKnob::DashShift),
        });
        // У обводки концов и сужения нет: там, где у неё начало, человек ничего не ставил.
        let line_only = |[one, other]: [ShapeKnob; 2]| {
            if is_line {
                [self.share(one), self.share(other)]
            } else {
                [0.0; 2]
            }
        };
        Some(ShapeOutline {
            ink: gradient.map_or_else(color, ShapeLineInk::Along),
            scales: self.is_on(ShapeKnob::OutlineScales),
            line: Line {
                width: self.pixels(ShapeKnob::OutlineWidth),
                side: match self.choice(ShapeKnob::OutlineSide) {
                    _ if is_line => Side::Middle,
                    "outside" => Side::Outside,
                    "center" => Side::Middle,
                    _ => Side::Inside,
                },
                join: match self.choice(ShapeKnob::OutlineCorners) {
                    "round" => Join::Round,
                    "cut" => Join::Cut,
                    _ => Join::Sharp,
                },
                stretch: [1.0; 2],
                cap: match self.choice(ShapeKnob::LineCap) {
                    "round" => Cap::Round,
                    "square" => Cap::Square,
                    _ => Cap::Flat,
                },
                dashes,
                taper: line_only([ShapeKnob::TaperStart, ShapeKnob::TaperEnd]),
                drawn: [
                    self.share(ShapeKnob::DrawFrom),
                    self.share(ShapeKnob::DrawTo),
                ],
                tips: [tip(ShapeKnob::TipStart), tip(ShapeKnob::TipEnd)],
                tip_size: if is_line {
                    self.share(ShapeKnob::TipSize)
                } else {
                    1.0
                },
            },
        })
    }
}

pub(super) fn point_of(place: MaskVector) -> [f64; 2] {
    [f64::from(place.x), f64::from(place.y)]
}

/// Путь ломаной, которая отходит от него не дальше `flatness`.
pub(super) fn course_of(course: &Figure, flatness: f64) -> Vec<MaskVector> {
    let points = course.polyline(flatness).into_iter();
    points
        .map(|[x, y]| MaskVector::new(x as f32, y as f32))
        .collect()
}

/// Рамка вокруг пути, от середины клипа.
fn area_around(course: &Figure) -> LaidArea {
    // Пути без единой точки не бывает; рамка в точку — безобидный ответ.
    let [low, high] = course.bounds([0.0; 2]).unwrap_or_default();
    let vector = |[x, y]: [f64; 2]| MaskVector::new(x as f32, y as f32);
    let (low, high) = (vector(low), vector(high));
    LaidArea {
        center: low.plus(high).times(0.5),
        size: high.minus(low),
    }
}

/// Гладкая кривая через точки каждого куска.
fn smooth(course: &LimpCourse) -> Track {
    let knots = course.iter().flat_map(|run| {
        run.iter().enumerate().map(|(number, at)| {
            let before = run[number.saturating_sub(1)];
            let after = run[(number + 1).min(run.len() - 1)];
            // Ус вдоль соседей: треть пути до следующей точки.
            let whisker = point_of(after.minus(before).times(1.0 / 6.0));
            Knot {
                at: point_of(*at),
                before: whisker.map(|side| -side),
                after: whisker,
                lifts: number == 0,
            }
        })
    });
    Track {
        knots: knots.collect(),
        is_closed: false,
    }
}

/// Тот же путь, отсчитанный от `center`.
fn counted_from(track: &Track, center: MaskVector) -> Track {
    let center = point_of(center);
    let knots = track.knots.iter().map(|knot| Knot {
        at: [0, 1].map(|axis| knot.at[axis] - center[axis]),
        ..*knot
    });
    Track {
        knots: knots.collect(),
        is_closed: track.is_closed,
    }
}

/// Насколько линия выступает за рамку фигуры.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LineReach {
    pixels: f32,
    /// Растёт ли линия вместе с клипом.
    scales: bool,
}

impl LineReach {
    /// В точках клипа, который увеличен на `scale` процентов.
    pub fn at_scale(self, scale: MaskVector) -> MaskVector {
        let along = |scale: f32| match self.scales || scale == 0.0 {
            true => self.pixels,
            false => self.pixels * 100.0 / scale.abs(),
        };
        MaskVector::new(along(scale.x), along(scale.y))
    }
}

impl Shape {
    /// Фигура в момент `at` от начала клипа, у которого точка вращения — `pivot`. Концы линии уже
    /// уехали на `shifts`.
    pub fn form_at(&self, at: Time, pivot: MaskVector, shifts: &EndShifts) -> ShapeForm {
        let reader = Reader {
            shape: self,
            moment: Moment::At(at),
        };
        let area = self.area_at(at, pivot, shifts);
        let figure = reader.figure(area.center, shifts);
        ShapeForm {
            // Каждая фигура — либо с размером, либо путь.
            figure: figure.unwrap_or(Figure::Rectangle { corners: [0.0; 4] }),
            area,
            fill: reader.fill(),
            outline: reader.outline(),
        }
    }

    /// Рамка фигуры от середины клипа. Меняя размер по ключам или под музыку, фигура с шириной и
    /// высотой растёт от точки вращения `pivot`: столбик с точкой внизу стоит на месте и тянется
    /// вверх. Линия стоит там, где её точки.
    pub fn area_at(&self, at: Time, pivot: MaskVector, shifts: &EndShifts) -> LaidArea {
        self.area_of(Moment::At(at), pivot, shifts)
    }

    /// Залита ли фигура: сквозь пустую видно то, что под ней.
    pub fn is_filled_at(&self, at: Time) -> bool {
        let reader = Reader {
            shape: self,
            moment: Moment::At(at),
        };
        reader.fill().is_some()
    }

    /// Ширина обводки или линии; ноль — их нет.
    pub fn line_width_at(&self, at: Time) -> f32 {
        let reader = Reader {
            shape: self,
            moment: Moment::At(at),
        };
        let outline = reader.outline();
        outline.map_or(0.0, |outline| outline.line.width as f32)
    }

    /// На сколько линия выступает за рамку фигуры в момент `at`. У рисунка из одних линий без этого
    /// рамка была бы тоньше того, что видно.
    pub fn line_reach_at(&self, at: Time) -> LineReach {
        let reader = Reader {
            shape: self,
            moment: Moment::At(at),
        };
        let reach = reader.outline().map(|outline| LineReach {
            pixels: outline.line.width as f32
                * match outline.line.side {
                    Side::Inside => 0.0,
                    Side::Middle => 0.5,
                    Side::Outside => 1.0,
                },
            scales: outline.scales,
        });
        reach.unwrap_or_default()
    }

    /// То же по одним постоянным значениям, без ключей и связей.
    pub(crate) fn own_area(&self) -> LaidArea {
        self.area_of(Moment::Constant, MaskVector::ZERO, &EndShifts::default())
    }

    fn area_of(&self, moment: Moment, pivot: MaskVector, shifts: &EndShifts) -> LaidArea {
        let size_in = |moment| {
            let reader = Reader {
                shape: self,
                moment,
            };
            let [width, height] = ShapeKnob::SIZE.map(|knob| reader.number(knob));
            MaskVector::new(width, height)
        };
        let reader = Reader {
            shape: self,
            moment,
        };
        if let Some(course) = reader.course(shifts) {
            return area_around(&course);
        }
        let (own, now) = (size_in(Moment::Constant), size_in(moment));
        let away = |pivot: f32, own: f32, now: f32| {
            if own > 0.0 {
                pivot * (1.0 - now / own)
            } else {
                0.0
            }
        };
        LaidArea {
            center: MaskVector::new(away(pivot.x, own.x, now.x), away(pivot.y, own.y, now.y)),
            size: now,
        }
    }

    /// Сама линия ломаной, в точках клипа: по ней узнают, попала ли в неё рука. У фигуры с шириной и
    /// высотой линии нет.
    pub fn course_at(&self, at: Time, shifts: &EndShifts) -> Vec<MaskVector> {
        /// Полточки проекта глаз на экране не различит.
        const FLATNESS: f64 = 0.5;
        let reader = Reader {
            shape: self,
            moment: Moment::At(at),
        };
        let course = reader.course(shifts);
        course.map_or_else(Vec::new, |course| course_of(&course, FLATNESS))
    }

    /// Место конца линии от середины клипа, без предмета.
    pub fn end_at(&self, end: LineEnd, at: Time) -> MaskVector {
        let reader = Reader {
            shape: self,
            moment: Moment::At(at),
        };
        reader.vector(end.knob())
    }

    /// Цвета, которыми фигура покрашена постоянно, каждый один раз.
    pub fn shades(&self) -> Vec<Shade> {
        let reader = Reader {
            shape: self,
            moment: Moment::Constant,
        };
        let along = |colors: &Gradient| colors.stops().iter().map(|stop| stop.color).collect();
        let mut colors: Vec<[f32; 4]> = match reader.fill() {
            Some(ShapeFill::Color(color)) => vec![color],
            Some(ShapeFill::Linear { colors, .. } | ShapeFill::Radial(colors)) => along(&colors),
            None => Vec::new(),
        };
        match reader.outline().map(|outline| outline.ink) {
            Some(ShapeLineInk::Color(color)) => colors.push(color),
            Some(ShapeLineInk::Along(more)) => colors.extend::<Vec<_>>(along(&more)),
            None => {}
        }
        let mut shades = Vec::new();
        for shade in colors.into_iter().map(Shade::of) {
            if !shades.contains(&shade) {
                shades.push(shade);
            }
        }
        shades
    }
}

/// Имя ручки по её месту в списке: проверке нужны все.
#[cfg(test)]
pub(super) fn known(index: usize) -> Option<Id> {
    let (knob, name) = *ShapeKnob::ALL.get(index)?;
    assert_eq!(knob as usize, index, "порядок списка — порядок вариантов");
    assert_eq!(knob.id().as_str(), name);
    Some(knob.id())
}
