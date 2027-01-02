//! Предметы, которые сеть нашла на кадре под рукой. В документ отсюда не попадает ничего: выбранный забирает
//! приложение.
use super::{surface_search::SurfacePhase, track_tool::NetworkView};
use crate::model::{
    ids::MaskId,
    mask::{ClueSide, MaskVector},
};
use crate::state::last_choice::ChoiceTurn;
use std::collections::HashMap;

/// Куда показывает рука и что она этим хочет.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointing {
    /// В пикселях проекта от середины кадра.
    pub at: MaskVector,
    pub side: ClueSide,
}

/// Один найденный предмет, уже на кадре проекта.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundObject {
    /// Номер прочтения: по нему сеть потом возьмёт именно этот предмет. `None` — вопрос был ясный.
    pub reading: Option<u8>,
    /// Замкнутые линии вокруг предмета и дыр в нём.
    pub outline: Vec<Vec<MaskVector>>,
    /// Четырёхугольники, которыми предмет закрашен.
    pub filling: Vec<[MaskVector; 4]>,
}

/// Всё, на что похож вопрос руки, от маленького к большому.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectsHere {
    pub asked: Pointing,
    pub found: Vec<FoundObject>,
    /// Номер самого вероятного.
    pub likely: usize,
}

/// Что человек выбрал.
#[derive(Debug, Clone, PartialEq)]
pub enum PickedObject {
    /// Щелчок по предмету: точка и прочтение, если у неё их несколько.
    Point(Pointing, Option<u8>),
    /// Щелчок там, где ничего не нашлось.
    Nothing,
    /// Протянутая рамка: левый верхний и правый нижний угол.
    Box(MaskVector, MaskVector),
}

#[derive(Debug, Clone, Default)]
pub struct ObjectSearch {
    pub phase: SurfacePhase,
    hand: Option<Pointing>,
    here: Option<ObjectsHere>,
    /// На сколько предметов крупнее или мельче предложенного просит человек.
    step: i32,
    /// Предмет под рукой уже выбрали: осталось дождаться ответа.
    is_picked: bool,
    /// На каком ходу выбора щёлкнули или обвели.
    asked_on: ChoiceTurn,
    /// Где начали тянуть рамку.
    pub corner: Option<MaskVector>,
    drawn: Option<(MaskVector, MaskVector)>,
}

impl ObjectSearch {
    pub const fn hand(&self) -> Option<Pointing> {
        self.hand
    }

    /// Рука скользит по кадру. Выбранную точку это не меняет.
    pub const fn hover(&mut self, hand: Pointing) {
        if !self.is_picked {
            self.hand = Some(hand);
        }
    }

    /// Рука ушла с кадра: подсвечивать нечего.
    pub fn leave(&mut self) {
        if !self.is_picked {
            self.hand = None;
            self.here = None;
        }
    }

    /// Взять то, что лежит в этой точке.
    pub const fn pick(&mut self, hand: Pointing, asked_on: ChoiceTurn) {
        self.asked_on = asked_on;
        self.hand = Some(hand);
        self.is_picked = true;
    }

    /// Взять то, что обведено рамкой.
    pub const fn pick_box(&mut self, from: MaskVector, to: MaskVector, asked_on: ChoiceTurn) {
        self.asked_on = asked_on;
        self.drawn = Some((from, to));
    }

    pub const fn asked_on(&self) -> ChoiceTurn {
        self.asked_on
    }

    pub fn answer(&mut self, here: Option<ObjectsHere>) {
        self.here = here;
    }

    pub fn has_answer_about(&self, hand: Pointing) -> bool {
        self.here.as_ref().is_some_and(|here| here.asked == hand)
    }

    /// Следующий по размеру: вверх — крупнее.
    pub fn resize(&mut self, by: i32) {
        if let Some(here) = &self.here {
            let last = here.found.len().saturating_sub(1) as i32;
            let likely = here.likely as i32;
            self.step = (self.step + by).clamp(-likely, last - likely);
        }
    }

