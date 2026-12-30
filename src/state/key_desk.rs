//! Панель ключей: что в ней открыто, какие ключи выделены и что сейчас ведёт рука.
//!
//! Ключ называют клип, ручка и время, а не место в списке: после пересортировки адрес прежний.
use crate::model::{
    ids::ClipId,
    keyframe::{KeyframeParameter, TimeShift},
    time::Time,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyframeSelection {
    pub clip: ClipId,
    pub parameter: KeyframeParameter,
    pub at: Time,
}

/// Что показывает панель.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyView {
    /// Ряды ключей, по одному на ручку.
    #[default]
    Keys,
    /// График одной или нескольких ручек.
    Curves,
}

/// Что отложено на графике вверх.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CurveKind {
    #[default]
    Value,
    Speed,
}

/// Перетаскивание ключей: за какой взялись и на сколько они уже сдвинуты.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyframeDrag {
    /// Ключ под рукой, каким он был при нажатии: от него документ считает каждый кадр.
    pub grabbed: KeyframeSelection,
    /// Все ключи, которые едут, вместе с ним.
    pub keys: Vec<(KeyframeParameter, Time)>,
    /// Время таймлайна под указателем в момент нажатия.
    pub pressed_at: Time,
    pub shown: TimeShift,
    /// Значения ключей ручки, за которую взялись, какими они были при нажатии.
    pub values: Vec<(Time, f32)>,
    /// На сколько эти значения уже подняты.
    pub raised: f32,
}

impl KeyframeDrag {
    /// Тот ли это ключ, за который взялась рука.
    pub fn holds(&self, key: KeyframeSelection) -> bool {
        KeyframeSelection {
            at: self.shown.applied_to(self.grabbed.at),
            ..self.grabbed
        } == key
    }
}

#[derive(Debug, Clone, Default)]
pub struct KeyDesk {
    is_open: bool,
    pub view: KeyView,
    pub curve: CurveKind,
    /// Высота графика. `None` — обычная.
    pub curves_height: Option<f32>,
    /// Ручка, чей график правят. `None` — первая.
    pub active: Option<KeyframeParameter>,
    /// Ручки, чьи графики спрятаны.
    pub hidden: Vec<KeyframeParameter>,
    /// Все принадлежат одному клипу; последним стоит тот, который выбрали последним.
    selected: Vec<KeyframeSelection>,
    drag: Option<KeyframeDrag>,
    /// Шкала графика, пока рука что-то ведёт: иначе она ехала бы под рукой.
    pub held_scale: Option<(f64, f64)>,
}

impl KeyDesk {
    pub(super) fn toggle(&mut self) {
        self.is_open = !self.is_open;
    }

    pub const fn open(&mut self) {
        self.is_open = true;
    }

    pub const fn is_open(&self) -> bool {
        self.is_open
    }

    pub fn selected(&self) -> &[KeyframeSelection] {
        &self.selected
    }

    /// Ключ, выбранный последним.
    pub fn last_selected(&self) -> Option<KeyframeSelection> {
        self.selected.last().copied()
    }

    pub fn is_selected(&self, key: KeyframeSelection) -> bool {
        self.selected.contains(&key)
    }

    pub(super) fn select(&mut self, key: KeyframeSelection) {
        self.selected = vec![key];
    }

    /// Выделяет ровно эти ключи.
    pub(super) fn select_all(&mut self, keys: Vec<KeyframeSelection>) {
        self.selected = keys;
    }

    /// Добавляет ключ к выделенным или убирает. Ключ другого клипа начинает выделение заново.
    pub(super) fn toggle_selected(&mut self, key: KeyframeSelection) {
        if self.selected.iter().any(|one| one.clip != key.clip) {
            self.selected.clear();
        }
        match self.selected.iter().position(|one| *one == key) {
            Some(index) => {
                self.selected.remove(index);
            }
            None => self.selected.push(key),
        }
    }

    pub(super) fn clear_selection(&mut self) {
        self.selected.clear();
    }

