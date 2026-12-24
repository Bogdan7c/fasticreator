//! Ход клипа по материалу: одна скорость на весь клип или меняющаяся по ходу.
use super::{Material, PlaybackSpeed};
use crate::{
    denoise::{CleanMark, NoiseCleaning},
    smooth::SmoothShelf,
    time::MediaTime,
};
use std::sync::Arc;

/// Отрезок клипа, на котором материал идёт с одной скоростью. Плавный разгон — лесенка из
/// таких отрезков.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    /// Начало отрезка от начала клипа. Бывает отрицательным: переход заглядывает и туда.
    pub offset: MediaTime,
    /// Момент материала в начале отрезка.
    pub source: MediaTime,
    /// Секунд материала на секунду монтажа; назад — отрицательная.
    pub speed: f64,
}

#[derive(Clone, Debug)]
pub enum Pace {
    Steady(PlaybackSpeed),
    /// Отрезки по порядку, хотя бы один. Все идут в одну сторону; первый и последний
    /// продолжаются за свои края.
    Varying(Arc<[Stretch]>),
}

impl From<PlaybackSpeed> for Pace {
    fn from(speed: PlaybackSpeed) -> Self {
        Self::Steady(speed)
    }
}

impl PartialEq for Pace {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Steady(left), Self::Steady(right)) => left == right,
            // Один и тот же снимок монтажа сравнивают на каждый кусок звука.
            (Self::Varying(left), Self::Varying(right)) => {
                Arc::ptr_eq(left, right) || left == right
            }
            _ => false,
        }
    }
}

impl Pace {
    pub fn is_backward(&self) -> bool {
        match self {
            Self::Steady(speed) => speed.is_backward(),
            Self::Varying(stretches) => stretches.first().is_some_and(|first| first.speed < 0.0),
        }
    }

    pub fn is_frozen(&self) -> bool {
        matches!(self, Self::Steady(speed) if speed.is_frozen())
    }
}

/// Что делать с высотой звука при необычной скорости.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pitch {
    #[default]
    Keep,
    /// Как у пластинки: быстрее — выше.
    FollowSpeed,
}

/// Чем занять моменты, на которые у файла нет своего кадра.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum FrameFill {
    #[default]
    Repeat,
    /// Смешать соседние кадры.
    Blend,
    /// Показать нарисованный нейросетью. Пока его нет на полке, соседние смешиваются.
    Smooth(SmoothShelf),
}

impl FrameFill {
    /// Понадобятся ли для одной картинки соседние кадры файла.
    pub(crate) const fn looks_around(&self) -> bool {
        !matches!(self, Self::Repeat)
    }
}

/// Кусок материала.
#[derive(Clone, Debug)]
pub struct MediaSegment {
    pub material: Material,
    /// Момент исходника, с которого начинается клип; назад клип идёт от него к началу материала.
    pub source_start: MediaTime,
    pub pace: Pace,
    pub pitch: Pitch,
    pub frames: FrameFill,
    /// Профиль съёмки, который назвал владелец. `None` — верить пометкам файла.
    pub profile: Option<color::Profile>,
    /// Чистка шума. `None` — картинка как снята.
    pub noise: Option<NoiseCleaning>,
}

impl MediaSegment {
    /// Кусок с обычной скоростью.
    pub fn new(material: Material, source_start: MediaTime) -> Self {
        Self {
            material,
            source_start,
            pace: PlaybackSpeed::NORMAL.into(),
            pitch: Pitch::default(),
            frames: FrameFill::default(),
            profile: None,
            noise: None,
        }
    }

    /// Как чистить картинку от шума. `None` — не чистить.
    pub(crate) fn cleaning(&self) -> Option<&NoiseCleaning> {
        self.noise.as_ref().filter(|noise| noise.percent > 0)
    }

    /// То же без полки: чем один вычищенный материал отличается от другого.
    pub(crate) fn clean_mark(&self) -> Option<CleanMark> {
        self.cleaning().map(NoiseCleaning::mark)
    }

    /// Момент исходника для сдвига от начала клипа. Сдвиг бывает отрицательным:
    /// переход заглядывает в материал до начала клипа.
    pub fn source_time(&self, offset: MediaTime) -> MediaTime {
        match &self.pace {
            Pace::Steady(speed) => {
                let scaled = i128::from(offset.ticks()) * i128::from(speed.numerator)
                    / i128::from(speed.denominator.max(1));
                self.source_start
                    .saturating_add(MediaTime::from_ticks(scaled as i64))
            }
            Pace::Varying(_) => {
                MediaTime::from_ticks(self.source_ticks(offset.ticks() as f64).round() as i64)
            }
        }
    }

