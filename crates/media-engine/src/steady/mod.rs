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
//! | `record` | Замеры на диске |
//! | `worker` | Работа в фоне и та же работа сразу, для экспорта |
mod grid;
mod path;
mod record;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod video_tests;
mod watch;
mod worker;

pub(crate) use grid::{COLUMNS, MOST_BEND, ROWS};
pub use path::{Hold, SteadyWish};
pub use worker::{SteadyMaker, SteadyProgress, SteadyShelf, steady_now};

use crate::{
    time::{MediaRange, MediaTime},
    tracking::motion::Motion,
};
use color::Profile;
use grid::Bends;
use std::{path::PathBuf, sync::Arc};

/// Какой отрезок какого файла смотреть.
#[derive(Clone, Debug, PartialEq)]
pub struct Filmed {
    pub source: PathBuf,
    /// Профиль съёмки, который назвал владелец.
    pub profile: Option<Profile>,
    /// Время файла. Разрезанный клип просит прежний отрезок целиком: тогда на стыке кусков кадр не
    /// прыгает.
    pub span: MediaRange,
}

/// Клип, который ждёт стабилизации.
#[derive(Clone, Debug, PartialEq)]
pub struct SteadyNeed {
    pub clip: u64,
    pub filmed: Filmed,
    pub wish: SteadyWish,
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
}

/// Готовый путь камеры по всем кадрам отрезка.
#[derive(Clone, Debug, PartialEq)]
pub struct Steadied {
    /// Высота картинки в её ширинах.
    aspect: f64,
    frames: Vec<SteadyFrame>,
    zoom: f64,
    is_held: bool,
}

impl Steadied {
    /// Во сколько раз приближена картинка, чтобы не было видно краёв.
    pub const fn zoom(&self) -> f64 {
        self.zoom
    }

    /// Удалось ли сделать то, о чём просили. `false` — камера ушла слишком далеко, чтобы стоять на
    /// месте, и вместо этого движется плавно.
    pub const fn is_held(&self) -> bool {
        self.is_held
    }

    pub(crate) const fn aspect(&self) -> f64 {
        self.aspect
    }

    /// Кадр, который виден в момент файла. До отрезка и после него — крайний.
    pub(crate) fn frame_at(&self, moment: MediaTime) -> Option<&SteadyFrame> {
        let next = self.frames.partition_point(|known| known.from <= moment);
        self.frames.get(next.saturating_sub(1))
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