    /// Ключи и ручки были у клипа прежнего проекта. Раскрыта ли панель и что она показывает, решил человек.
    pub fn forget_project(&mut self) {
        *self = Self {
            is_open: self.is_open,
            view: self.view,
            curve: self.curve,
            curves_height: self.curves_height,
            ..Self::default()
        };
    }

    /// Берёт ключ в руку. Выделенный едет вместе с остальными выделенными, чужой — один.
    /// `false` — рука уже занята.
    pub(super) fn begin_drag(&mut self, grabbed: KeyframeSelection, pressed_at: Time) -> bool {
        if self.drag.is_some() {
            return false;
        }
        if !self.is_selected(grabbed) {
            self.select(grabbed);
        }
        let keys = self.selected.iter().map(|key| (key.parameter, key.at));
        self.drag = Some(KeyframeDrag {
            grabbed,
            keys: keys.collect(),
            pressed_at,
            shown: TimeShift::default(),
            values: Vec::new(),
            raised: 0.0,
        });
        true
    }

    pub const fn drag(&self) -> Option<&KeyframeDrag> {
        self.drag.as_ref()
    }

    /// Запоминает значения ключей под рукой: их поднимают от этих чисел.
    pub fn remember_values(&mut self, values: Vec<(Time, f32)>) {
        if let Some(drag) = &mut self.drag {
            drag.values = values;
        }
    }

    pub fn show_raised_by(&mut self, by: f32) {
        if let Some(drag) = &mut self.drag {
            drag.raised = by;
        }
    }

    /// Ключи под рукой показаны сдвинутыми: выделение идёт за ними.
    pub fn show_dragged_by(&mut self, shift: TimeShift) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.shown = shift;
        let clip = drag.grabbed.clip;
        let moved = drag.keys.iter().map(|(parameter, at)| KeyframeSelection {
            clip,
            parameter: *parameter,
            at: shift.applied_to(*at),
        });
        self.selected = moved.collect();
    }

    /// Рука отпустила ключи: они остаются там, где показаны.
    pub fn end_drag(&mut self) {
        self.held_scale = None;
        self.drag = None;
    }

    /// Жест закрыт извне: документ вернул ключи на прежние места, и выделение возвращается к ним.
    pub fn cancel_drag(&mut self) {
        self.show_dragged_by(TimeShift::default());
        self.end_drag();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::keyframe::StyleParameter;

    fn key(clip: u64, at: i64) -> KeyframeSelection {
        KeyframeSelection {
            clip: ClipId::from_value(clip),
            parameter: StyleParameter::Opacity.into(),
            at: Time::from_ticks(at),
        }
    }

    #[test]
    fn a_selected_key_takes_the_others_along() {
        let mut desk = KeyDesk::default();
        desk.select(key(1, 10));
        desk.toggle_selected(key(1, 20));
        assert!(desk.begin_drag(key(1, 10), Time::ZERO));
        assert!(!desk.begin_drag(key(1, 20), Time::ZERO), "рука уже занята");
        desk.show_dragged_by(TimeShift::between(Time::ZERO, Time::from_ticks(5)));
        assert_eq!(desk.selected(), [key(1, 15), key(1, 25)]);
        assert!(desk.drag().unwrap().holds(key(1, 15)));
        desk.cancel_drag();
        assert_eq!(desk.selected(), [key(1, 10), key(1, 20)]);

        // Невыделенный ключ едет один.
        assert!(desk.begin_drag(key(1, 30), Time::ZERO));
        assert_eq!(desk.selected(), [key(1, 30)]);
    }

    #[test]
    fn keys_of_two_clips_are_never_selected_together() {
        let mut desk = KeyDesk::default();
        desk.select(key(1, 10));
        desk.toggle_selected(key(2, 10));
        assert_eq!(desk.selected(), [key(2, 10)]);
        desk.toggle_selected(key(2, 10));
        assert!(desk.selected().is_empty());
    }
}
