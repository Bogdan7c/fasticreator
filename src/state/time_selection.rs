//! Выделенный отрезок времени: начало и конец ставятся порознь, в любом порядке.
//!
//! Это состояние интерфейса, а не документа: отрезок не попадает в файл и в историю правок.

use crate::model::time::{Time, TimeRange};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimeSelection {
    start: Option<Time>,
    end: Option<Time>,
    /// Точка, от которой отрезок тянут мышью.
    anchor: Option<Time>,
}

impl TimeSelection {
    /// Конец, оказавшийся не правее нового начала, теряет смысл и снимается.
    pub(super) fn set_start(&mut self, at: Time) {
        self.start = Some(at);
        self.end = self.end.filter(|end| *end > at);
    }

    pub(super) fn set_end(&mut self, at: Time) {
        self.end = Some(at);
        self.start = self.start.filter(|start| *start < at);
    }

    pub(super) fn set(&mut self, range: TimeRange) {
        self.start = Some(range.start());
        self.end = Some(range.end());
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn begin_drag(&mut self, at: Time) {
        self.clear();
        self.anchor = Some(at);
    }

    pub fn drag_to(&mut self, at: Time) {
        if let Some(anchor) = self.anchor {
            self.start = Some(anchor.min(at));
            self.end = Some(anchor.max(at));
        }
    }

    pub fn end_drag(&mut self) {
        self.anchor = None;
    }

    pub const fn is_dragging(&self) -> bool {
        self.anchor.is_some()
    }

    /// Поставлен хотя бы один край.
    pub const fn is_marked(&self) -> bool {
        self.start.is_some() || self.end.is_some()
    }

    /// Отрезок внутри монтажа длиной `content`. Непоставленный край — это край монтажа.
    pub fn within(&self, content: Time) -> Option<TimeRange> {
        if !self.is_marked() {
            return None;
        }
        let start = self.start.unwrap_or(Time::ZERO).max(Time::ZERO);
        let end = self.end.unwrap_or(content).min(content);
        TimeRange::new(start, end).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: f64) -> Time {
        Time::try_from_secs_f64(seconds).unwrap()
    }

    fn range(start: f64, end: f64) -> Option<TimeRange> {
        Some(TimeRange::new(at(start), at(end)).unwrap())
    }

    #[test]
    fn missing_edge_is_the_edge_of_the_montage() {
        let mut selection = TimeSelection::default();
        assert_eq!(selection.within(at(10.0)), None);
        selection.set_start(at(4.0));
        assert_eq!(selection.within(at(10.0)), range(4.0, 10.0));
        selection.set_end(at(6.0));
        assert_eq!(selection.within(at(10.0)), range(4.0, 6.0));
        // Новый конец левее начала: начало снимается.
        selection.set_end(at(3.0));
        assert_eq!(selection.within(at(10.0)), range(0.0, 3.0));
        // Монтаж стал короче отрезка.
        assert_eq!(selection.within(at(2.0)), range(0.0, 2.0));
        selection.set_start(at(5.0));
        assert_eq!(selection.within(at(2.0)), None);
    }

    #[test]
    fn dragging_works_in_both_directions() {
        let mut selection = TimeSelection::default();
        selection.begin_drag(at(5.0));
        assert_eq!(selection.within(at(10.0)), None);
        selection.drag_to(at(3.0));
        assert_eq!(selection.within(at(10.0)), range(3.0, 5.0));
        selection.drag_to(at(8.0));
        selection.end_drag();
        selection.drag_to(at(1.0));
        assert_eq!(selection.within(at(10.0)), range(5.0, 8.0));
    }
}
