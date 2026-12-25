//! Рисование фигуры в кадре: какую выбрали и откуда её ведут.
use crate::model::{mask::MaskVector, shape::ShapeKind, time::Time};

/// Начатая фигура.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawStart {
    /// Где нажали, в точках проекта от середины кадра.
    pub place: MaskVector,
    /// Когда фигура появится: момент нажатия, даже если показ идёт.
    pub at: Time,
}

/// Инструмент берут кнопкой над кадром, и служит он для одной фигуры: дальше её уже правят.
#[derive(Debug, Clone, Default)]
pub struct DrawTool {
    kind: Option<ShapeKind>,
    start: Option<DrawStart>,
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
            start: None,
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
}
