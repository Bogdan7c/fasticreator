//! Стабилизация по самой картинке: кадр не просто сдвигается, а гнётся по сетке.
//!
//! Работа поделена надвое. Долгая часть — посмотреть, куда от кадра к кадру уходит каждое место
//! картинки. Она зависит только от файла, поэтому делается один раз и хранится на диске. Быстрая —
//! придумать по этому плавный путь камеры. Её повторяют на каждое движение ползунка.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `watch` | Движение камеры и изгибы кадра: точки ищет видеокарта |
//! | `grid` | Сетка изгибов: одна и та же арифметика здесь и в шейдере |
//! | `path` | Плавный путь и приближение, при котором не видно краёв |
//! | `edges` | Те же края кусками на диске: их пишет отдельный процесс |
//! | `rim` | Края кадра, достроенные из соседних: их рисует видеокарта |
//! | `reach` | Насколько далеко этим краям можно верить |
//! | `record` | Замеры на диске |
//! | `studying` | Сама работа: замер, решение и всё сразу для экспорта |
mod edges;
mod grid;
#[cfg(test)]
mod hard_tests;
mod path;
mod reach;
mod record;
mod rim;
#[cfg(test)]
mod rim_tests;
mod studying;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod video_tests;
mod watch;

pub(crate) use edges::RimFrame;
#[cfg(test)]
pub(crate) use edges::edge_part;
pub use edges::{EdgePart, make_edges};
pub(crate) use grid::{COLUMNS, MOST_BEND, ROWS};
pub use path::{Hold, SteadyWish};
pub(crate) use rim::MARGIN as RIM_MARGIN;
pub use studying::{
    KnownPath, Measured, Records, SeenFilmed, SteadyShelf, SteadyWatch, Studied, solve_measured,
    steady_known, steady_now, watch_camera,
};

use crate::{
    time::{MediaRange, MediaTime},
    tracking::motion::Motion,
};
use color::Profile;
use grid::Bends;
use std::{
    hash::{DefaultHasher, Hash as _, Hasher as _},
    path::PathBuf,
    sync::Arc,
};

/// Какой отрезок какого файла смотреть.
#[derive(Clone, Debug, PartialEq)]
pub struct Filmed {
    pub source: PathBuf,
    /// Профиль съёмки, который назвал владелец.
    pub profile: Option<Profile>,
    /// Время файла. Соседние куски одного ролика просят общий отрезок: тогда на стыке кадр не
    /// прыгает.
    pub span: MediaRange,
}

/// Где был предмет, за который держится кадр. Единица — ширина картинки, ноль — её середина.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldFrame {
    /// С какого момента файла виден этот кадр.
    pub from: MediaTime,
    pub place: [f64; 2],
}

/// Чьё движение убирают.
#[derive(Clone, Debug, PartialEq)]
pub enum SteadyBy {
    /// Самой камеры: его ещё надо узнать по кадрам.
    Camera(Filmed),
    /// Отслеженного предмета: он остаётся на месте, а кадр едет вокруг него.
    Object {
        /// Высота картинки в её ширинах.
        aspect: f64,
        frames: Arc<[HeldFrame]>,
    },
}

impl SteadyBy {
    /// Отпечаток. Два одинаковых — одно и то же движение.
    pub fn print(&self) -> u64 {
        let mut print = DefaultHasher::new();
        match self {
            Self::Camera(filmed) => filmed.note(&mut print),
            Self::Object { aspect, frames } => {
                aspect.to_bits().hash(&mut print);
                for frame in frames.iter() {
                    frame.from.ticks().hash(&mut print);
                    frame.place.map(f64::to_bits).hash(&mut print);
                }
            }
        }
        print.finish()
    }
}

impl Filmed {
    fn note(&self, print: &mut DefaultHasher) {
        self.source.hash(print);
        // Профиль знает палитра, и хеша у него нет, а слова о нём — все его числа.
        format!("{:?}", self.profile).hash(print);
        [self.span.start, self.span.end]
            .map(|edge| edge.ticks())
            .hash(print);
    }
}

/// Что и как выровнять. Одинаковые просьбы дают один и тот же ответ, сколько бы клипов его ни ждало.
#[derive(Clone, Debug, PartialEq)]
pub struct SteadyNeed {
    pub by: SteadyBy,
    pub wish: SteadyWish,
    /// Чьими соседними кадрами закрыть края. `None` — только приближением.
    pub fill: Option<Filmed>,
}

impl SteadyNeed {
    /// Отпечаток. Два одинаковых — один и тот же ответ.
    pub fn print(&self) -> u64 {
        let mut print = DefaultHasher::new();
        self.by.print().hash(&mut print);
        let window = match self.wish.hold {
            Hold::Smooth { window } => Some(window.to_bits()),
            Hold::Tripod => None,
        };
        (window, self.wish.most_zoom.to_bits()).hash(&mut print);
        if let Some(fill) = &self.fill {
            fill.note(&mut print);
        }
        print.finish()
    }
}

/// Выправлена ли камера клипа.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CameraPath {
    /// Не просили или держаться было не за что. И то и другое — окончательно: клип показывают, как он снят.
    #[default]
    AsFilmed,
    /// Просили, а путь ещё не посчитан. Показ обходится снятым кадром, а готовый файл с таким клипом не пишут.
    Awaited,
    Ready(Arc<Steadied>),
}

impl CameraPath {
    pub const fn ready(&self) -> Option<&Arc<Steadied>> {
        match self {
            Self::Ready(path) => Some(path),
            Self::AsFilmed | Self::Awaited => None,
        }
    }
}

