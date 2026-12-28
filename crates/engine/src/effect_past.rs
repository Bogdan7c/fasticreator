//! Прошлое эффекта с памятью глазами монтажа: ручки, часы и ветер на каждом его шаге.
//!
//! Часы идут от собственного начала эффекта, а не клипа: у разрезанного клипа вторая половина продолжает первую.
use super::{plan::track::PlaybackClip, timeline::Air};
use crate::model::{
    creative::EffectInstance,
    time::{TICKS_PER_SECOND, Time},
};
use effect_catalog::Settings;
use media_engine::timeline::{Past, PastClock, PastSource, PastStep};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, OnceLock},
};

/// Прошлое эффекта `instance`, который лежит на `clip`, к моменту монтажа `shown`. `None` — памяти у него нет.
pub(super) fn past(
    instance: &EffectInstance,
    clip: &PlaybackClip,
    shown: Time,
    air: &Arc<Air>,
) -> Option<Past> {
    let settings = instance.kind().settings()?;
    let machine = settings.effect().machine()?;
    let warm_up = machine
        .warm_up()
        .and_then(|knob| settings.value(knob)?.number());
    let warm_up = warm_up.map_or(0.0, |seconds| f64::from(seconds.max(0.0)));
    Some(Past(Arc::new(ClipPast {
        settings: settings.clone(),
        instance: instance.clone(),
        clip: clip.clone(),
        air: Arc::clone(air),
        shown,
        pace: i64::from(machine.steps_per_second().max(1)),
        warm_up: Time::from_ticks((warm_up * TICKS_PER_SECOND as f64) as i64),
        print: OnceLock::new(),
    })))
}

#[derive(Debug)]
struct ClipPast {
    /// Ручки, которые стоят на месте.
    settings: Settings,
    instance: EffectInstance,
    clip: PlaybackClip,
    air: Arc<Air>,
    shown: Time,
    /// Шагов в секунду.
    pace: i64,
    /// Сколько расчёт шёл до начала эффекта.
    warm_up: Time,
    print: OnceLock<u64>,
}

impl ClipPast {
    /// Момент монтажа, в который эффект начался. Если у клипа отрезали начало, он раньше клипа.
    fn origin(&self) -> i64 {
        let start = self.clip.timeline().start().ticks();
        start.saturating_sub(self.instance.head_start().ticks())
    }

    /// Время шага от начала эффекта.
    fn time_of(&self, number: u32) -> i64 {
        i64::from(number) * TICKS_PER_SECOND / self.pace - self.warm_up.ticks()
    }
}

impl PastSource for ClipPast {
    fn owner(&self) -> u64 {
        self.instance.id().value()
    }

    fn print(&self) -> u64 {
        *self.print.get_or_init(|| {
            let mut mark = DefaultHasher::new();
            let mut note = |words: String| words.hash(&mut mark);
            let effect = self.settings.effect().fingerprint();
            note(format!("{:?}", (effect, self.settings.values())));
            note(format!("{:?}", (self.pace, self.warm_up)));
            // Клип с неподвижными ручками можно двигать и резать: шаги от этого не меняются.
            if self.instance.changes_over_time() {
                note(format!(
                    "{:?}",
                    (self.instance.keyframes(), self.instance.head_start())
                ));
            }
            if !self.air.is_still() {
                note(format!("{:?}", (self.origin(), &self.air)));
            }
            mark.finish()
        })
    }

    fn clock(&self) -> PastClock {
        let passed = self.shown.ticks().max(self.clip.timeline().start().ticks()) - self.origin();
        let passed = (passed + self.warm_up.ticks()).max(0);
        // Умножение вперёд деления: у шага, который не делится на такты нацело, ошибка иначе копилась бы.
        let steps = i128::from(passed) * i128::from(self.pace);
        let whole = i128::from(TICKS_PER_SECOND);
        PastClock {
            // Больше четырёх миллиардов шагов в клип не войдёт: это два года.
            done: u32::try_from(steps / whole).unwrap_or(u32::MAX - 1) + 1,
            part: ((steps % whole) as f64 / whole as f64) as f32,
        }
    }

    fn step(&self, number: u32) -> PastStep {
        let time = self.time_of(number);
        // Ключи стоят от начала клипа. До него ручки такие же, как на первом кадре.
        let local = Time::from_ticks((time - self.instance.head_start().ticks()).max(0));
        let at = |time| Time::from_ticks(self.origin().saturating_add(time));
        let (wind, gravity) = self.air.felt_in_frames(at(time), at(0));
        let settings = self.instance.settings_at(local);
        PastStep {
            settings: settings.unwrap_or_else(|| self.settings.clone()),
            seconds: (time as f64 / TICKS_PER_SECOND as f64) as f32,
            wind,
            gravity,
        }
    }
}
