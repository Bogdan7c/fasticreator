//! Рисование фигуры в кадре: какую выбрали, откуда её ведут и что уже поставили пером.
use crate::{
    library::DEFAULT_TEXT_DURATION,
    model::{
        clip_style::ClipStyle,
        mask::{ContourPoint, MaskVector},
        project::ClipSpec,
        settings::FrameSize,
        shape::{PenPath, Shape, ShapeKind},
        time::{Time, TimeRange},
    },
};

/// Начатая фигура.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawStart {
    /// Где нажали, в точках проекта от середины кадра.
    pub place: MaskVector,
    /// Когда фигура появится: момент нажатия, даже если показ идёт.
    pub at: Time,
}

/// Путь, который ещё ведут пером. В документ он попадёт целиком.
#[derive(Debug, Clone, PartialEq)]
pub struct PenDraft {
    /// Когда путь появится.
    at: Time,
    /// Места — от середины кадра.
    points: Vec<ContourPoint>,
    /// Кнопка ещё нажата: рука гнёт последнюю точку.
    is_bending: bool,
}

impl PenDraft {
    pub const fn new(at: Time) -> Self {
        Self {
            at,
            points: Vec::new(),
            is_bending: false,
        }
    }

    pub fn points(&self) -> &[ContourPoint] {
        &self.points
    }

    pub const fn is_bending(&self) -> bool {
        self.is_bending
    }

    pub(super) fn place(&mut self, position: MaskVector) {
        if self.points.len() < PenPath::MOST_POINTS {
            self.points.push(ContourPoint::corner(position));
            self.is_bending = true;
        }
    }

    /// Рука тянет от только что поставленной точки: усы расходятся в обе стороны.
    pub fn bend(&mut self, reach: MaskVector) {
        if let Some(point) = self.points.last_mut().filter(|_| self.is_bending) {
            point.handle_out = reach;
            point.handle_in = reach.times(-1.0);
        }
    }

    pub const fn release(&mut self) {
        self.is_bending = false;
    }

    /// Готовый путь на своём месте. `None` — из одной точки линии не выйдет.
    pub fn finished(&self, is_closed: bool, frame: FrameSize) -> Option<ClipSpec> {
        let path = PenPath::new(self.points.clone())?;
        let (shape, middle) = Shape::penned(path, is_closed, frame).centered();
        Some(shape_clip(shape, middle, self.at))
    }
}

/// Клип с фигурой, чья середина стоит в кадре в `middle`.
pub fn shape_clip(shape: Shape, middle: MaskVector, at: Time) -> ClipSpec {
    let end = Time::from_ticks(at.ticks().saturating_add(DEFAULT_TEXT_DURATION.ticks()));
    let mut style = ClipStyle::default();
    style.put_middle(middle);
    ClipSpec::shape(shape, TimeRange::assume(at, end)).with_style(style)
}

/// Инструмент берут кнопкой над кадром, и служит он для одной фигуры: дальше её уже правят.
#[derive(Debug, Clone, Default)]
pub struct DrawTool {
    kind: Option<ShapeKind>,
    start: Option<DrawStart>,
    pen: Option<PenDraft>,
}

impl DrawTool {
    pub const fn kind(&self) -> Option<ShapeKind> {
        self.kind
    }

    /// Берёт инструмент, а тот же самый — кладёт обратно.
    pub fn pick(&mut self, kind: ShapeKind) {
        let is_same = self.kind == Some(kind);
        *self = Self {
            kind: (!is_same).then_some(kind),
            ..Self::default()
        };
    }

    pub fn put_away(&mut self) {
        *self = Self::default();
    }

    pub const fn start(&self) -> Option<DrawStart> {
        self.start
    }

    pub const fn begin(&mut self, start: DrawStart) {
        self.start = Some(start);
    }

    pub const fn pen(&self) -> Option<&PenDraft> {
        self.pen.as_ref()
    }

    /// Начатый путь; если его ещё нет, он начнётся в момент `at`.
    pub(super) fn pen_from(&mut self, at: Time) -> &mut PenDraft {
        self.pen.get_or_insert_with(|| PenDraft::new(at))
    }

    pub const fn pen_mut(&mut self) -> Option<&mut PenDraft> {
        self.pen.as_mut()
    }

    /// Убирает последнюю точку пути. `false` — убирать нечего.
    pub fn undo_point(&mut self) -> bool {
        let Some(pen) = &mut self.pen else {
            return false;
        };
        pen.points.pop();
        pen.is_bending = false;
        if pen.points.is_empty() {
            self.pen = None;
        }
        true
    }
}
