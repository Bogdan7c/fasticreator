//! О чём просят рисовальщика кадров: сам кадр, путь его цвета или его приборы. Дорога до картинки у них одна.
use super::{
    frames::{FrameCraft, FrameOrder},
    measures::{colour, scopes},
    studio::Craft,
    workshop::Kit,
};
use kernel::Supply;
use protocol::{Refusal, Value};
use std::sync::atomic::AtomicBool;

pub(super) enum PictureWork {
    Frame(Box<FrameOrder>),
    ColourPath(Box<colour::Question>),
    Scopes(Box<scopes::Question>),
}

/// Что вышло. Просивший знает, чего ждал.
pub(super) enum PictureMade {
    Lent(Supply),
    Told(Value),
}

impl Craft for FrameCraft {
    type Order = PictureWork;
    type Made = PictureMade;

    fn make(
        &mut self,
        order: PictureWork,
        kit: Kit,
        stop: &AtomicBool,
    ) -> Result<PictureMade, Refusal> {
        match order {
            PictureWork::Frame(order) => self.hand(*order, &kit, stop).map(PictureMade::Lent),
            PictureWork::ColourPath(question) => {
                question.answer(self, &kit, stop).map(PictureMade::Told)
            }
            PictureWork::Scopes(question) => {
                question.answer(self, &kit, stop).map(PictureMade::Told)
            }
        }
    }

    fn rest(&mut self) {
        self.put_away();
    }
}
