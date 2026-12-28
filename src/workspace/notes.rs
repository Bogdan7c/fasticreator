//! Сетка нот под таймлайном такой, какой её оставили, и новый клип с инструментом: раздел `[notes]` файла настроек.
use crate::model::{
    music::Music,
    time::{Time, TimeRange},
};
use serde::{Deserialize, Serialize};
use sound::{Beat, ProjectTime};
use std::ops::RangeInclusive;

/// К чему липнут ноты под рукой.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteGrid {
    Quarter,
    #[default]
    Eighth,
    Sixteenth,
    /// Ни к чему: такая нота стоит во времени и за темпом не едет.
    Free,
}

impl NoteGrid {
    pub const CHOICES: [(Self, &'static str); 4] = [
        (Self::Quarter, "1/4"),
        (Self::Eighth, "1/8"),
        (Self::Sixteenth, "1/16"),
        (Self::Free, "Free"),
    ];

    /// Шаг сетки. `None` — шага нет.
    pub const fn step(self) -> Option<Beat> {
        match self {
            Self::Quarter => Some(Beat::new(1, 0, 1)),
            Self::Eighth => Some(Beat::new(0, 1, 2)),
            Self::Sixteenth => Some(Beat::new(0, 1, 4)),
            Self::Free => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NoteSettings {
    pub grid: NoteGrid,
    /// Все двенадцать нот вместо нот лада.
    pub every_note: bool,
    /// Раскрыта ли сетка.
    pub open: bool,
    /// Высота сетки. Без ключа — обычная.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Сколько тактов длится новый клип с инструментом.
    pub new_clip_bars: u32,
}

impl Default for NoteSettings {
    fn default() -> Self {
        Self {
            grid: NoteGrid::default(),
            every_note: false,
            open: true,
            height: None,
            // Четыре такта — обычная музыкальная фраза.
            new_clip_bars: 4,
        }
    }
}

impl NoteSettings {
    const CLIP_BARS: RangeInclusive<u32> = 1..=256;

    pub fn is_usual(&self) -> bool {
        *self == Self::default()
    }

    /// Место нового клипа с `start`: целое число тактов по темпу проекта.
    pub fn new_clip_from(&self, start: Time, music: &Music) -> TimeRange {
        let bars = self
            .new_clip_bars
            .clamp(*Self::CLIP_BARS.start(), *Self::CLIP_BARS.end());
        let map = music.map();
        let from = map.beat_at(ProjectTime::from_ticks(start.ticks()));
        let length = Beat::from_places(music.meter().bar().places() * i64::from(bars));
        let end = map.time_of(from.plus(length)).ticks();
        TimeRange::assume(start, Time::from_ticks(end.max(start.ticks() + 1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_clip_lasts_whole_bars_and_silly_numbers_are_limited() {
        let music = Music::default();
        let start = Time::try_from_secs_f64(1.0).unwrap();
        let length = |new_clip_bars| {
            let settings = NoteSettings {
                new_clip_bars,
                ..NoteSettings::default()
            };
            let range = settings.new_clip_from(start, &music);
            assert_eq!(range.start(), start);
            range.duration().as_secs_f64().round()
        };
        // 120 четвертей в минуту: такт длится две секунды.
        assert_eq!((length(4), length(1), length(0)), (8.0, 2.0, 2.0));
        assert_eq!(length(u32::MAX), 512.0);
    }

    #[test]
    fn the_grid_is_kept_as_words() {
        let settings: NoteSettings = toml::from_str("grid = \"sixteenth\"\nopen = false").unwrap();
        assert_eq!((settings.grid, settings.open), (NoteGrid::Sixteenth, false));
        assert!(toml::from_str::<NoteSettings>("gird = \"free\"").is_err());
    }
}
