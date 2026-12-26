//! Погода монтажа: что его силы делают с воздухом и тяжестью в один момент.
//!
//! Одна на всех: и падающие тела с водой и дымом, и частицы спрашивают её здесь, поэтому ветер дует на всё одинаково.
use super::Units;
use crate::{
    engine::plan::track::PlaybackClip,
    model::{
        physics::{ForceKind, Physics, PhysicsKnob as Knob},
        time::Time,
    },
};
use physics::{Force, Push};

/// Что значат сто процентов, в единицах расчёта: кадр в них высотой 10,8.
pub(in crate::engine) mod full {
    /// Тяжесть: за полторы секунды буква пролетает весь кадр.
    pub(in crate::engine) const GRAVITY: f32 = 10.0;
    /// Скорость ветра.
    pub(super) const WIND: f32 = 8.0;
    /// Скорость на вихре.
    pub(super) const VORTEX: f32 = 6.0;
    /// Втрое сильнее тяжести: иначе притяжение не удержало бы падающее.
    pub(super) const PULL: f32 = 30.0;
}

/// Всё в единицах расчёта, места — от середины кадра.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::engine) struct Weather {
    pub(in crate::engine) gravity: [f32; 2],
    pub(in crate::engine) wind: [f32; 2],
    pub(in crate::engine) forces: Vec<Force>,
}

impl Weather {
    /// `seen_at` говорит, в какой момент смотреть на силу; `None` — сейчас она не действует.
    pub(in crate::engine) fn of(
        clips: &[PlaybackClip],
        units: Units,
        seen_at: impl Fn(&PlaybackClip) -> Option<Time>,
    ) -> Self {
        let mut weather = Self {
            gravity: [0.0; 2],
            wind: [0.0; 2],
            forces: Vec::new(),
        };
        let mut is_usual = true;
        for clip in clips {
            let Some((physics, kind)) = clip.physics().and_then(|own| Some((own, own.force()?)))
            else {
                continue;
            };
            // Тяжесть, которую поставили руками, заменяет обычную и там, где её клип уже кончился.
            is_usual &= kind != ForceKind::Gravity;
            if let Some(at) = seen_at(clip) {
                weather.blow(units, (clip, physics, kind), at);
            }
        }
        if is_usual {
            weather.gravity = [0.0, full::GRAVITY];
        }
        weather
    }

    fn blow(
        &mut self,
        units: Units,
        (clip, physics, kind): (&PlaybackClip, &Physics, ForceKind),
        at: Time,
    ) {
        let local = clip.local_time(at);
        let number = |knob| physics.number_at(knob, local);
        let strength = number(Knob::Strength) / 100.0;
        let look = clip.posed_look_at(at);
        let turn = (number(Knob::Direction) + look.style.rotation).to_radians();
        let toward = |speed: f32| [turn.cos() * speed, turn.sin() * speed];
        let add = |all: &mut [f32; 2], own: [f32; 2]| {
            all[0] += own[0];
            all[1] += own[1];
        };
        let (push, strength) = match kind {
            ForceKind::Gravity => {
                add(&mut self.gravity, toward(full::GRAVITY * strength));
                return;
            }
            ForceKind::Wind => {
                // По времени самого клипа: у второй половины разрезанного ветра порывы продолжаются, а не начинаются заново.
                let gust = gust_at(clip.source_time_at(at));
                let gust = 1.0 + number(Knob::Gusts) / 100.0 * gust;
                add(&mut self.wind, toward(full::WIND * strength * gust));
                return;
            }
            ForceKind::Vortex => (Push::Vortex, full::VORTEX * strength),
            ForceKind::Pull => (Push::Attract, full::PULL * strength),
            ForceKind::Push => (Push::Attract, -full::PULL * strength),
        };
        self.forces.push(Force {
            push,
            strength,
            place: units.point(look.middle),
            radius: units.length(number(Knob::Reach) * look.scale[1]),
            turn: 0.0,
        });
    }
}

/// Порывы ветра от минус единицы до единицы. Волны не кратны друг другу, поэтому узор не повторяется на глаз, а
/// в один и тот же момент ответ всегда один.
fn gust_at(own: Time) -> f32 {
    let seconds = own.as_secs_f64();
    let wave = |rate: f64, start: f64| (seconds * rate + start).sin();
    let sum = 0.5 * wave(1.3, 0.0) + 0.3 * wave(3.1, 1.7) + 0.2 * wave(7.3, 4.2);
    sum as f32
}
