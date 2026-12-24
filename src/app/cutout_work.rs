//! Что из вырезанного считать, когда и в каком порядке.
use crate::engine::cutout_making::CutoutMaking;
use media_engine::{
    cutouts::{CutoutProgress, MakingOrder, SeenShape},
    time::MediaTime,
    timeline::{Cutout, CutoutNeed, Takes},
};
use std::sync::Arc;

pub(super) struct CutoutWork {
    making: Box<dyn CutoutMaking>,
    /// Предметы монтажа в порядке таймлайна.
    needs: Vec<CutoutNeed>,
    /// `None` — сейчас считать нельзя.
    order: Option<MakingOrder>,
    /// Маска, с которой человек работал последней: она считается раньше остальных.
    first: Option<Arc<Cutout>>,
}

impl CutoutWork {
    pub(super) fn new(making: Box<dyn CutoutMaking>) -> Self {
        Self {
            making,
            needs: Vec::new(),
            order: None,
            first: None,
        }
    }

    /// Что вырезано в монтаже теперь.
    pub(super) fn need(&mut self, needs: Vec<CutoutNeed>) {
        self.needs = needs;
        self.ask();
    }

    /// В каком порядке считать. `None` — не сейчас: плёнки отпускают, потому что писать в них может только кто-то
    /// один, а экспорт досчитывает своё сам.
    pub(super) fn allow(&mut self, order: Option<MakingOrder>) {
        if self.order != order {
            self.order = order;
            self.ask();
        }
    }

    pub(super) fn put_first(&mut self, cutout: Arc<Cutout>) {
        if self.first.as_ref() != Some(&cutout) {
            self.first = Some(cutout);
            self.ask();
        }
    }

    /// Уступает видеокарту просмотру.
    pub(super) fn hold(&mut self, is_held: bool) {
        self.making.hold(is_held);
    }

    pub(super) fn retry(&mut self, takes: &Takes) {
        for cutout in takes.all() {
            self.making.retry(cutout);
        }
    }

    /// Как идёт маска целиком, со всеми её правками. `None` — о ней не просили.
    pub(super) fn progress(&self, takes: &Takes) -> Option<CutoutProgress> {
        let mut shares = Vec::new();
        let known = takes.all().iter();
        // Правка за краем клипа не нужна, и о ней не просят.
        for progress in known.filter_map(|cutout| self.making.progress(cutout)) {
            shares.push(match progress {
                CutoutProgress::Failed(_) => return Some(progress),
                CutoutProgress::Working(share) => Some(share),
                CutoutProgress::Ready => None,
            });
        }
        if shares.is_empty() {
            return None;
        }
        if shares.iter().all(Option::is_none) {
            return Some(CutoutProgress::Ready);
        }
        let sum: f32 = shares.iter().map(|share| share.unwrap_or(1.0)).sum();
        Some(CutoutProgress::Working(sum / shares.len() as f32))
    }

    /// Форма, с которой начинается правка. `None` — кадр ещё не посчитан.
    pub(super) fn shape_at(&self, takes: &Takes, moment: MediaTime) -> Option<SeenShape> {
        self.making.shape_at(takes, moment)
    }

    /// То, что от предмета видно на экране.
    pub(super) fn edge_at(&self, takes: &Takes, moment: MediaTime) -> Option<SeenShape> {
        self.making.edge_at(takes, moment)
    }

    /// Виден ли на этом кадре уже последний показ, а не тот, что был до правки.
    pub(super) fn is_up_to_date(&self, takes: &Takes, moment: MediaTime) -> bool {
        let main = takes.main_at(moment);
        main.is_some_and(|take| self.making.has_frame(take, moment))
    }

    pub(super) fn edition(&self) -> u64 {
        self.making.edition()
    }

    fn ask(&mut self) {
        let mut needs = if self.order.is_some() {
            self.needs.clone()
        } else {
            Vec::new()
        };
        // Сортировка устойчивая: остальные остаются в порядке таймлайна.
        needs.sort_by_key(|need| Some(&need.cutout) != self.first.as_ref());
        self.making.want(needs, self.order.unwrap_or_default());
    }
}
