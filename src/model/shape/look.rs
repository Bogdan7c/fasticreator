//! Фигура в один момент времени.
use super::{Shape, ShapeKind};
use crate::model::{mask::MaskVector, time::Time};
use figures::{Figure, Join, Side};
use property::{Gradient, Id, KnobValue};
use std::sync::LazyLock;

/// Ручки, которые программа знает по имени.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKnob {
    Fill,
    FillColor,
    FillGradient,
    GradientCourse,
    GradientAngle,
    Width,
    Height,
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
}

impl ShapeKnob {
    pub const SIZE: [Self; 2] = [Self::Width, Self::Height];

    const ALL: [(Self, &'static str); 25] = [
        (Self::Fill, "fill"),
        (Self::FillColor, "fill_color"),
        (Self::FillGradient, "fill_gradient"),
        (Self::GradientCourse, "gradient_course"),
        (Self::GradientAngle, "gradient_angle"),
        (Self::Width, "width"),
        (Self::Height, "height"),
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
    ];

    /// Постоянное имя ручки: им она названа в описании и в файле проекта.
    pub fn id(self) -> Id {
        static IDS: LazyLock<[Id; 25]> = LazyLock::new(|| {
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

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeOutline {
    pub color: [f32; 4],
    pub width: f32,
    pub side: Side,
    pub join: Join,
    /// Растёт ли линия вместе с масштабом клипа.
    pub scales: bool,
}

/// Что рисовать.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeForm {
    pub figure: Figure,
    pub size: MaskVector,
    pub fill: Option<ShapeFill>,
    pub outline: Option<ShapeOutline>,
}

/// Чтение ручек на один момент.
struct Reader<'a> {
    shape: &'a Shape,
    at: Time,
}

impl Reader<'_> {
    fn value(&self, knob: ShapeKnob) -> Option<KnobValue> {
        self.shape.value_at(knob.id(), self.at)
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

    fn figure(&self) -> Figure {
        match self.shape.kind() {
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
            ShapeKind::Callout => {
                let tail = self.value(ShapeKnob::Tail);
                let tail = tail.as_ref().and_then(KnobValue::vector);
                let tail = match tail {
                    Some(&[x, y]) => [f64::from(x), f64::from(y)],
                    _ => [0.0; 2],
                };
                Figure::Callout {
                    rounding: self.pixels(ShapeKnob::Corners),
                    tail,
                    tail_width: self.pixels(ShapeKnob::TailWidth),
                }
            }
        }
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
        if !self.is_on(ShapeKnob::Outline) {
            return None;
        }
        Some(ShapeOutline {
            color: self.color(ShapeKnob::OutlineColor),
            width: self.number(ShapeKnob::OutlineWidth),
            side: match self.choice(ShapeKnob::OutlineSide) {
                "outside" => Side::Outside,
                "center" => Side::Middle,
                _ => Side::Inside,
            },
            join: match self.choice(ShapeKnob::OutlineCorners) {
                "round" => Join::Round,
                "cut" => Join::Cut,
                _ => Join::Sharp,
            },
            scales: self.is_on(ShapeKnob::OutlineScales),
        })
    }
}

impl Shape {
    /// Фигура в момент `at` от начала клипа.
    pub fn form_at(&self, at: Time) -> ShapeForm {
        let reader = Reader { shape: self, at };
        ShapeForm {
            figure: reader.figure(),
            size: self.size_at(at),
            fill: reader.fill(),
            outline: reader.outline(),
        }
    }

    pub fn size_at(&self, at: Time) -> MaskVector {
        let reader = Reader { shape: self, at };
        let [width, height] = ShapeKnob::SIZE.map(|knob| reader.number(knob));
        MaskVector::new(width, height)
    }

    /// Где середина фигуры относительно середины клипа. Меняя размер по ключам или под музыку, фигура
    /// растёт от точки вращения `pivot`: столбик с точкой внизу стоит на месте и тянется вверх.
    pub fn shift_at(&self, at: Time, pivot: MaskVector) -> MaskVector {
        let (own, now) = (self.own_size(), self.size_at(at));
        let away = |pivot: f32, own: f32, now: f32| {
            if own > 0.0 {
                pivot * (1.0 - now / own)
            } else {
                0.0
            }
        };
        MaskVector::new(away(pivot.x, own.x, now.x), away(pivot.y, own.y, now.y))
    }
}

/// Имя ручки по её месту в списке: проверке нужны все.
#[cfg(test)]
pub(super) fn known(index: usize) -> Id {
    let (knob, name) = ShapeKnob::ALL[index];
    assert_eq!(knob as usize, index, "порядок списка — порядок вариантов");
    assert_eq!(knob.id().as_str(), name);
    knob.id()
}
