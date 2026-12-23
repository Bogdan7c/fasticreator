//! Что показывает проигрыватель: монтаж и другие виды того же кадра.
use crate::timeline::Timeline;
use std::sync::Arc;

/// Имя вида. Что он значит, знает только тот, кто его заказал.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewTag(pub u8);

/// Когда вид нужен.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewPace {
    /// С каждым кадром.
    EveryFrame,
    /// Только на паузе: рядом с движущейся картинкой его никто не рассмотрит.
    WhenStill,
}

/// Тот же монтаж, показанный иначе: без одной правки, без эффектов, одна только маска. Клипы и
/// их номера те же, поэтому второй раз файлы не читаются.
#[derive(Clone, Debug)]
pub struct SideView {
    pub tag: ViewTag,
    pub timeline: Arc<Timeline>,
    pub pace: ViewPace,
}

/// Монтаж и виды, которые нужны рядом с каждым его кадром.
#[derive(Clone, Debug)]
pub struct Programme {
    pub timeline: Arc<Timeline>,
    pub views: Vec<SideView>,
}

impl From<Arc<Timeline>> for Programme {
    fn from(timeline: Arc<Timeline>) -> Self {
        Self {
            timeline,
            views: Vec::new(),
        }
    }
}
