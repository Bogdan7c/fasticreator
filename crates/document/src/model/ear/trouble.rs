//! Почему движение ничего не слышит.
use super::{Ear, SoundKey};
use crate::model::time::{TICKS_PER_SECOND, Time};

/// Как часто ищут удары по всему клипу: спад удара длиннее, мимо не пройти.
const LOOK_STEP: Time = Time::from_ticks(TICKS_PER_SECOND / 25);
/// Больше взглядов не нужно и на часовом клипе: панель спрашивает об этом каждый кадр.
const MOST_LOOKS: i64 = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EarTrouble {
    /// На выбранной дорожке здесь ничего не звучит.
    NothingSounds,
    /// Звук есть, но его частоты здесь тише порога.
    TooQuiet,
    /// Файл ещё слушают.
    StillListening,
    /// Прослушать его не вышло.
    Unreadable,
}

impl Ear {
    /// Что мешает слышать на всём клипе длиной `length`. `knows` — пробовали ли уже прослушать этот звук.
    pub fn trouble(&self, length: Time, knows: impl Fn(SoundKey) -> bool) -> Option<EarTrouble> {
        let sounds = self.tied().map(|tied| tied.files_within(length));
        let sounds = sounds.unwrap_or_default();
        if sounds.is_empty() {
            return Some(EarTrouble::NothingSounds);
        }
        if sounds.iter().any(|(_, is_heard)| *is_heard) {
            // Отрезок частот бывает тихим здесь, хоть в другом месте песни он гремит.
            return self.is_silent_for(length).then_some(EarTrouble::TooQuiet);
        }
        Some(if sounds.iter().any(|(sound, _)| !knows(*sound)) {
            EarTrouble::StillListening
        } else {
            EarTrouble::Unreadable
        })
    }

    fn is_silent_for(&self, length: Time) -> bool {
        let length = length.ticks();
        let step = LOOK_STEP.ticks().max(length / MOST_LOOKS);
        let mut looks = (0..=length / step).map(|index| Time::from_ticks(index * step));
        looks.all(|at| self.level_at(at, 0) <= 0.0)
    }
}
