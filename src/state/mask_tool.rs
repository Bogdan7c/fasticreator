//! Инструмент маски в просмотре: какую маску правят и какой контур рисуют.
//!
//! Недорисованный контур в документ не попадает: до замыкания это не маска, и отмена с
//! автосохранением не должны его видеть.
use crate::model::{
    ids::{ClipId, MaskId},
    mask::{Contour, ContourPoint, MaskLook, MaskOwner, MaskTemplate, MaskVector},
};

/// За что взялись.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskGrip {
    Body,
    /// Сторона или угол рамки: знаки говорят, с какой стороны от середины.
    Side {
        horizontal: i8,
        vertical: i8,
    },
    Rotate,
    /// Размер контура целиком.
    Scale,
    Feather,
    Point(usize),
    /// Ручка изгиба точки.
    Bend {
        point: usize,
        end: BendEnd,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BendEnd {
    In,
    Out,
}

/// Начало жеста: каждый шаг считается от него, поэтому ошибка не копится.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskGesture {
    pub mask: MaskId,
    pub grip: MaskGrip,
    /// Место нажатия в плоскости маски.
    pub start_pointer: MaskVector,
    pub start: MaskLook,
}

/// Контур, который ещё не замкнули. Точки — в плоскости маски.
#[derive(Debug, Clone, PartialEq)]
pub struct ContourDraft {
    clip: ClipId,
    owner: MaskOwner,
    points: Vec<ContourPoint>,
    /// Последнюю точку ещё держат: движение мыши выгибает её.
    bending: bool,
}

impl ContourDraft {
    pub const fn clip(&self) -> ClipId {
        self.clip
    }

    pub const fn owner(&self) -> MaskOwner {
        self.owner
    }

    pub fn points(&self) -> &[ContourPoint] {
        &self.points
    }

    pub const fn is_bending(&self) -> bool {
        self.bending
    }

    /// Готовая маска; `None` — точек ещё не хватает на площадь.
    pub fn template(&self) -> Option<MaskTemplate> {
        Contour::new(self.points.clone()).map(|contour| MaskTemplate::drawn(&contour))
    }

    /// Ставит угол. Сверх предела точек контур не растёт: останется только замкнуть его.
    pub fn place(&mut self, at: MaskVector) {
        if self.points.len() < Contour::MAX_POINTS {
            self.points.push(ContourPoint::corner(at));
            self.bending = true;
        }
    }

    /// Выгибает последнюю точку в сторону `toward`; `None` — снова делает её углом.
    pub fn bend(&mut self, toward: Option<MaskVector>) {
        if let Some(point) = self.points.last_mut() {
            let handle = toward.map_or(MaskVector::ZERO, |place| place.minus(point.position));
            point.handle_out = handle;
            point.handle_in = MaskVector::ZERO.minus(handle);
        }
    }

    pub const fn release(&mut self) {
        self.bending = false;
    }

    /// Убирает последнюю точку. `false` — точек уже нет.
    pub fn undo_point(&mut self) -> bool {
        self.bending = false;
        self.points.pop().is_some()
    }
}

#[derive(Debug, Clone, Default)]
enum Mode {
    #[default]
    Idle,
    Editing(MaskId),
    Drawing(ContourDraft),
}

#[derive(Debug, Clone, Default)]
pub struct MaskTool {
    mode: Mode,
    gesture: Option<MaskGesture>,
    /// Последним трогали плеер или инспектор: Delete относится к открытой маске, а не к клипу.
    owns_delete: bool,
}

impl MaskTool {
    /// Открывает маску: в просмотре появляются её ручки, в инспекторе — её настройки.
    pub fn edit(&mut self, mask: MaskId) {
        *self = Self {
            mode: Mode::Editing(mask),
            gesture: None,
            owns_delete: true,
        };
    }

    pub fn draw(&mut self, clip: ClipId, owner: MaskOwner) {
        let draft = ContourDraft {
            clip,
            owner,
            points: Vec::new(),
            bending: false,
        };
        *self = Self {
            mode: Mode::Drawing(draft),
            gesture: None,
            owns_delete: true,
        };
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub const fn is_open(&self) -> bool {
        !matches!(self.mode, Mode::Idle)
    }

    pub const fn edited(&self) -> Option<MaskId> {
        match self.mode {
            Mode::Editing(mask) => Some(mask),
            Mode::Idle | Mode::Drawing(_) => None,
        }
    }

    pub const fn draft(&self) -> Option<&ContourDraft> {
        match &self.mode {
            Mode::Drawing(draft) => Some(draft),
            Mode::Idle | Mode::Editing(_) => None,
        }
    }

    pub const fn draft_mut(&mut self) -> Option<&mut ContourDraft> {
        match &mut self.mode {
            Mode::Drawing(draft) => Some(draft),
            Mode::Idle | Mode::Editing(_) => None,
        }
    }

    /// Маска, к которой относится Delete.
    pub fn mask_to_delete(&self) -> Option<MaskId> {
        self.edited().filter(|_| self.owns_delete)
    }

    /// Пользователь вернулся к маске: в плеер, где она показана, или к её ручкам в инспекторе.
    pub const fn claim_delete(&mut self) {
        self.owns_delete = self.is_open();
    }

    /// Пользователь занялся таймлайном или библиотекой: клавиши снова относятся к ним.
    pub const fn release_delete(&mut self) {
        self.owns_delete = false;
    }

    pub fn begin(&mut self, gesture: MaskGesture) {
        self.gesture = Some(gesture);
        self.owns_delete = true;
    }

    pub const fn gesture(&self) -> Option<&MaskGesture> {
        self.gesture.as_ref()
    }

    /// Заканчивает жест. `false` — его и не было.
    pub fn finish_gesture(&mut self) -> bool {
        self.gesture.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ids::IdAllocator;

    #[test]
    fn a_draft_becomes_a_mask_only_with_an_area() {
        let clip = IdAllocator::default().clip();
        let mut tool = MaskTool::default();
        tool.draw(clip, MaskOwner::Clip);
        let draft = tool.draft_mut().unwrap();
        for (x, y) in [(10.0, 10.0), (30.0, 10.0)] {
            draft.place(MaskVector::new(x, y));
        }
        assert_eq!(draft.template(), None);
        draft.place(MaskVector::new(30.0, 50.0));
        draft.bend(Some(MaskVector::new(40.0, 50.0)));
        assert_eq!(draft.points()[2].handle_out, MaskVector::new(10.0, 0.0));
        assert_eq!(draft.points()[2].handle_in, MaskVector::new(-10.0, 0.0));
        assert!(draft.template().is_some());
        assert!(draft.undo_point() && !draft.is_bending());
        assert_eq!(draft.template(), None);
        tool.close();
        assert!(!tool.is_open());
    }

    #[test]
    fn delete_belongs_to_the_mask_until_something_else_is_touched() {
        let mask = IdAllocator::default().mask();
        let mut tool = MaskTool::default();
        tool.edit(mask);
        assert_eq!(tool.mask_to_delete(), Some(mask));
        tool.release_delete();
        assert_eq!((tool.mask_to_delete(), tool.edited()), (None, Some(mask)));
        tool.claim_delete();
        assert_eq!(tool.mask_to_delete(), Some(mask));
    }
}
