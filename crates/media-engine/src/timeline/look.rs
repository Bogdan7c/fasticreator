//! Как клип ложится на то, что под ним: режим наложения и маски.
use super::{Effects, Takes, VideoEffect};
use crate::color_range::ColorRange;

/// Как цвет слоя смешивается с цветом под ним.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendMode {
    #[default]
    Normal,
    Darken,
    Multiply,
    ColorBurn,
    Lighten,
    Screen,
    Add,
    ColorDodge,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
}

/// Маска: где видно клип или где действует эффект. Все размеры — в пикселях проекта.
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    pub shape: MaskShape,
    pub operation: MaskOperation,
    pub anchor: MaskAnchor,
    /// Середина фигуры от начала отсчёта `anchor`; ось Y направлена вниз.
    pub center: [f64; 2],
    pub rotation_degrees: f64,
    /// Ширина мягкого края: половина внутри фигуры, половина снаружи.
    pub feather: f64,
    /// Насколько край отступает наружу; отрицательное число сужает фигуру.
    pub expansion: f64,
    /// 0.0 — маски как будто нет, 1.0 — действует полностью.
    pub opacity: f64,
    /// Насколько видна сама фигура: 0.0 — её нет, и маска без неё не показывает ничего, а
    /// обращённая показывает всё. Так гаснет маска, чей предмет скрылся.
    pub presence: f64,
    /// Действует всё, кроме фигуры.
    pub inverted: bool,
}

impl Mask {
    /// Зависит ли маска от того, что нарисовано на картинке.
    pub(crate) const fn reads_picture(&self) -> bool {
        matches!(self.shape, MaskShape::Color(_))
    }

    pub(crate) const fn is_object(&self) -> bool {
        matches!(self.shape, MaskShape::Object(_))
    }

    /// Меняется ли маска вместе с картинкой: запоминать такую незачем.
    pub(crate) const fn is_live(&self) -> bool {
        matches!(self.shape, MaskShape::Color(_) | MaskShape::Object(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MaskShape {
    Ellipse {
        size: [f64; 2],
    },
    Rectangle {
        size: [f64; 2],
        /// 0.0 — острые углы, 1.0 — короткая сторона скруглена целиком.
        roundness: f64,
    },
    /// Прямая через середину; действует половина кадра над ней.
    Line,
    /// Замкнутая кривая вокруг середины. Меньше трёх точек ничего не ограничивают.
    Contour(Vec<ContourPoint>),
    /// Точки такого цвета, где бы они ни были. Цвет берётся у картинки перед эффектом, поэтому у
    /// маски самого клипа такой фигуры нет: рендер её пропустит.
    Color(ColorRange),
    /// Предмет, который вырезала сеть. Живёт на картинке клипа и движется вместе с ней: своего места, поворота
    /// и отсчёта от кадра у него нет.
    Object(ObjectMask),
}

/// Вырезанный предмет и то, каким показать его край.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectMask {
    pub takes: Takes,
    /// 0.0 — край как увидела сеть, ближе к единице — всё резче.
    pub crispness: f64,
    /// Насколько гасить дрожание края между кадрами, от нуля до единицы.
    pub quiet: f64,
    /// Насколько убирать с края цвет старого фона, от нуля до единицы. У маски эффекта значения не имеет.
    pub clean: f64,
}

/// Точка контура. Ручки изгиба отсчитываются от самой точки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContourPoint {
    pub position: [f64; 2],
    /// К предыдущей точке.
    pub handle_in: [f64; 2],
    /// К следующей точке.
    pub handle_out: [f64; 2],
}

/// Что маска делает с теми, что стоят в списке раньше неё.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskOperation {
    Add,
    /// Первая в списке вычитается из целого кадра.
    Subtract,
    /// Остаётся только общее место. Первая в списке пересекается с целым кадром.
    Intersect,
}

/// К чему приклеена маска.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskAnchor {
    /// К картинке клипа: двигается, растёт и поворачивается вместе с ней.
    Clip,
    /// К кадру проекта: картинка двигается под маской.
    Frame,
}

/// Эффект изображения вместе с областью, где он действует.
#[derive(Clone, Debug, PartialEq)]
pub struct MaskedEffect {
    pub effect: VideoEffect,
    /// Без масок эффект действует везде.
    pub masks: Vec<Mask>,
    /// Номер правки в документе: по нему о ней рассказывают. На картинку не влияет. `None` — её поставил сам движок.
    pub origin: Option<u64>,
}

impl MaskedEffect {
    /// Обходит эффект и всё, что идёт с ним бок о бок.
    pub(crate) fn each(&self, visit: &mut dyn FnMut(&Self)) {
        visit(self);
        if let VideoEffect::SideBySide(members) = &self.effect {
            for member in members {
                member.each(visit);
            }
        }
    }
}

impl From<VideoEffect> for MaskedEffect {
    fn from(effect: VideoEffect) -> Self {
        Self {
            effect,
            masks: Vec::new(),
            origin: None,
        }
    }
}

impl From<Vec<VideoEffect>> for Effects<MaskedEffect> {
    fn from(effects: Vec<VideoEffect>) -> Self {
        Self::Constant(effects.into_iter().map(MaskedEffect::from).collect())
    }
}
