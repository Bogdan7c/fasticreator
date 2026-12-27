//! Что показывает проигрыватель: монтаж и другие виды того же кадра.
use crate::timeline::Timeline;
use std::sync::Arc;
use trace::PlanTrace;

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

/// Монтаж вместе с тем, откуда он взялся: номер плана и причины, по которым его собрали. По ним в журнале от
/// опоздавшего кадра видно и версию документа, и операцию человека.
#[derive(Clone, Debug)]
pub struct PlannedProgramme {
    pub programme: Programme,
    pub trace: PlanTrace,
}

impl Programme {
    /// Называет план и его причины. Кто их не назвал, у того они неизвестны, а номер проигрыватель выдаёт сам.
    #[must_use]
    pub const fn planned(self, trace: PlanTrace) -> PlannedProgramme {
        PlannedProgramme {
            programme: self,
            trace,
        }
    }
}

impl From<Programme> for PlannedProgramme {
    fn from(programme: Programme) -> Self {
        programme.planned(PlanTrace::fresh())
    }
}

impl From<Arc<Timeline>> for PlannedProgramme {
    fn from(timeline: Arc<Timeline>) -> Self {
        Programme::from(timeline).into()
    }
}

impl From<Arc<Timeline>> for Programme {
    fn from(timeline: Arc<Timeline>) -> Self {
        Self {
            timeline,
            views: Vec::new(),
        }
    }
}
