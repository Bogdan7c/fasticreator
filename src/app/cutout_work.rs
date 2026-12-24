//! Что из вырезанного считать, когда и в каком порядке.
use crate::engine::cutout_making::CutoutMaking;
use media_engine::{
    cutouts::{CutoutProgress, MakingOrder},
    timeline::{Cutout, CutoutNeed},
};

pub(super) struct CutoutWork {
    making: Box<dyn CutoutMaking>,
    /// Предметы монтажа в порядке таймлайна.
    needs: Vec<CutoutNeed>,
    /// `None` — сейчас считать нельзя.
    order: Option<MakingOrder>,
    /// Маска, с которой человек работал последней: она считается раньше остальных.
    first: Option<Cutout>,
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

    pub(super) fn put_first(&mut self, cutout: Cutout) {
        if self.first.as_ref() != Some(&cutout) {
            self.first = Some(cutout);
            self.ask();
        }
    }

    /// Уступает видеокарту просмотру.
    pub(super) fn hold(&mut self, is_held: bool) {
        self.making.hold(is_held);
    }

    pub(super) fn retry(&mut self, cutout: &Cutout) {
        self.making.retry(cutout);
    }

    /// `None` — о маске не просили.
    pub(super) fn progress(&self, cutout: &Cutout) -> Option<CutoutProgress> {
        self.making.progress(cutout)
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
        needs.sort_by_key(|need| Some(&*need.cutout) != self.first.as_ref());
        self.making.want(needs, self.order.unwrap_or_default());
    }
}
