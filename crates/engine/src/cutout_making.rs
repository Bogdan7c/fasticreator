//! Маски вырезанных предметов глазами приложения: какие нужны и сколько уже готово.
use media_engine::{
    Neural,
    cutouts::{self, CutoutMaker, CutoutProgress, MakingOrder, SeenShape},
    time::MediaTime,
    timeline::{Cutout, CutoutNeed, Takes},
};

/// Тот, кто вырезает предметы открытого монтажа.
pub trait CutoutMaking {
    /// Говорит, что нужно теперь; прежние просьбы забываются, а готовые кадры остаются на диске.
    fn want(&mut self, needs: Vec<CutoutNeed>, order: MakingOrder);
    /// Откладывает работу и возвращается к ней с того же места.
    fn hold(&mut self, is_held: bool);
    /// Забывает неудачу, чтобы попробовать ещё раз.
    fn retry(&mut self, cutout: &Cutout);
    /// `None`: такую маску не просили.
    fn progress(&self, cutout: &Cutout) -> Option<CutoutProgress>;
    /// Растёт, когда готовых кадров прибавилось: по нему видно, что картинку пора обновить.
    fn edition(&self) -> u64;
    /// Форма предмета на кадре файла: с неё начинается правка. `None` — кадр ещё не посчитан.
    fn shape_at(&self, takes: &Takes, moment: MediaTime) -> Option<SeenShape>;
    /// То, что от предмета видно на экране.
    fn edge_at(&self, takes: &Takes, moment: MediaTime) -> Option<SeenShape>;
    /// Готов ли этот кадр у одного показа до конца.
    fn has_frame(&self, take: &Cutout, moment: MediaTime) -> bool;
}

/// Настоящая работа: на видеокарте окна, в своём потоке.
pub struct GpuCutoutMaking(CutoutMaker);

impl GpuCutoutMaking {
    /// `wake` будит окно, когда готовых кадров прибавилось.
    pub fn new(
        gpu: gpu::Gpu,
        neural: Neural,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        CutoutMaker::start(gpu, neural, wake).map(Self)
    }
}

impl CutoutMaking for GpuCutoutMaking {
    fn want(&mut self, needs: Vec<CutoutNeed>, order: MakingOrder) {
        self.0.want(needs, order);
    }

    fn hold(&mut self, is_held: bool) {
        self.0.hold(is_held);
    }

    fn retry(&mut self, cutout: &Cutout) {
        self.0.retry(cutout);
    }

    fn progress(&self, cutout: &Cutout) -> Option<CutoutProgress> {
        self.0.progress(cutout)
    }

    fn edition(&self) -> u64 {
        self.0.edition()
    }

    fn shape_at(&self, takes: &Takes, moment: MediaTime) -> Option<SeenShape> {
        cutouts::shape_at(takes, moment)
    }

    fn edge_at(&self, takes: &Takes, moment: MediaTime) -> Option<SeenShape> {
        cutouts::edge_at(takes, moment)
    }

    fn has_frame(&self, take: &Cutout, moment: MediaTime) -> bool {
        cutouts::is_cut_out(take, moment)
    }
}

/// Работа для проверок окна: ничего не считает, а ход задаёт тест.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use std::sync::{Arc, Mutex, MutexGuard};

    #[derive(Default)]
    pub struct FakeState {
        pub wanted: Vec<CutoutNeed>,
        pub order: MakingOrder,
        pub is_held: bool,
        pub retried: usize,
        /// Один ответ на все маски, которые просят. `None` — работа только началась.
        pub progress: Option<CutoutProgress>,
        pub edition: u64,
        /// Единственный посчитанный кадр.
        pub seen: Option<SeenShape>,
        /// Готов ли он вместе с последней правкой.
        pub is_frame_ready: bool,
    }

    /// Копия указывает на ту же работу: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeCutoutMaking(Arc<Mutex<FakeState>>);

    impl FakeCutoutMaking {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }
    }

    impl CutoutMaking for FakeCutoutMaking {
        fn want(&mut self, needs: Vec<CutoutNeed>, order: MakingOrder) {
            let mut state = self.state();
            state.wanted = needs;
            state.order = order;
        }

        fn hold(&mut self, is_held: bool) {
            self.state().is_held = is_held;
        }

        fn retry(&mut self, _: &Cutout) {
            let mut state = self.state();
            state.retried += 1;
            state.progress = None;
        }

        fn progress(&self, cutout: &Cutout) -> Option<CutoutProgress> {
            let state = self.state();
            let is_wanted = state.wanted.iter().any(|need| *need.cutout == *cutout);
            let progress = state.progress.clone();
            is_wanted.then(|| progress.unwrap_or(CutoutProgress::Working(0.0)))
        }

        fn edition(&self) -> u64 {
            self.state().edition
        }

        fn shape_at(&self, _: &Takes, moment: MediaTime) -> Option<SeenShape> {
            let seen = self.state().seen.clone();
            seen.filter(|shape| shape.seen.contains(moment))
        }

        fn edge_at(&self, takes: &Takes, moment: MediaTime) -> Option<SeenShape> {
            self.shape_at(takes, moment)
        }

        fn has_frame(&self, _: &Cutout, _: MediaTime) -> bool {
            self.state().is_frame_ready
        }
    }
}
