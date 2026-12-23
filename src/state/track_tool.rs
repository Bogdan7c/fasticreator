//! Инструмент слежения: рамка, которую рисуют на кадре, идущие поиски и предмет, чей путь видно.
//!
//! В документ отсюда не попадает ничего: предмет появляется там, когда поиск закончен.
use crate::model::{
    ids::{ClipId, ObjectId},
    mask::MaskVector,
    project::{DrawnBox, TrackFor},
    tracking::{MotionPath, Outline},
};

/// Идущий поиск глазами панелей.
#[derive(Debug, Clone, PartialEq)]
pub struct Search {
    /// По этому номеру поиск отменяют.
    pub number: u64,
    pub subject: TrackFor,
    /// Клип, на котором обвели предмет.
    pub clip: ClipId,
    pub name: String,
    pub outline: Outline,
    /// Готовая доля, от нуля до единицы.
    pub share: f32,
    /// Что уже найдено. `None` — ещё ни одного кадра.
    pub path: Option<MotionPath>,
}

#[derive(Debug, Clone, Default)]
pub struct TrackTool {
    /// Для чего сейчас рисуют рамку.
    subject: Option<TrackFor>,
    /// Угол, с которого её начали, в пикселях проекта от середины кадра.
    corner: Option<MaskVector>,
    /// Готовая рамка, которую ещё не забрало приложение.
    drawn: Option<(TrackFor, DrawnBox)>,
    /// Предмет, чьи рамка и путь видны на кадре.
    open: Option<ObjectId>,
    pub searches: Vec<Search>,
}

impl TrackTool {
    pub const fn subject(&self) -> Option<TrackFor> {
        self.subject
    }

    pub const fn is_drawing(&self) -> bool {
        self.subject.is_some()
    }

    pub const fn draw(&mut self, subject: TrackFor) {
        self.subject = Some(subject);
        self.corner = None;
    }

    /// Убирает инструмент с кадра. Идущие поиски продолжаются.
    pub const fn close(&mut self) {
        self.subject = None;
        self.corner = None;
    }

    pub const fn corner(&self) -> Option<MaskVector> {
        self.corner
    }

    pub const fn press(&mut self, corner: MaskVector) {
        self.corner = Some(corner);
    }

    /// Рамку отпустили слишком маленькой: это был щелчок, рисуют заново.
    pub const fn drop_corner(&mut self) {
        self.corner = None;
    }

    /// Рамка готова: дальше ищет приложение.
    pub fn finish(&mut self, drawn: DrawnBox) {
        self.drawn = self.subject.map(|subject| (subject, drawn));
        self.close();
    }

    pub fn take_drawn(&mut self) -> Option<(TrackFor, DrawnBox)> {
        self.drawn.take()
    }

    pub const fn open_object(&self) -> Option<ObjectId> {
        self.open
    }

    pub const fn open(&mut self, object: ObjectId) {
        self.open = Some(object);
    }

    pub const fn close_object(&mut self) {
        self.open = None;
    }

    /// Поиски на клипе `clip` или для него.
    pub fn searches_on(&self, clip: ClipId) -> impl Iterator<Item = &Search> {
        let concerns = move |it: &&Search| it.clip == clip || it.subject.clip() == clip;
        self.searches.iter().filter(concerns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_box_is_given_once() {
        let mut tool = TrackTool::default();
        let clip = ClipId::from_value(1);
        let drawn = DrawnBox {
            center: MaskVector::ZERO,
            size: MaskVector::new(10.0, 10.0),
        };
        tool.finish(drawn);
        assert_eq!(tool.take_drawn(), None, "никто не просил рисовать");
        tool.draw(TrackFor::Clip(clip));
        tool.press(MaskVector::ZERO);
        tool.finish(drawn);
        assert!(!tool.is_drawing() && tool.corner().is_none());
        assert_eq!(tool.take_drawn(), Some((TrackFor::Clip(clip), drawn)));
        assert_eq!(tool.take_drawn(), None);
    }
}
