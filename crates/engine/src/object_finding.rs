//! Предметы под мышью глазами приложения: какой кадр разглядеть и что на нём показали.
use media_engine::{
    Neural,
    cutouts::{Hint, ObjectScout, ObjectView, SceneOrder},
};

pub trait ObjectFinding {
    /// Разглядеть кадр. `None` — больше не нужно.
    fn look(&mut self, order: Option<SceneOrder>);
    fn ask(&mut self, hint: Hint);
    fn view(&self) -> ObjectView;
}

/// Настоящий поиск: на видеокарте окна, в своём потоке.
pub struct GpuObjectFinding(ObjectScout);

impl GpuObjectFinding {
    /// `wake` будит окно, когда ответ готов.
    pub fn new(
        gpu: gpu::Gpu,
        neural: Neural,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        ObjectScout::start(gpu, neural, wake).map(Self)
    }
}

impl ObjectFinding for GpuObjectFinding {
    fn look(&mut self, order: Option<SceneOrder>) {
        self.0.look(order);
    }

    fn ask(&mut self, hint: Hint) {
        self.0.ask(hint);
    }

    fn view(&self) -> ObjectView {
        self.0.view()
    }
}

/// Поиск для проверок окна: ответы задаёт тест.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use media_engine::{
        cutouts::{Answer, Candidate, Reading, Silhouette},
        facets::Study,
    };
    use std::sync::{Arc, Mutex, MutexGuard};

    #[derive(Default)]
    pub struct FakeState {
        pub order: Option<SceneOrder>,
        pub(crate) hint: Option<Hint>,
        /// Что ответить на любой вопрос, когда кадр разглядят, и номер вероятного.
        pub(crate) found: Vec<Candidate>,
        pub(crate) likely: usize,
        /// Кадр ещё разглядывают.
        pub is_slow: bool,
    }

    /// Копия указывает на тот же поиск: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeObjectFinding(Arc<Mutex<FakeState>>);

    impl FakeObjectFinding {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }

        /// Под любой точкой — квадраты вокруг середины кадра со сторонами в этих долях.
        pub fn will_find(&self, sides: &[f64], likely: usize) {
            let found = sides.iter().zip(1..).map(|(side, reading)| Candidate {
                silhouette: square(*side),
                reading: Reading::from_number(reading),
            });
            let mut state = self.state();
            state.found = found.collect();
            state.likely = likely;
        }

        /// То же для того, кто спрашивает не из-под руки. `None` — кадр ещё смотрят.
        pub fn answer_now(&self, hint: Hint) -> Option<Answer> {
            let state = self.state();
            (!state.is_slow).then(|| state.answer(hint))
        }
    }

    impl FakeState {
        /// На ясный вопрос сеть отвечает одним предметом, и прочтения у него нет.
        fn answer(&self, hint: Hint) -> Answer {
            let mut found = self.found.clone();
            let mut likely = self.likely;
            if !hint.is_vague() && !found.is_empty() {
                found = vec![found.swap_remove(likely)];
                found[0].reading = None;
                likely = 0;
            }
            Answer {
                hint,
                found,
                likely,
            }
        }
    }

    fn square(size: f64) -> Silhouette {
        const SIDE: u32 = 64;
        let is_near = |cell: u32| {
            let at = (f64::from(cell) + 0.5) / f64::from(SIDE);
            (at - 0.5).abs() < size / 2.0
        };
        Silhouette::from_cells(SIDE, |column, row| is_near(column) && is_near(row))
    }

    impl ObjectFinding for FakeObjectFinding {
        fn look(&mut self, order: Option<SceneOrder>) {
            let mut state = self.state();
            if state.order != order {
                state.order = order;
                state.hint = None;
            }
        }

        fn ask(&mut self, hint: Hint) {
            self.state().hint = Some(hint);
        }

        fn view(&self) -> ObjectView {
            let state = self.state();
            if state.order.is_none() {
                return ObjectView::default();
            }
            if state.is_slow {
                let study = Study::Looking { share: 0.4 };
                return ObjectView { study, under: None };
            }
            ObjectView {
                study: Study::Ready,
                under: state.hint.map(|hint| state.answer(hint)),
            }
        }
    }
}
