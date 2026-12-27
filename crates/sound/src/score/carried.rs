//! Числа, которые удар или нота несут с собой весь свой век.
//!
//! Одни — значения ручек узла на первом отсчёте голоса: атака, расстройка, длина спада. Менять их под звучащим голосом
//! нельзя, его волна порвалась бы. Другие — свойства самой ноты. В таблицу шейдера они уходят словами по 32 бита.
use super::track::{Track, knob_value};
use crate::{
    node::{Carried, Extent, Lasting, Length, signal},
    time::SampleRate,
    wave::Phase,
};
use property::{Id, Knob};

/// Кривые узла, по которым голоса запоминают свои числа.
pub(super) struct Carrier<'a> {
    pub(super) rate: SampleRate,
    pub(super) quiet: f32,
    /// Ручки узла и их кривые: порядок у них один.
    pub(super) knobs: &'a [Id],
    pub(super) tracks: &'a [Track],
}

impl Carrier<'_> {
    fn track(&self, knob: Id) -> Option<&Track> {
        let at = self.knobs.iter().position(|known| *known == knob)?;
        self.tracks.get(at)
    }

    /// Значение ручки, которое голос запомнил на своём первом отсчёте.
    fn kept(&self, knob: Id, frame: i64) -> f32 {
        self.track(knob).map_or(0.0, |track| track.value_at(frame))
    }

    fn peak(&self, knob: Id) -> f32 {
        self.track(knob).map_or(0.0, Track::peak)
    }

    pub(super) fn frames(&self, length: Length) -> u32 {
        u32::try_from(length.frames(self.rate)).unwrap_or(u32::MAX)
    }

    /// Сколько отсчётов слышен голос, начавшийся на `frame`; `None` — всегда. Ручку, которой голос не запомнил, считают
    /// по её наибольшему значению.
    pub(super) fn reach(&self, extent: &Extent, keeps: &[Id], frame: i64) -> Option<i64> {
        let value = |knob: Id| {
            if keeps.contains(&knob) {
                self.kept(knob, frame)
            } else {
                self.peak(knob)
            }
        };
        match extent.lasting(self.rate, &value, self.quiet) {
            Lasting::Frames(frames) => Some(i64::try_from(frames).unwrap_or(i64::MAX)),
            Lasting::Endless => None,
        }
    }

    /// Слова голоса. `expressed` — свойства самой ноты в их единицах; чего она не назвала, то стоит на заводском.
    pub(super) fn words(
        &self,
        carried: &[Carried],
        frame: i64,
        expressed: impl Fn(Id) -> Option<f32>,
    ) -> Box<[u32]> {
        let mut words = Vec::with_capacity(carried.len());
        for number in carried {
            let value = match &number.expression {
                Some(knob) => expression(knob, expressed(knob.id())),
                None => self.kept(number.id, frame),
            };
            words.push(value.to_bits());
            if number.has_phase {
                let step = f64::from(value) / f64::from(self.rate.hertz());
                words.push(Phase::step(step).0);
            }
        }
        words.into()
    }
}

/// Свойство ноты в том виде, в каком его ждёт шейдер.
pub(super) fn expression(knob: &Knob, value: Option<f32>) -> f32 {
    let told = value.and_then(|value| signal(knob, &knob_value(knob, value)));
    told.unwrap_or_else(|| crate::node::factory_signal(knob))
}