    pub fn can_resize(&self) -> bool {
        self.here.as_ref().is_some_and(|here| here.found.len() > 1)
    }

    /// Предмет, который сейчас подсвечен.
    pub fn current(&self) -> Option<&FoundObject> {
        let here = self.here.as_ref()?;
        let last = here.found.len().saturating_sub(1) as i32;
        let index = (here.likely as i32 + self.step).clamp(0, last);
        here.found.get(index as usize)
    }

    /// Забирает выбор, когда на него есть ответ.
    pub fn take_picked(&mut self) -> Option<PickedObject> {
        if let Some((from, to)) = self.drawn.take() {
            return Some(PickedObject::Box(from, to));
        }
        let here = self.here.as_ref()?;
        if !self.is_picked || Some(here.asked) != self.hand {
            return None;
        }
        self.is_picked = false;
        let hand = self.hand?;
        Some(match self.current() {
            Some(object) => PickedObject::Point(hand, object.reading),
            None => PickedObject::Nothing,
        })
    }

    /// Щёлкнули или обвели, а выбор ещё не забрали.
    pub const fn is_choosing(&self) -> bool {
        self.is_picked || self.drawn.is_some()
    }

    /// Искать нечем или кадр не разглядеть: ждать ответа незачем.
    pub const fn give_up(&mut self) {
        self.is_picked = false;
        self.drawn = None;
    }
}

/// Как идёт вырезание одной маски.
#[derive(Debug, Clone, PartialEq)]
pub enum CutoutView {
    /// Сразу после щелчка считать не велено: ждём кнопки.
    Waiting,
    /// Идёт экспорт: он досчитает маску сам, а окно продолжит после него.
    Paused,
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready,
    Failed(String),
}

/// Что окно знает о вырезании: обновляет его приложение раз в кадр.
#[derive(Debug, Clone, Default)]
pub struct CutoutsView {
    pub network: NetworkView,
    pub masks: HashMap<MaskId, CutoutView>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hand(x: f32) -> Pointing {
        Pointing {
            at: MaskVector::new(x, 0.0),
            side: ClueSide::Object,
        }
    }

    fn here(asked: Pointing, count: u8, likely: usize) -> ObjectsHere {
        let object = |reading| FoundObject {
            reading: Some(reading),
            outline: Vec::new(),
            filling: Vec::new(),
        };
        ObjectsHere {
            asked,
            found: (1..=count).map(object).collect(),
            likely,
        }
    }

    #[test]
    fn the_wheel_chooses_a_part_or_the_whole() {
        let mut search = ObjectSearch::default();
        assert_eq!(search.current(), None);
        search.hover(hand(1.0));
        search.answer(Some(here(hand(1.0), 3, 1)));
        let reading = |search: &ObjectSearch| search.current().unwrap().reading.unwrap();
        assert_eq!(reading(&search), 2);
        search.resize(1);
        search.resize(1);
        assert_eq!(reading(&search), 3);
        // Лишний щелчок колеса не копится.
        search.resize(-1);
        assert_eq!(reading(&search), 2);
        search.leave();
        assert_eq!((search.current(), search.hand()), (None, None));
    }

    #[test]
    fn a_click_waits_for_the_answer_about_its_own_point() {
        let mut search = ObjectSearch::default();
        search.hover(hand(1.0));
        search.answer(Some(here(hand(1.0), 1, 0)));
        search.pick(hand(2.0), ChoiceTurn::default());
        assert_eq!(search.take_picked(), None, "ответ ещё о прошлой точке");
        search.hover(hand(3.0));
        search.leave();
        search.answer(Some(here(hand(2.0), 0, 0)));
        assert_eq!(search.take_picked(), Some(PickedObject::Nothing));
        assert_eq!(search.take_picked(), None);
        let corner = |x| MaskVector::new(x, x);
        search.pick_box(corner(0.0), corner(9.0), ChoiceTurn::default());
        assert_eq!(
            search.take_picked(),
            Some(PickedObject::Box(corner(0.0), corner(9.0)))
        );
    }
}
