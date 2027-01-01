//! Поверхности, которые программа нашла на кадре под рукой. В документ отсюда не попадает ничего:
//! выбранную забирает приложение.
use crate::model::{mask::MaskVector, tracking::Corners};

/// Готова ли подсветка.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum SurfacePhase {
    /// Искать нечем или не на чем: рамку рисуют руками.
    #[default]
    Off,
    Looking {
        /// Готовая доля, от нуля до единицы.
        share: f32,
    },
    Ready,
    Failed,
}

/// Одна найденная поверхность.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoundSurface {
    /// В пикселях проекта от середины кадра.
    pub on_frame: Corners,
    /// В долях ширины картинки файла от её середины.
    pub on_picture: Corners,
}

/// Всё, что лежит под одной точкой, от маленького к большому.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SurfacesHere {
    /// Точка кадра проекта, о которой спросили.
    pub at: MaskVector,
    pub found: Vec<FoundSurface>,
    /// Номер самой правдоподобной.
    pub likely: usize,
}

#[derive(Debug, Clone, Default)]
pub struct SurfaceSearch {
    pub phase: SurfacePhase,
    /// Куда показывает рука, в пикселях проекта.
    pointer: Option<MaskVector>,
    here: Option<SurfacesHere>,
    /// На сколько поверхностей крупнее или мельче предложенной просит человек.
    step: i32,
    /// Поверхность под рукой уже выбрали: осталось дождаться ответа.
    is_picked: bool,
}

impl SurfaceSearch {
    pub const fn pointer(&self) -> Option<MaskVector> {
        self.pointer
    }

    /// Рука скользит по кадру. Выбранную точку это не меняет.
    pub const fn hover(&mut self, place: MaskVector) {
        if !self.is_picked {
            self.pointer = Some(place);
        }
    }

    /// Рука ушла с кадра: подсвечивать нечего.
    pub fn leave(&mut self) {
        if !self.is_picked {
            self.pointer = None;
            self.here = None;
        }
    }

    /// Взять то, что лежит в этой точке.
    pub const fn pick(&mut self, place: MaskVector) {
        self.pointer = Some(place);
        self.is_picked = true;
    }

    pub fn answer(&mut self, here: Option<SurfacesHere>) {
        self.here = here;
    }

    /// Отсчитывать размер от поверхности, на которой углы стоят сейчас: их могли вернуть отменой
    /// или сдвинуть рукой. Если такой среди найденных нет, отсчёт прежний.
    pub fn stand_on(&mut self, corners: Corners) {
        /// Настолько, в пикселях проекта, могут разойтись одни и те же углы после пересчётов.
        const SAME: f32 = 1.0;
        let is_same = |found: &FoundSurface| {
            let mut pairs = found.on_frame.0.iter().zip(corners.0);
            pairs.all(|(known, corner)| known.minus(corner).length() < SAME)
        };
        if let Some(here) = &self.here
            && let Some(index) = here.found.iter().position(is_same)
        {
            self.step = index as i32 - here.likely as i32;
        }
    }

    /// Следующая по размеру: вверх — крупнее.
    pub fn resize(&mut self, by: i32) {
        if let Some(here) = &self.here {
            let last = here.found.len().saturating_sub(1) as i32;
            let likely = here.likely as i32;
            self.step = (self.step + by).clamp(-likely, last - likely);
        }
    }

    /// Можно ли взять поверхность крупнее (`by` больше нуля) или мельче.
    pub fn can_resize(&self, by: i32) -> bool {
        self.here.as_ref().is_some_and(|here| {
            let wanted = self.index(here) as i32 + by;
            (0..here.found.len() as i32).contains(&wanted)
        })
    }

    fn index(&self, here: &SurfacesHere) -> usize {
        let last = here.found.len().saturating_sub(1) as i32;
        (here.likely as i32 + self.step).clamp(0, last) as usize
    }

    /// Поверхность, которую сейчас подсвечивают.
    pub fn current(&self) -> Option<&FoundSurface> {
        let here = self.here.as_ref()?;
        here.found.get(self.index(here))
    }

    /// По поверхности щёлкнули, а выбор ещё не забрали.
    pub const fn is_choosing(&self) -> bool {
        self.is_picked
    }

    /// Готов ли ответ о выбранной точке. Внутренний `None` — плоского там нет.
    pub fn take_picked(&mut self) -> Option<Option<FoundSurface>> {
        let here = self.here.as_ref()?;
        if !self.is_picked || Some(here.at) != self.pointer {
            return None;
        }
        self.is_picked = false;
        Some(self.current().copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(at: MaskVector, count: usize, likely: usize) -> SurfacesHere {
        let surface = |index: usize| {
            let side = (index + 1) as f32;
            let corners = [(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)];
            let corners = Corners(corners.map(|(x, y)| MaskVector::new(x, y)));
            FoundSurface {
                on_frame: corners,
                on_picture: corners,
            }
        };
        SurfacesHere {
            at,
            found: (0..count).map(surface).collect(),
            likely,
        }
    }

    fn side(surface: &FoundSurface) -> f32 {
        surface.on_frame.0[1].x
    }

    #[test]
    fn a_larger_or_smaller_one_is_chosen_step_by_step() {
        let mut search = SurfaceSearch::default();
        search.resize(1);
        assert!(search.current().is_none());
        search.answer(Some(here(MaskVector::ZERO, 3, 1)));
        assert_eq!(search.current().map(side), Some(2.0));
        assert!(search.can_resize(1) && search.can_resize(-1));
        for _ in 0..5 {
            search.resize(1);
        }
        assert_eq!(search.current().map(side), Some(3.0));
        assert!(!search.can_resize(1));
        search.resize(-1);
        assert_eq!(
            search.current().map(side),
            Some(2.0),
            "лишние шаги не копятся"
        );
        let largest = search.here.as_ref().unwrap().found[2].on_frame;
        search.stand_on(largest);
        assert!(!search.can_resize(1), "углы вернули отменой");
        search.stand_on(largest.map(|corner| corner.times(9.0)));
        assert!(!search.can_resize(1), "чужие углы отсчёта не меняют");
        search.resize(-1);
        // На соседней точке вариантов меньше, но просьба «крупнее» остаётся.
        search.resize(1);
        search.answer(Some(here(MaskVector::ZERO, 2, 0)));
        assert_eq!(search.current().map(side), Some(2.0));
    }

    #[test]
    fn a_picked_point_waits_for_its_own_answer() {
        let (first, second) = (MaskVector::new(1.0, 1.0), MaskVector::new(9.0, 9.0));
        let mut search = SurfaceSearch::default();
        search.hover(first);
        search.answer(Some(here(first, 1, 0)));
        assert_eq!(search.take_picked(), None, "на неё только посмотрели");
        search.pick(second);
        search.hover(first);
        search.leave();
        assert_eq!(search.pointer(), Some(second));
        assert_eq!(search.take_picked(), None, "ответ ещё о прошлой точке");
        search.answer(Some(here(second, 0, 0)));
        assert_eq!(search.take_picked(), Some(None), "там ничего плоского");
        assert_eq!(search.take_picked(), None);
    }
}
