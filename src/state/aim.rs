//! Плитку несут над картинкой: что под рукой и за чем поедет брошенное. В документ отсюда не попадает ничего: бросок
//! забирает приложение.
use super::{
    object_search::{FoundObject, ObjectSearch},
    surface_search::{FoundSurface, SurfacePhase, SurfaceSearch},
};
use crate::{
    library::CreativeEntry,
    model::{mask::MaskVector, project::Material, tracking::Corners},
};

/// Что несут.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cargo {
    /// Титр или фигура: их рисует сам редактор.
    Text(CreativeEntry),
    /// Эффект или таблица цвета: ложится на клип под рукой.
    Effect(CreativeEntry),
    /// Видео, фото или составной клип.
    Picture(Material),
}

/// Куда целятся.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aim {
    /// В лицо или предмет: брошенное поедет рядом.
    Things,
    /// В поверхность: брошенное ляжет на неё с наклоном.
    Surface,
    /// Ни во что: брошенное просто встанет на место.
    Nothing,
}

/// Рука над картинкой.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hand {
    pub cargo: Cargo,
    /// В пикселях проекта от середины кадра.
    pub at: MaskVector,
    pub aim: Aim,
}

/// Лицо на картинке под рукой.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoundFace {
    /// В пикселях проекта от середины кадра.
    pub on_frame: Corners,
    /// В долях ширины картинки файла от её середины.
    pub on_picture: Corners,
}

impl FoundFace {
    /// Лежит ли точка в овале, который вписан в рамку лица.
    fn contains(&self, at: MaskVector) -> bool {
        let [first, second, third, fourth] = self.on_frame.0;
        let middle = first.plus(third).times(0.5);
        let across = second.minus(first).times(0.5);
        let down = fourth.minus(first).times(0.5);
        let away = at.minus(middle);
        let share = |axis: MaskVector| {
            let length = axis.x * axis.x + axis.y * axis.y;
            (away.x * axis.x + away.y * axis.y) / length.max(f32::MIN_POSITIVE)
        };
        share(across).hypot(share(down)) <= 1.0
    }

    fn area(&self) -> f32 {
        let [first, second, _, fourth] = self.on_frame.0;
        second.minus(first).length() * fourth.minus(first).length()
    }
}

/// За чем поедет брошенное.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target<'a> {
    Face(&'a FoundFace),
    Object(&'a FoundObject),
    Surface(&'a FoundSurface),
}

#[derive(Debug, Clone, Default)]
pub struct AimTool {
    hand: Option<Hand>,
    released: Option<Hand>,
    pub faces: Vec<FoundFace>,
    pub faces_phase: SurfacePhase,
    pub objects: ObjectSearch,
    pub surfaces: SurfaceSearch,
    /// Без Shift целятся в поверхности, а с ним — в предметы: так выбрал человек в настройках.
    pub prefers_surfaces: bool,
}

impl AimTool {
    pub const fn hand(&self) -> Option<Hand> {
        self.hand
    }

    pub const fn carry(&mut self, hand: Hand) {
        self.hand = Some(hand);
    }

    /// Рука ушла с картинки.
    pub const fn leave(&mut self) {
        self.hand = None;
    }

    pub const fn release(&mut self, hand: Hand) {
        self.hand = None;
        self.released = Some(hand);
    }

    pub const fn take_released(&mut self) -> Option<Hand> {
        self.released.take()
    }

    /// Под рукой картинка, на которой искать нечего: прежние находки были не о ней.
    pub fn forget_found(&mut self) {
        let hand = self.hand;
        self.rest();
        self.hand = hand;
    }

    /// Ни в руке, ни в полёте ничего нет: найденное больше не нужно.
    pub fn rest(&mut self) {
        *self = Self {
            prefers_surfaces: self.prefers_surfaces,
            ..Self::default()
        };
    }

    /// Самое маленькое лицо под точкой: в обнимку рамки перекрываются.
    pub fn face_at(&self, at: MaskVector) -> Option<&FoundFace> {
        let under = self.faces.iter().filter(|face| face.contains(at));
        under.min_by(|a, b| a.area().total_cmp(&b.area()))
    }

    /// То, что сейчас подсвечено.
    pub fn target(&self) -> Option<Target<'_>> {
        let hand = self.hand?;
        match hand.aim {
            Aim::Nothing => None,
            Aim::Surface => self.surfaces.current().map(Target::Surface),
            Aim::Things => self
                .face_at(hand.at)
                .map(Target::Face)
                .or_else(|| self.objects.current().map(Target::Object)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(x: f32, half: f32) -> FoundFace {
        let at = |dx: f32, dy: f32| MaskVector::new(x + dx * half, dy * half);
        let corners = Corners([at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)]);
        FoundFace {
            on_frame: corners,
            on_picture: corners,
        }
    }

    #[test]
    fn the_smallest_face_under_the_hand_is_taken_and_corners_of_its_box_are_not() {
        let tool = AimTool {
            faces: vec![face(0.0, 100.0), face(60.0, 30.0)],
            ..AimTool::default()
        };
        let under = |x, y| tool.face_at(MaskVector::new(x, y)).copied();
        assert_eq!(under(60.0, 0.0), Some(face(60.0, 30.0)));
        assert_eq!(under(-60.0, 0.0), Some(face(0.0, 100.0)));
        assert_eq!(under(-95.0, -95.0), None, "угол рамки — уже фон");
    }

    #[test]
    fn a_plain_drop_aims_at_nothing() {
        let mut tool = AimTool {
            faces: vec![face(0.0, 100.0)],
            ..AimTool::default()
        };
        let hand = |aim| Hand {
            cargo: Cargo::Text(CreativeEntry::Title),
            at: MaskVector::new(0.0, 0.0),
            aim,
        };
        tool.carry(hand(Aim::Things));
        assert!(matches!(tool.target(), Some(Target::Face(_))));
        tool.carry(hand(Aim::Nothing));
        assert_eq!(tool.target(), None);
        tool.release(hand(Aim::Nothing));
        assert_eq!(tool.hand(), None);
        assert!(tool.take_released().is_some() && tool.take_released().is_none());
    }
}
