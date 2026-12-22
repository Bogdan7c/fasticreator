//! Показания индикаторов, привязанные ко времени: звук сводится заранее, а показывать надо то,
//! что слышно сейчас.
use crate::audio::SoundLevels;
use std::{collections::VecDeque, time::Duration};

#[derive(Debug, Default)]
pub(super) struct MeterTape {
    /// Куски от старта: когда начнёт звучать и насколько громок.
    upcoming: VecDeque<(Duration, SoundLevels)>,
    current: SoundLevels,
}

impl MeterTape {
    pub(super) fn record(&mut self, starts_at: Duration, levels: SoundLevels) {
        self.upcoming.push_back((starts_at, levels));
    }

    /// Самое громкое из прозвучавшего с прошлого вопроса. Если новый кусок ещё не начался,
    /// звучит прежний.
    pub(super) fn heard_by(&mut self, played: Duration) -> SoundLevels {
        let mut fresh: Option<SoundLevels> = None;
        while let Some((_, levels)) = self.upcoming.pop_front_if(|(at, _)| *at <= played) {
            match &mut fresh {
                Some(sum) => sum.merge(&levels),
                None => fresh = Some(levels),
            }
        }
        if let Some(fresh) = fresh {
            self.current = fresh;
        }
        self.current.clone()
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loud(peak: f32) -> SoundLevels {
        SoundLevels {
            output: [peak; 2],
            ..SoundLevels::default()
        }
    }

    #[test]
    fn meter_shows_what_is_heard_and_keeps_a_short_peak() {
        let at = Duration::from_millis;
        let mut tape = MeterTape::default();
        for (start, peak) in [(0, 0.1), (10, 0.9), (20, 0.2), (30, 0.3)] {
            tape.record(at(start), loud(peak));
        }
        assert_eq!(tape.heard_by(at(5)).output[0], 0.1);
        // Между взглядами прошли два куска: виден громкий.
        assert_eq!(tape.heard_by(at(25)).output[0], 0.9);
        assert_eq!(tape.heard_by(at(31)).output[0], 0.3);
        assert_eq!(tape.heard_by(at(35)).output[0], 0.3, "кусок ещё звучит");
        tape.clear();
        assert_eq!(tape.heard_by(at(40)), SoundLevels::default());
    }
}
