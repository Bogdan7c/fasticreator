//! Слежение за предметом глазами приложения: кто ищет и как идёт поиск.
use crate::model::{
    ids::MediaId,
    mask::MaskVector,
    project::TrackPlace,
    time::{Time, TimeSpan},
    tracking::{Corners, MotionPath, Outline, PathPoint, Pose, Trust},
};
use media_engine::{
    Neural,
    time::MediaRange,
    tracking::{self as engine, Recognition, Sighting, TrackOrder, Tracker, TrackingProgress},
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

/// Что обвели в файле и какую его часть смотреть. От монтажа это не зависит: клип могли подвинуть, а предмет в файле всё там же.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sought {
    pub source: MediaId,
    /// Кадр файла, на котором обвели.
    pub drawn_at: Time,
    pub outline: Outline,
    pub span: TimeSpan,
}

impl From<&TrackPlace> for Sought {
    fn from(place: &TrackPlace) -> Self {
        let &TrackPlace {
            clip: _,
            source,
            drawn_at,
            outline,
            span,
        } = place;
        Self {
            source,
            drawn_at,
            outline,
            span,
        }
    }
}

/// Заказ движку. Без `recognition` предмет ищет один обычный трекер.
pub fn order_for(
    place: &Sought,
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
    let points = progress.sightings.iter();
    let points = points.map(|sighting| point_of(sighting, outline));
    MotionPath::new(points.collect())
}

/// Рамка `outline` на одном кадре — словами документа.
pub fn point_of(sighting: &Sighting, outline: &Outline) -> PathPoint {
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
        /// Отвечает сам и сразу. `None` — ход поиска задаёт проверка.
        pub answers: Option<fn(&TrackOrder) -> Vec<Sighting>>,
        /// Сколько поисков начала служба.
        begun: u64,
    }

    /// Копия указывает на тот же поиск: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeObjectTracking(Arc<Mutex<FakeState>>);

    impl FakeObjectTracking {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }

        /// Служба берётся за поиск. Номера у неё свои, чтобы не встретиться с теми, что выбирает окно.
        pub fn begin(&self, order: TrackOrder) -> u64 {
            const FIRST: u64 = 1_000;
            let mut state = self.state();
            let number = FIRST + state.begun;
            state.begun += 1;
            let found = state.answers.map(|answers| answers(&order));
            let progress = TrackingProgress {
                share: if found.is_some() { 1.0 } else { 0.0 },
                outcome: found.as_ref().map(|_| Ok(())),
                sightings: found.unwrap_or_default(),
            };
            state.orders.insert(number, order);
            state.progress.insert(number, progress);
            number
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
