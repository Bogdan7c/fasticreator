//! Лица в кадре глазами приложения.
use media_engine::{
    Neural,
    faces::{FaceOrder, FaceScout, FaceView},
};

pub trait FaceFinding {
    /// Посмотреть кадр. `None` — больше не нужно.
    fn look(&mut self, order: Option<FaceOrder>);
    fn view(&self) -> FaceView;
}

/// Настоящий поиск: на видеокарте окна, в своём потоке.
pub struct GpuFaceFinding(FaceScout);

impl GpuFaceFinding {
    /// `wake` будит окно, когда ответ готов.
    pub fn new(
        gpu: gpu::Gpu,
        neural: Neural,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        FaceScout::start(gpu, neural, wake).map(Self)
    }
}

impl FaceFinding for GpuFaceFinding {
    fn look(&mut self, order: Option<FaceOrder>) {
        self.0.look(order);
    }

    fn view(&self) -> FaceView {
        self.0.view()
    }
}

/// Поиск для проверок окна: ответы задаёт тест.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use media_engine::{faces::Face, facets::Study};
    use std::sync::{Arc, Mutex, MutexGuard};

    #[derive(Default)]
    pub struct FakeState {
        pub order: Option<FaceOrder>,
        pub(crate) faces: Vec<Face>,
        /// Кадр ещё смотрят.
        pub is_slow: bool,
    }

    /// Копия указывает на тот же поиск: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeFaceFinding(Arc<Mutex<FakeState>>);

    impl FakeFaceFinding {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }

        /// На любом кадре — лица с такими углами и размерами в долях сторон картинки.
        pub fn will_find(&self, faces: &[([f32; 2], [f32; 2])]) {
            let faces = faces.iter().map(|(corner, size)| Face {
                corner: *corner,
                size: *size,
                marks: [*corner; 5],
                sure: 0.9,
            });
            self.state().faces = faces.collect();
        }

        /// То же для того, кто спрашивает не из-под руки. `None` — кадр ещё смотрят.
        pub fn faces_now(&self) -> Option<Vec<Face>> {
            let state = self.state();
            (!state.is_slow).then(|| state.faces.clone())
        }
    }

    impl FaceFinding for FakeFaceFinding {
        fn look(&mut self, order: Option<FaceOrder>) {
            self.state().order = order;
        }

        fn view(&self) -> FaceView {
            let state = self.state();
            if state.order.is_none() {
                return FaceView::default();
            }
            if state.is_slow {
                return FaceView {
                    study: Study::Looking { share: 0.0 },
                    faces: Vec::new(),
                };
            }
            FaceView {
                study: Study::Ready,
                faces: state.faces.clone(),
            }
        }
    }
}
