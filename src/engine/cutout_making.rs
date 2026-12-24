//! Маски вырезанных предметов глазами приложения: какие нужны и сколько уже готово.
use media_engine::{
    Neural,
    cutouts::{CutoutMaker, CutoutProgress, MakingOrder},
    timeline::{Cutout, CutoutNeed},
};

/// Тот, кто вырезает предметы открытого монтажа.
pub(crate) trait CutoutMaking {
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
}

/// Настоящая работа: на видеокарте окна, в своём потоке.
pub(crate) struct GpuCutoutMaking(CutoutMaker);

impl GpuCutoutMaking {
    /// `wake` будит окно, когда готовых кадров прибавилось.
    pub(crate) fn new(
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
}

/// Работа для проверок окна: ничего не считает, а ход задаёт тест.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::{Arc, Mutex, MutexGuard};

    #[derive(Default)]
    pub(crate) struct FakeState {
        pub(crate) wanted: Vec<CutoutNeed>,
        pub(crate) order: MakingOrder,
        pub(crate) is_held: bool,
        pub(crate) retried: usize,
        /// Один ответ на все маски, которые просят. `None` — работа только началась.
        pub(crate) progress: Option<CutoutProgress>,
        pub(crate) edition: u64,
    }

    /// Копия указывает на ту же работу: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub(crate) struct FakeCutoutMaking(Arc<Mutex<FakeState>>);

    impl FakeCutoutMaking {
        pub(crate) fn state(&self) -> MutexGuard<'_, FakeState> {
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
    }
}
