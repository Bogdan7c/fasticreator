//! Слежение за предметом глазами приложения: кто ищет и как идёт поиск.
use crate::model::{
    mask::MaskVector,
    project::TrackPlace,
    tracking::{Corners, MotionPath, Outline, PathPoint, Pose, Trust},
};
use media_engine::{
    Neural,
    time::MediaRange,
    tracking::{self as engine, Recognition, TrackOrder, Tracker, TrackingProgress},
};
use std::path::PathBuf;

use super::timeline::{to_media_time, to_project_time};

/// Тот, кто ищет предметы в файлах. Номер заказа выбирает заказчик.
pub trait ObjectTracking {
    fn order(&mut self, number: u64, order: TrackOrder);
    fn forget(&mut self, number: u64);
    /// `None`: такого заказа нет.
    fn progress(&self, number: u64) -> Option<TrackingProgress>;
}

/// Настоящий поиск: на видеокарте окна, в своём потоке.
pub struct GpuObjectTracking(Tracker);

impl GpuObjectTracking {
    pub fn new(gpu: gpu::Gpu, neural: Neural) -> std::io::Result<Self> {
        // Кадров в секунду трекер смотрит десятки, и будить окно каждым незачем: оно
        // заглядывает само, пока поиск идёт.
        Tracker::start(gpu, neural, || {}).map(Self)
    }
}

impl ObjectTracking for GpuObjectTracking {
    fn order(&mut self, number: u64, order: TrackOrder) {
        self.0.order(number, order);
    }

    fn forget(&mut self, number: u64) {
        self.0.forget(number);
    }

    fn progress(&self, number: u64) -> Option<TrackingProgress> {
        self.0.progress(number)
    }
}

/// Заказ движку на то, что обвели в окне. Без `recognition` предмет ищет один обычный трекер.
pub fn order_for(
    place: &TrackPlace,
    file: PathBuf,
    profile: Option<color::Profile>,
    recognition: Option<Recognition>,
) -> TrackOrder {
    let outline = &place.outline;
    let pair = |vector: MaskVector| [f64::from(vector.x), f64::from(vector.y)];
    TrackOrder {
        file,
        profile,
        at: to_media_time(place.drawn_at),
        outline: engine::Outline {
            center: pair(outline.center),
            size: pair(outline.size),
            rotation_degrees: f64::from(outline.rotation),
        },
        span: MediaRange::new(
            to_media_time(place.span.start()),
            to_media_time(place.span.end()),
        ),
        recognition,
    }
}

/// Путь рамки `outline` для документа. `None` — кадров ещё нет.
pub fn path_of(progress: &TrackingProgress, outline: &Outline) -> Option<MotionPath> {
    let points = progress.sightings.iter().map(|sighting| {
        let pose = Pose {
            place: MaskVector::new(sighting.center[0] as f32, sighting.center[1] as f32),
            scale: sighting.scale as f32,
            rotation: sighting.rotation_degrees as f32,
        };
        // Предмет, повёрнутый ребром, может дать сложенные в линию углы: наклона там нет.
        let surface = Corners::from(sighting.surface).sound();
        PathPoint {
            from: to_project_time(sighting.from),
            pose,
            surface: surface.unwrap_or_else(|| outline.corners_at(&pose)),
            is_surface_sure: sighting.is_surface_sure && surface.is_some(),
            trust: match sighting.trust {
                engine::Trust::Sure => Trust::Sure,
                engine::Trust::Doubtful => Trust::Doubtful,
                engine::Trust::Hidden => Trust::Hidden,
            },
        }
    });
    MotionPath::new(points.collect())
}

/// Поиск для проверок окна: ничего не считает, а ход работы задаёт тест.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use std::{
        collections::BTreeMap,
        sync::{Arc, Mutex, MutexGuard},
    };

    #[derive(Default)]
    pub struct FakeState {
        pub orders: BTreeMap<u64, TrackOrder>,
        pub progress: BTreeMap<u64, TrackingProgress>,
    }

    /// Копия указывает на тот же поиск: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeObjectTracking(Arc<Mutex<FakeState>>);

    impl FakeObjectTracking {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }
    }

    impl ObjectTracking for FakeObjectTracking {
        fn order(&mut self, number: u64, order: TrackOrder) {
            let waiting = TrackingProgress {
                sightings: Vec::new(),
                share: 0.0,
                outcome: None,
            };
            let mut state = self.state();
            state.orders.insert(number, order);
            state.progress.insert(number, waiting);
        }

        fn forget(&mut self, number: u64) {
            let mut state = self.state();
            state.orders.remove(&number);
            state.progress.remove(&number);
        }

        fn progress(&self, number: u64) -> Option<TrackingProgress> {
            self.state().progress.get(&number).cloned()
        }
    }
}
