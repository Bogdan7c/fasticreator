//! Поверхности под рукой глазами приложения: какой кадр разглядеть и что лежит под точкой.
use media_engine::{
    Neural,
    facets::{FacetOrder, FacetScout, FacetView},
};

/// Тот, кто ищет поверхности. Точка — в долях ширины картинки от её середины.
pub trait SurfaceFinding {
    /// Разглядеть кадр. `None` — больше не нужно.
    fn look(&mut self, order: Option<FacetOrder>);
    fn point(&mut self, at: [f64; 2]);
    fn view(&self) -> FacetView;
}

/// Настоящий поиск: на видеокарте окна, в своём потоке.
pub struct GpuSurfaceFinding(FacetScout);

impl GpuSurfaceFinding {
    /// `wake` будит окно, когда ответ готов.
    pub fn new(
        gpu: gpu::Gpu,
        neural: Neural,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        FacetScout::start(gpu, neural, wake).map(Self)
    }
}

impl SurfaceFinding for GpuSurfaceFinding {
    fn look(&mut self, order: Option<FacetOrder>) {
        self.0.look(order);
    }

    fn point(&mut self, at: [f64; 2]) {
        self.0.point(at);
    }

    fn view(&self) -> FacetView {
        self.0.view()
    }
}

/// Поиск для проверок окна: ответы задаёт тест.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use media_engine::facets::{Facet, Facets, Study};
    use std::sync::{Arc, Mutex, MutexGuard};

    #[derive(Default)]
    pub struct FakeState {
        pub order: Option<FacetOrder>,
        pub(crate) point: Option<[f64; 2]>,
        /// Что ответить о любой точке, когда кадр разглядят.
        pub(crate) found: Facets,
        /// Кадр ещё разглядывают.
        pub is_slow: bool,
    }

    /// Копия указывает на тот же поиск: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeSurfaceFinding(Arc<Mutex<FakeState>>);

    impl FakeSurfaceFinding {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }

        pub fn will_find(&self, corners: &[projection::Quad], likely: usize) {
            let found = corners.iter().map(|corners| Facet {
                corners: *corners,
                fit: 1.0,
            });
            self.state().found = Facets {
                found: found.collect(),
                likely,
            };
        }

        /// То же для того, кто спрашивает не из-под руки. `None` — кадр ещё смотрят.
        pub fn facets_now(&self) -> Option<Facets> {
            let state = self.state();
            (!state.is_slow).then(|| state.found.clone())
        }
    }

    impl SurfaceFinding for FakeSurfaceFinding {
        fn look(&mut self, order: Option<FacetOrder>) {
            let mut state = self.state();
            if state.order != order {
                state.order = order;
                state.point = None;
            }
        }

        fn point(&mut self, at: [f64; 2]) {
            self.state().point = Some(at);
        }

        fn view(&self) -> FacetView {
            let state = self.state();
            if state.order.is_none() {
                return FacetView::default();
            }
            if state.is_slow {
                let study = Study::Looking { share: 0.4 };
                return FacetView { study, under: None };
            }
            FacetView {
                study: Study::Ready,
                under: state.point.map(|at| (at, state.found.clone())),
            }
        }
    }
}
