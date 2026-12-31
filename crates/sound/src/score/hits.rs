//! Удары одного узла на своих отсчётах.
use super::{
    Strike,
    carried::Carrier,
    voices::{Ramp, Voice, Voices, near, seat},
};
use crate::{node::HitPort, wave::noise};
use std::{collections::HashSet, ops::Range};

/// Удар внутри блока. Удары идут по порядку: место в списке и есть их порядок, если отсчёт совпал. Тех, что
/// вытеснены на своём же отсчёте, здесь нет: их не слышно, и узнавать об этом узлу не нужно.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Отсчёт удара от начала блока; меньше нуля — удар был раньше и ещё звучит.
    pub offset: i32,
    /// Отсчёт, с которого удар уже не слышен.
    pub until: i32,
    /// Своё число у каждого удара: по нему звук ударов различается.
    pub seed: u32,
    pub strength: f32,
    /// Как удар стихает, уступив место новому.
    pub leaves: Ramp,
}

impl Hit {
    /// Сколько отсчётов прошло с удара. `None` — сейчас его не слышно.
    pub fn age(&self, frame: i32) -> Option<u32> {
        let is_heard = (self.offset..self.until).contains(&frame);
        is_heard.then(|| frame.wrapping_sub(self.offset).cast_unsigned())
    }

    /// Доля громкости, пока удар уступает место новому.
    pub fn fade(&self, frame: i32) -> f32 {
        match self.leaves.frames {
            0 => 1.0,
            _ => 1.0 - self.leaves.passed(frame),
        }
    }
}

/// Партитура ударов узла.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct HitPart {
    /// Номер удара — собственное число голоса.
    voices: Voices<u64>,
    /// Сколько отсчётов слышен любой удар; `None` — всегда.
    reach: Option<i64>,
    /// Длину назначает сам удар: она зависит от ручек, значение которых он запомнил.
    is_own_reach: bool,
    most: usize,
    fade: u32,
}

impl HitPart {
    pub(super) fn new(port: &HitPort, strikes: Vec<&Strike>, carrier: &Carrier<'_>) -> Self {
        let mut known = HashSet::new();
        // Сила, которая не число, звука не даёт, а повторный номер — тот же самый удар.
        let fresh = strikes
            .into_iter()
            .filter(|strike| strike.strength.is_finite() && known.insert(strike.id));
        let voices = fresh.map(|strike| {
            let frame = carrier.rate.frame_at(strike.at);
            let reach = carrier.reach(&port.reach, &port.keeps, frame);
            let own_end = ends(frame, reach);
            Voice {
                frame,
                own_end,
                until: own_end,
                displaced: None,
                seed: seed_of(strike.id),
                strength: strike.strength,
                carried: carrier.words(&port.carried, frame, |_| None),
                own: strike.id,
            }
        });
        let (most, fade) = (port.most as usize, carrier.frames(port.fade));
        Self {
            voices: seat(voices.collect(), most, fade),
            reach: carrier.reach(&port.reach, &[], 0),
            is_own_reach: port.reach.knobs().any(|knob| port.keeps.contains(&knob)),
            most,
            fade,
        }
    }

    /// Удары, которые начинаются на этих отсчётах.
    pub(super) fn began(&self, within: &Range<i64>) -> impl Iterator<Item = &Voice<u64>> {
        self.voices.began(within)
    }

    /// Сколько ударов слышно на этих отсчётах.
    pub(super) fn sounding(&self, first: i64, frames: u32) -> usize {
        self.voices.sounding(first, frames).count()
    }

    /// Дописывает удары, которые слышны в этих отсчётах, и числа, которые они несут.
    pub(super) fn collect(
        &self,
        first: i64,
        frames: u32,
        hits: &mut Vec<Hit>,
        words: &mut Vec<u32>,
    ) {
        for voice in self.voices.sounding(first, frames) {
            hits.push(Hit {
                offset: near(voice.frame - first),
                until: near(voice.until.saturating_sub(first)),
                seed: voice.seed,
                strength: voice.strength,
                leaves: Ramp::of(voice.displaced, first),
            });
            words.extend_from_slice(&voice.carried);
        }
    }

    /// Прозвучавшие удары остаются прежними, будущие берутся из новой партитуры. Удар, который уже прозвучал, второй
    /// раз не звучит, даже если его сдвинули вперёд.
    pub(super) fn after(&self, before: &Self, at: i64, kept_from: i64) -> Self {
        let struck = before.voices.all().iter();
        let struck = struck.filter(|voice| voice.frame < at && voice.until > kept_from);
        let struck: Vec<Voice<u64>> = struck
            .cloned()
            .map(|mut voice| {
                if !self.is_own_reach {
                    voice.own_end = ends(voice.frame, self.reach);
                }
                voice
            })
            .collect();
        let known: HashSet<u64> = struck.iter().map(|voice| voice.own).collect();
        let fresh = self.voices.all().iter();
        let fresh = fresh.filter(|voice| voice.frame >= at && !known.contains(&voice.own));
        let voices = struck.into_iter().chain(fresh.cloned()).collect();
        Self {
            voices: seat(voices, self.most, self.fade),
            ..self.clone()
        }
    }
}

pub(super) fn ends(frame: i64, reach: Option<i64>) -> i64 {
    reach.map_or(i64::MAX, |reach| frame.saturating_add(reach))
}

/// Своё число у каждого номера.
pub(super) fn seed_of(id: u64) -> u32 {
    let low = id as u32;
    let high = (id >> 32) as u32;
    noise(high, low).to_bits() ^ low.rotate_left(16) ^ high
}
