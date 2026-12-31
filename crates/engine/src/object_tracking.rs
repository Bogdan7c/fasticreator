//! Слежение за предметом между документом и движком: что обвели и что по этой рамке нашли.
use crate::model::{
    ids::MediaId,
    mask::MaskVector,
    project::{TrackPlace, TrackRepair},
    time::{Time, TimeSpan},
    tracking::{Corners, Outline, PathPoint, Pose, Trust},
};
use media_engine::{
    time::MediaRange,
    tracking::{self as engine, Recognition, Sighting, TrackOrder},
};
use std::path::PathBuf;

use super::timeline::{to_media_time, to_project_time};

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

impl From<&TrackRepair> for Sought {
    fn from(repair: &TrackRepair) -> Self {
        Self {
            source: repair.source,
            drawn_at: repair.drawn_at,
            outline: repair.outline,
            span: repair.span,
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

/// Трекер для проверок: ничего не считает, а ход поиска задаёт тест.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use media_engine::error::Result;
    use std::{
        collections::BTreeMap,
        sync::{Arc, Mutex, MutexGuard},
    };

    /// Как идёт один поиск.
    #[derive(Clone, Debug, PartialEq)]
    pub struct TrackingProgress {
        /// Всё, что найдено к этому времени, по порядку времени файла.
        pub sightings: Vec<Sighting>,
        /// Готовая доля, от нуля до единицы.
        pub share: f32,
        /// `None` — ещё ищет.
        pub outcome: Option<Result<()>>,
    }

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

        /// Служба берётся за поиск.
        pub fn begin(&self, order: TrackOrder) -> u64 {
            let mut state = self.state();
            let number = state.begun;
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
}
