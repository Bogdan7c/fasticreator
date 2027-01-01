//! Как движение слушает звук: чей звук, какие частоты и на что откликаться.
//!
//! Файлы слушает движок, а проект раздаёт услышанное тем, кто его ждёт. Дальше ответ — обычная
//! функция времени: просмотр и экспорт получают одно и то же число.
mod levels;
mod sounds;
mod trouble;

pub use levels::Levels;
pub use sounds::{HeardSounds, SoundKey, SoundSpectrum};
pub use trouble::EarTrouble;

use super::{
    ids::TrackId,
    keyframe::TimeShift,
    knobs::{self, Number},
    project::ears::TiedSound,
    time::Time,
};
use std::sync::Arc;

/// Чей звук слушать.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EarSource {
    /// Всё, что звучит в том же монтаже.
    Everything,
    /// Дорожка, а не клип: песню на ней можно заменить, порезать или сдвинуть, и движение пойдёт
    /// под новую.
    Track(TrackId),
}

essence::essence! {
    enum EarSource { Everything, Track(part) }
}

/// На что откликаться.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hears {
    /// На удары: ровный гул, каким бы громким он ни был, клип не двигает.
    Beats,
    /// На громкость: чем громче, тем дальше.
    Loudness,
}

essence::essence! {
    enum Hears { Beats, Loudness }
}

impl Hears {
    pub const ALL: [Self; 2] = [Self::Beats, Self::Loudness];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Beats => "Beats",
            Self::Loudness => "Loudness",
        }
    }
}

/// Готовые отрезки частот. Человек вправе поставить любые свои.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PitchRange {
    All,
    Bass,
    Middle,
    Treble,
}

impl PitchRange {
    pub const ALL: [Self; 4] = [Self::All, Self::Bass, Self::Middle, Self::Treble];

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Bass => "Bass",
            Self::Middle => "Mid",
            Self::Treble => "Treble",
        }
    }
}

/// Где кончается бас и начинаются верхи у готовых отрезков.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitchBorders {
    pub bass: f32,
    pub treble: f32,
}

impl Default for PitchBorders {
    fn default() -> Self {
        Self {
            bass: 150.0,
            treble: 2_500.0,
        }
    }
}

/// Частоты, которые слышит человек.
const LOWEST: f32 = 20.0;
const HIGHEST: f32 = 20_000.0;

