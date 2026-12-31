//! Склейка: всё, что лежит от самого низа монтажа до некоторой дорожки, один раз сводится в готовые
//! кадры и дальше читается с диска, как обычное видео.
//!
//! Монтаж делится на короткие куски. У куска столько отпечатков, сколько у него бывает высот; ролик
//! на диске назван отпечатком того, что в нём сведено. Поэтому устаревший ролик не подходит сам
//! собой, а вернувшаяся назад ручка снова находит прежний.
//!
//! - [`print`] — отпечаток: что именно нарисовано в куске.
//! - [`shelf`] — готовые ролики на диске.
//! - [`make`] — запись ролика и проверка, успевает ли кусок сам. Только в отдельном процессе.
//! - [`survey`] — обход всего монтажа в своём потоке: его читают окно и фоновая работа.
mod make;
mod print;
mod shelf;
mod survey;
#[cfg(test)]
mod tests;

pub use make::{ShownAs, StackOrder, make_stack, weigh_parts};
pub use shelf::{OUTDATED_MARK, StackShelf};
pub use survey::{Survey, SurveyedPart, Surveyor};

pub use print::{FramePrint, Lack};

pub(crate) use print::Printer;

use crate::{
    time::{FrameRate, Frames, MediaRange, MediaTime},
    timeline::{BlendMode, Timeline, VisualContent},
};

/// Длина куска. Короче — правка портит меньше, длиннее — реже запускается помощник.
const PART_SECONDS: i64 = 3;

/// Отпечаток сведённого.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StackPrint(pub(crate) u64);

impl StackPrint {
    /// Запись для задания помощнику.
    pub const fn number(self) -> u64 {
        self.0
    }

    pub const fn from_number(number: u64) -> Self {
        Self(number)
    }
}

/// Как монтаж делится на куски.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackGrid {
    rate: FrameRate,
    /// Кадров в куске.
    frames: i64,
}

impl StackGrid {
    pub fn of(timeline: &Timeline) -> Self {
        let rate = timeline.frame_rate;
        let second = i64::from(rate.numerator) / i64::from(rate.denominator.max(1));
        Self {
            rate,
            frames: (second * PART_SECONDS).max(1),
        }
    }

    /// Кусок и номер кадра в нём для момента `at`.
    pub fn place(&self, at: MediaTime) -> (i64, usize) {
        let frame = self.rate.frame_index(at).max(0);
        let inside = usize::try_from(frame % self.frames).unwrap_or_default();
        (frame / self.frames, inside)
    }

    /// Начала кадров куска `part`. Последний кусок кончается вместе с монтажом.
    pub(crate) fn moments(&self, part: i64, duration: MediaTime) -> Vec<MediaTime> {
        self.frames_of(part, duration).moments().collect()
    }

    /// Сами эти кадры.
    pub(crate) fn frames_of(&self, part: i64, duration: MediaTime) -> Frames {
        Frames::of_montage(self.range(part, duration), self.rate)
    }

    pub fn range(&self, part: i64, duration: MediaTime) -> MediaRange {
        let [start, end] = [part, part + 1].map(|part| self.rate.frame_start(part * self.frames));
        MediaRange::new(start, end.min(duration))
    }

    /// Сколько кусков в монтаже.
    pub fn count(&self, duration: MediaTime) -> i64 {
        if duration <= MediaTime::ZERO {
            return 0;
        }
        let last = duration.saturating_sub(MediaTime::from_ticks(1));
        self.place(last).0 + 1
    }
}

/// Смотрит ли что-нибудь выше `height` на то, пусто ли под ним. Склейка прозрачности не хранит,
/// поэтому под такими слоями годится только та, что закрывает кадр целиком.
pub(crate) fn needs_solid_ground(timeline: &Timeline, range: MediaRange, height: usize) -> bool {
    let above = timeline.visual_tracks.iter().skip(height);
    above.flat_map(|track| &track.clips).any(|clip| {
        let meets = clip.range.start < range.end && range.start < clip.range.end;
        let looks_down =
            clip.blend != BlendMode::Normal || matches!(clip.content, VisualContent::Adjustment);
        meets && looks_down
    })
}