    /// То же без округления до тика: звуку нужны доли отсчёта.
    pub(crate) fn source_ticks(&self, offset: f64) -> f64 {
        let (from, source, speed) = match &self.pace {
            Pace::Steady(speed) => (MediaTime::ZERO, self.source_start, speed.as_f64()),
            Pace::Varying(stretches) => {
                let next =
                    stretches.partition_point(|stretch| stretch.offset.ticks() as f64 <= offset);
                match stretches.get(next.saturating_sub(1)) {
                    Some(stretch) => (stretch.offset, stretch.source, stretch.speed),
                    None => (MediaTime::ZERO, self.source_start, 0.0),
                }
            }
        };
        source.ticks() as f64 + (offset - from.ticks() as f64) * speed
    }

    /// Сколько времени монтажа помещается между началом материала и началом клипа. `None` —
    /// клип идёт назад или стоит, и начало материала не перед ним.
    pub fn room_before(&self) -> Option<MediaTime> {
        let (offset, source, speed) = match &self.pace {
            Pace::Steady(speed) => (MediaTime::ZERO, self.source_start, speed.as_f64()),
            Pace::Varying(stretches) => {
                // Отрезок, внутри которого стоит начало материала.
                let next = stretches.partition_point(|stretch| stretch.source <= MediaTime::ZERO);
                let first = stretches.get(next.saturating_sub(1))?;
                (first.offset, first.source, first.speed)
            }
        };
        (speed > 0.0).then(|| {
            let zero = offset.as_secs_f64() - source.as_secs_f64() / speed;
            MediaTime::from_secs_f64((-zero).max(0.0))
        })
    }

    /// Тот же ход, но клип начинается на `by` раньше.
    #[must_use]
    pub fn started_earlier(mut self, by: MediaTime) -> Self {
        self.source_start = self.source_time(MediaTime::ZERO.saturating_sub(by));
        if let Pace::Varying(stretches) = &self.pace {
            let moved = stretches.iter().map(|stretch| Stretch {
                offset: stretch.offset.saturating_add(by),
                ..*stretch
            });
            self.pace = Pace::Varying(moved.collect());
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::TICKS_PER_SECOND;

    fn secs(value: f64) -> MediaTime {
        MediaTime::from_secs_f64(value)
    }

    /// Две секунды материала обычным ходом, дальше вчетверо медленнее.
    fn slowing() -> MediaSegment {
        let mut segment = MediaSegment::new(Material::File("clip.mp4".into()), secs(1.0));
        let stretch = |offset, source, speed| Stretch {
            offset: secs(offset),
            source: secs(source),
            speed,
        };
        segment.pace = Pace::Varying(
            [stretch(-1.0, 0.0, 1.0), stretch(1.0, 2.0, 0.25)]
                .as_slice()
                .into(),
        );
        segment
    }

    #[test]
    fn each_stretch_goes_at_its_own_speed_and_the_ends_go_on() {
        let segment = slowing();
        for (offset, source) in [(-2.0, -1.0), (0.0, 1.0), (1.0, 2.0), (5.0, 3.0), (9.0, 4.0)] {
            assert_eq!(segment.source_time(secs(offset)), secs(source), "{offset}");
        }
    }

    #[test]
    fn an_earlier_start_shows_the_same_material_at_the_same_moments() {
        let segment = slowing();
        assert_eq!(segment.room_before(), Some(secs(1.0)));
        let earlier = segment.clone().started_earlier(secs(0.5));
        assert_eq!(earlier.source_start, secs(0.5));
        for step in 0..100 {
            let offset = MediaTime::from_ticks(step * TICKS_PER_SECOND / 10);
            assert_eq!(
                earlier.source_time(offset.saturating_add(secs(0.5))),
                segment.source_time(offset)
            );
        }
    }

    #[test]
    fn a_backward_clip_has_no_room_before_it() {
        let mut segment = slowing();
        segment.pace = Pace::Steady(PlaybackSpeed {
            numerator: -2,
            denominator: 1,
        });
        assert_eq!(segment.room_before(), None);
        assert!(segment.pace.is_backward() && !segment.pace.is_frozen());
    }
}