/// Как выправлен один кадр файла. Единица длины — ширина картинки, ноль — её середина.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SteadyFrame {
    /// С какого момента файла виден этот кадр.
    pub(crate) from: MediaTime,
    /// Куда встаёт весь кадр вместе с приближением.
    pub(crate) turn: Motion,
    /// На сколько до этого сдвинуть каждое его место.
    pub(crate) bends: Arc<Bends>,
    /// Чем кадр продолжается за своим краем. `None` — ничем.
    pub(crate) rim: Option<RimFrame>,
}

impl essence::Essence for SteadyFrame {
    fn tell(&self, words: &mut essence::Words<'_>) {
        let Self {
            from,
            turn,
            bends,
            // Края рисуют вокруг кадра, а сам он от них не двигается.
            rim: _,
        } = self;
        words.open();
        words.field("from", from);
        words.field("turn", turn);
        words.close();
        // Сдвигов десятки на кадр, а кадров тысячи: байтами короче.
        let shifts = bends.iter().flatten();
        words.bytes(shifts.flat_map(|shift| shift.to_le_bytes()));
    }
}

/// Готовый путь камеры по всем кадрам отрезка.
#[derive(Clone, Debug, PartialEq)]
pub struct Steadied {
    /// Высота картинки в её ширинах.
    aspect: f64,
    frames: Vec<SteadyFrame>,
    zoom: f64,
    hold_zoom: Option<f64>,
    unseen: f64,
}

essence::essence! {
    struct Steadied { aspect, frames, zoom, hold_zoom }
    apart {
        unseen: "сколько кадров держаться было не за что: места от этого не меняются",
    }
}

impl Steadied {
    /// Ответ для проверок окна: весь отрезок сдвинут одинаково и ровно.
    #[cfg(any(test, feature = "test-support"))]
    pub fn shifted(by: [f64; 2], zoom: f64, hold_zoom: Option<f64>) -> Self {
        let frame = SteadyFrame {
            from: MediaTime::ZERO,
            turn: Motion::shift(by).then(&Motion::from_parts(zoom, 0.0, [0.0; 2])),
            bends: Arc::new([[0.0; 2]; COLUMNS * ROWS]),
            rim: None,
        };
        Self {
            aspect: 9.0 / 16.0,
            frames: vec![frame],
            zoom,
            hold_zoom,
            unseen: 0.0,
        }
    }

    /// Тот же ответ, но на такой доле кадров держаться было не за что.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn with_unseen(mut self, share: f64) -> Self {
        self.unseen = share;
        self
    }

    /// Во сколько раз приближена картинка, чтобы не было видно краёв.
    pub const fn zoom(&self) -> f64 {
        self.zoom
    }

    /// Во сколько раз крупнее стал кадр в этот момент файла и на сколько градусов повёрнут.
    pub fn turn(&self, moment: MediaTime) -> (f64, f64) {
        let frame = self.frame_at(moment);
        frame.map_or((1.0, 0.0), |frame| {
            (frame.turn.scale(), frame.turn.rotation_degrees())
        })
    }

    /// Какого приближения не хватило, чтобы кадр стоял на месте: пока его нет, камера плывёт.
    /// `None` — вышло то, о чём просили. Очень большое — не поможет никакое.
    pub const fn hold_zoom(&self) -> Option<f64> {
        self.hold_zoom
    }

    /// На какой доле кадров держаться было не за что: темнота, голая стена, сильный смаз. Путь камеры
    /// там угадан по соседним кадрам.
    pub const fn unseen(&self) -> f64 {
        self.unseen
    }

    const fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub(crate) const fn aspect(&self) -> f64 {
        self.aspect
    }

    /// Кадр, который виден в момент файла. До отрезка и после него — крайний.
    pub(crate) fn frame_at(&self, moment: MediaTime) -> Option<&SteadyFrame> {
        let next = self.frames.partition_point(|known| known.from <= moment);
        self.frames.get(next.saturating_sub(1))
    }

    /// Как выправить кадр, нарисованный между двумя настоящими: он и стоит между ними.
    pub(crate) fn frame_between(&self, moment: MediaTime) -> Option<SteadyFrame> {
        let next = self.frames.partition_point(|known| known.from <= moment);
        let own = self.frames.get(next.saturating_sub(1))?;
        let Some(after) = self.frames.get(next).filter(|after| after.from > own.from) else {
            return Some(own.clone());
        };
        let passed = moment.saturating_sub(own.from).ticks().max(0) as f64;
        let share = passed / after.from.saturating_sub(own.from).ticks() as f64;
        let bends = own.bends.iter().zip(after.bends.iter());
        let mut mixed = *own.bends;
        for (mixed, (own, after)) in mixed.iter_mut().zip(bends) {
            for axis in 0..2 {
                mixed[axis] = own[axis] + (after[axis] - own[axis]) * share as f32;
            }
        }
        Some(SteadyFrame {
            from: moment,
            turn: own.turn.towards(&after.turn, share),
            bends: Arc::new(mixed),
            // Край берётся у ближнего кадра: за долю кадра он почти не меняется.
            rim: own.rim.clone(),
        })
    }

    /// Где на выправленном кадре точка исходного.
    pub fn place(&self, moment: MediaTime, point: [f64; 2]) -> [f64; 2] {
        self.frame_at(moment).map_or(point, |frame| {
            let bend = grid::bend_at(&frame.bends, self.aspect, point);
            frame.turn.apply([point[0] + bend[0], point[1] + bend[1]])
        })
    }

    /// Обратное к [`Self::place`]: какая точка исходного кадра попала сюда.
    pub fn origin(&self, moment: MediaTime, point: [f64; 2]) -> [f64; 2] {
        let Some(frame) = self.frame_at(moment) else {
            return point;
        };
        let Some(back) = frame.turn.back() else {
            return point;
        };
        grid::unbent(&frame.bends, self.aspect, back.apply(point))
    }
}
