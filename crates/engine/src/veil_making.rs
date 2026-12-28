//! Накидки глазами приложения: что проходит перед поверхностью, закрывает и то, что на ней лежит.
use crate::model::ids::ClipId;
use media_engine::{
    timeline::VeilNeed,
    veils::{VeilMaker, VeilProgress},
};

/// Тот, кто готовит накидки открытого монтажа.
pub trait VeilMaking {
    /// Говорит, что нужно теперь; прежние просьбы забываются.
    fn want(&mut self, needs: Vec<VeilNeed>);
    /// `None`: клип о накидке не просил.
    fn progress(&self, clip: ClipId) -> Option<VeilProgress>;
    /// Сколько накидок уже готово: по этому числу видно, что картинку пора обновить.
    fn ready_count(&self) -> usize;
}

/// Настоящая работа: на видеокарте окна, в своём потоке.
pub struct GpuVeilMaking(VeilMaker);

impl GpuVeilMaking {
    /// `wake` будит окно, когда готова ещё одна.
    pub fn new(
        gpu: gpu::Gpu,
        shelf_limit: u64,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        VeilMaker::start(gpu, shelf_limit, wake).map(Self)
    }
}

impl VeilMaking for GpuVeilMaking {
    fn want(&mut self, needs: Vec<VeilNeed>) {
        self.0.want(needs);
    }

    fn progress(&self, clip: ClipId) -> Option<VeilProgress> {
        self.0.progress(clip.value())
    }

    fn ready_count(&self) -> usize {
        self.0.ready_count()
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
        pub wanted: Vec<VeilNeed>,
        /// Один ответ на все клипы, которые просят. `None` — работа только началась.
        pub progress: Option<VeilProgress>,
    }

    /// Копия указывает на ту же работу: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeVeilMaking(Arc<Mutex<FakeState>>);

    impl FakeVeilMaking {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }
    }

    impl VeilMaking for FakeVeilMaking {
        fn want(&mut self, needs: Vec<VeilNeed>) {
            self.state().wanted = needs;
        }

        fn progress(&self, clip: ClipId) -> Option<VeilProgress> {
            let state = self.state();
            let is_wanted = state.wanted.iter().any(|need| need.clip == clip.value());
            let progress = state.progress.clone();
            is_wanted.then(|| progress.unwrap_or(VeilProgress::Working(0.0)))
        }

        fn ready_count(&self) -> usize {
            usize::from(self.state().progress == Some(VeilProgress::Ready))
        }
    }
}