impl PitchBorders {
    /// Границы отрезка в герцах.
    pub const fn of(self, range: PitchRange) -> (f32, f32) {
        match range {
            PitchRange::All => (LOWEST, HIGHEST),
            PitchRange::Bass => (LOWEST, self.bass),
            PitchRange::Middle => (self.bass, self.treble),
            PitchRange::Treble => (self.treble, HIGHEST),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Ear {
    pub from: EarSource,
    /// Частоты в герцах.
    pub low: f32,
    pub high: f32,
    pub hears: Hears,
    /// Проценты громкости, ниже которых клип стоит.
    pub quiet: f32,
    /// За сколько отклик затихает.
    pub fade: Time,
    /// Насколько движение отстаёт от звука. Отрицательное — опережает.
    pub delay: TimeShift,
    /// На сколько каждая следующая буква, слово или строка отвечает позже предыдущей.
    pub spread: Time,
    /// Звук, который проект нашёл для этого уха. Не часть документа: в файл не идёт и при
    /// сравнении не считается.
    tied: Option<Arc<TiedSound>>,
}

essence::essence! {
    struct Ear { from, low, high, hears, quiet, fade, delay, spread, tied }
}

/// Одинаковы настройки. Что по ним услышано, решает [`Ear::hears_like`].
impl PartialEq for Ear {
    fn eq(&self, other: &Self) -> bool {
        self.from == other.from
            && (self.low, self.high) == (other.low, other.high)
            && self.hears == other.hears
            && self.quiet == other.quiet
            && self.fade == other.fade
            && self.delay == other.delay
            && self.spread == other.spread
    }
}

impl Ear {
    pub fn new(from: EarSource, (low, high): (f32, f32)) -> Self {
        let mut ear = Self {
            from,
            low,
            high,
            hears: Hears::Beats,
            quiet: 0.0,
            fade: Time::ZERO,
            delay: TimeShift::default(),
            spread: Time::ZERO,
            tied: None,
        };
        let asked = [EarParameter::Low, EarParameter::High];
        for parameter in EarParameter::ALL {
            if asked.contains(&parameter) {
                continue;
            }
            let usual = parameter.described().knob().default().number();
            parameter.write(&mut ear, usual.unwrap_or_default());
        }
        ear
    }

    /// Какой это готовый отрезок частот. `None` — свой.
    pub fn range(&self, borders: PitchBorders) -> Option<PitchRange> {
        let mut ranges = PitchRange::ALL.into_iter();
        ranges.find(|range| borders.of(*range) == (self.low, self.high))
    }

    /// Насколько сильно звук двигает клип в момент `local` от его начала: от нуля до единицы.
    ///
    /// Удар виден сразу, а затихает плавно: сглаживание в обе стороны опоздало бы к биту.
    ///
    /// `part` — номер буквы, слова или строки, которая спрашивает.
    pub fn level_at(&self, local: Time, part: usize) -> f32 {
        let Some(tied) = &self.tied else {
            return 0.0;
        };
        let later = self.spread.ticks().saturating_mul(part as i64);
        let local = Time::from_ticks(local.ticks().saturating_sub(later));
        let loud = |level| self.loud(level);
        tied.strongest(self.delay.back_from(local), self.fade, loud)
    }

    /// То же сразу для многих моментов: так движение идёт по копиям.
    pub fn levels_along(&self, moments: impl Iterator<Item = Time>) -> Vec<f32> {
        let Some(tied) = &self.tied else {
            return moments.map(|_| 0.0).collect();
        };
        let moments = moments.map(|local| self.delay.back_from(local));
        tied.strongest_along(moments, self.fade, |level| self.loud(level))
    }

    /// Уровень над порогом тишины, снова от нуля до единицы.
    fn loud(&self, level: f32) -> f32 {
        let quiet = (self.quiet / 100.0).clamp(0.0, 0.99);
        ((level - quiet) / (1.0 - quiet)).max(0.0)
    }

    pub const fn tied(&self) -> Option<&Arc<TiedSound>> {
        self.tied.as_ref()
    }

    /// Отдаёт уху его звук. Отвечает, стал ли он другим.
    pub(in crate::model) fn tie(&mut self, sound: TiedSound) -> bool {
        let is_same = self.tied.as_deref() == Some(&sound);
        if !is_same {
            self.tied = Some(Arc::new(sound));
        }
        !is_same
    }

    pub(in crate::model) fn untie(&mut self) {
        self.tied = None;
    }

    /// Двигают ли оба уха клип одинаково: и просят, и слышат одно.
    pub fn hears_like(&self, other: &Self) -> bool {
        self == other && self.tied == other.tied
    }
}

/// Числовые ручки уха. Описания — `knobs/ear.toml`; порядок — порядок показа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EarParameter {
    Low,
    High,
    Quiet,
    Fade,
    Delay,
    Spread,
}

impl EarParameter {
    pub const ALL: [Self; 6] = [
        Self::Low,
        Self::High,
        Self::Quiet,
        Self::Fade,
        Self::Delay,
        Self::Spread,
    ];

    pub fn described(self) -> &'static Number {
        &knobs::EAR[self as usize]
    }

    pub fn read(self, ear: &Ear) -> f32 {
        match self {
            Self::Low => ear.low,
            Self::High => ear.high,
            Self::Quiet => ear.quiet,
            Self::Fade => ear.fade.as_secs_f64() as f32,
            Self::Delay => ear.delay.as_secs_f64() as f32,
            Self::Spread => ear.spread.as_secs_f64() as f32,
        }
    }

    /// Ставит значение, прижатое к пределам.
    pub fn write(self, ear: &mut Ear, value: f32) {
        let value = self.described().limits().clamp(value);
        let seconds = Time::try_from_secs_f64(f64::from(value).abs()).unwrap_or(Time::ZERO);
        match self {
            Self::Low => ear.low = value,
            Self::High => ear.high = value,
            Self::Quiet => ear.quiet = value,
            Self::Fade => ear.fade = seconds,
            Self::Spread => ear.spread = seconds,
            Self::Delay if value < 0.0 => ear.delay = TimeShift::between(seconds, Time::ZERO),
            Self::Delay => ear.delay = TimeShift::between(Time::ZERO, seconds),
        }
    }
}

#[cfg(test)]
mod tests;
