//! Инструмент маски в просмотре: какую маску правят и какой контур рисуют.
//!
//! Недорисованный контур в документ не попадает: до замыкания это не маска, и отмена с
//! автосохранением не должны его видеть.
use super::{color_eye::ColorEye, object_fix::ObjectFixing, object_search::ObjectSearch};
use crate::{
    editor::color_pick::PickMode,
    model::{
        ids::{ClipId, MaskId},
        mask::{Contour, ContourPoint, MaskLook, MaskOwner, MaskTemplate, MaskValues, MaskVector},
        project::Clip,
    },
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

/// Нажатие на цвет, который берут в маску. Каждый шаг протяжки считается от начала.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorPick {
    pub mask: MaskId,
    /// Место на кадре в долях его сторон.
    pub at: [f32; 2],
    /// Сколько точек экрана протянули. Ответ видеокарты может прийти, когда кнопку уже отпустили.
    pub path: f32,
    /// Цвет этого места; `None` — ещё в пути с видеокарты.
    pub color: Option<[f32; 3]>,
    /// Какой маска была до нажатия.
    pub before: MaskValues,
    pub mode: PickMode,
    /// Маска уже менялась: правка войдёт в историю одной записью.
    pub has_edited: bool,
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

    /// Готовая маска для списка масок `clip`, куда её рисуют.
    pub fn template_for(&self, clip: &Clip) -> Option<MaskTemplate> {
        let stack = clip.masks_of(self.owner)?;
        Some(self.template()?.joining(stack))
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
    /// Человек показывает предмет, который надо вырезать.
    Showing {
        clip: ClipId,
        owner: MaskOwner,
    },
}

#[derive(Debug, Clone, Default)]
pub struct MaskTool {
    mode: Mode,
    gesture: Option<MaskGesture>,
    /// Узнаёт цвет под указателем для маски по цвету.
    pub eye: ColorEye,
    pick: Option<ColorPick>,
    /// Предмет под рукой для маски-предмета.
    pub search: ObjectSearch,
    /// Правка вырезанного предмета руками.
    pub fixing: ObjectFixing,
    /// Место маски по цвету на кадре не показывать: видно только саму правку.
    hides_place: bool,
    /// Последним трогали плеер или инспектор: Delete относится к открытой маске, а не к клипу.
    owns_delete: bool,
}

impl MaskTool {
    /// Открывает маску: в просмотре появляются её ручки, в инспекторе — её настройки.
    pub fn edit(&mut self, mask: MaskId) {
        *self = Self {
            mode: Mode::Editing(mask),
            owns_delete: true,
            ..Self::default()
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
            owns_delete: true,
            ..Self::default()
        };
    }

    /// Начинает новую маску: предмет выбирают прямо на картинке.
    pub fn show_object(&mut self, clip: ClipId, owner: MaskOwner) {
        *self = Self {
            mode: Mode::Showing { clip, owner },
            owns_delete: true,
            ..Self::default()
        };
    }

    /// Чей предмет сейчас показывают.
    pub const fn showing(&self) -> Option<(ClipId, MaskOwner)> {
        match self.mode {
            Mode::Showing { clip, owner } => Some((clip, owner)),
            Mode::Idle | Mode::Editing(_) | Mode::Drawing(_) => None,
        }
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
            Mode::Idle | Mode::Drawing(_) | Mode::Showing { .. } => None,
        }
    }

    pub const fn draft(&self) -> Option<&ContourDraft> {
        match &self.mode {
            Mode::Drawing(draft) => Some(draft),
            Mode::Idle | Mode::Editing(_) | Mode::Showing { .. } => None,
        }
    }

    pub const fn draft_mut(&mut self) -> Option<&mut ContourDraft> {
        match &mut self.mode {
            Mode::Drawing(draft) => Some(draft),
            Mode::Idle | Mode::Editing(_) | Mode::Showing { .. } => None,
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

    /// Маску сейчас тянут или берут для неё цвет.
    pub const fn is_held(&self) -> bool {
        self.gesture.is_some() || self.pick.is_some()
    }

    pub const fn gesture(&self) -> Option<&MaskGesture> {
        self.gesture.as_ref()
    }

    /// Заканчивает жест. `false` — его и не было.
    pub fn finish_gesture(&mut self) -> bool {
        let picked = self.pick.take().is_some_and(|pick| pick.has_edited);
        self.gesture.take().is_some() || picked
    }

    /// Нажали на цвет.
    pub fn begin_pick(&mut self, pick: ColorPick) {
        self.eye.ask(Some(pick.at));
        self.pick = Some(pick);
        self.owns_delete = true;
    }

    pub const fn pick(&self) -> Option<&ColorPick> {
        self.pick.as_ref()
    }

    pub const fn pick_mut(&mut self) -> Option<&mut ColorPick> {
        self.pick.as_mut()
    }

    /// Показывать ли на кадре, что попало в маску по цвету.
    pub const fn shows_place(&self) -> bool {
        !self.hides_place
    }

    pub const fn show_place(&mut self, is_shown: bool) {
        self.hides_place = !is_shown;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ids::IdAllocator;
    use crate::test_support::DirectIds;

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
