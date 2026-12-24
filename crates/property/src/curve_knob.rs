//! Ручка-кривая: пределы, смысл осей и вид на графике.
use crate::{Curve, CurveEnds, Span};

#[derive(Debug, Clone, PartialEq)]
pub struct CurveKnob {
    pub(crate) default: Curve,
    pub(crate) limits: Span,
    pub(crate) axis: CurveAxis,
    pub(crate) graph: Option<String>,
    pub(crate) color: Option<[f32; 4]>,
}

/// Что отложено у кривой слева направо. От этого зависят фон графика и края кривой.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveAxis {
    Plain,
    /// От чёрного к белому.
    Tone,
    /// Круг оттенков, начиная с красного.
    Hue,
    /// От серого к яркому цвету.
    Saturation,
}

impl CurveAxis {
    pub const fn ends(self) -> CurveEnds {
        match self {
            Self::Plain | Self::Tone | Self::Saturation => CurveEnds::Open,
            Self::Hue => CurveEnds::Joined,
        }
    }
}

impl CurveKnob {
    /// Предел высоты точек.
    pub const fn limits(&self) -> Span {
        self.limits
    }

    /// Кривая, которая ничего не меняет.
    pub const fn at_rest(&self) -> &Curve {
        &self.default
    }

    pub const fn axis(&self) -> CurveAxis {
        self.axis
    }

    /// Имя графика: кривые с одним именем стоят на нём вместе.
    pub fn graph(&self) -> Option<&str> {
        self.graph.as_deref()
    }

    /// Цвет линии, если автор его выбрал.
    pub const fn color(&self) -> Option<[f32; 4]> {
        self.color
    }
}
