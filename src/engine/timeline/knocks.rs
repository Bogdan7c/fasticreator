//! Звук ударов: у падающего клипа каждый удар слышен, а сильный — громче.
use super::{Materials, PlaybackPlan, to_media_time};
use crate::{
    engine::plan::{MontagePlan, track::PlaybackClip},
    model::{
        ids::MediaId,
        physics::{Physics, PhysicsKnob, Strike},
        time::{TICKS_PER_SECOND, Time},
    },
};
use media_engine::{
    time::{MediaRange, MediaTime},
    timeline::{
        AudioClip, Effects, FrameFill, Material, MediaSegment, Moment, Pace, Pitch, PlaybackSpeed,
        Retouch, StyleSource, VisualStyle,
    },
};
use std::sync::Arc;

/// Удары ближе этого друг к другу ухо слышит как один: из них звучит самый сильный.
const TOGETHER: Time = Time::from_ticks(TICKS_PER_SECOND / 40);

/// Звуки всех ударов монтажа. `height` — над всеми звуковыми дорожками: слои звука их не меняют.
pub(super) fn knocks(
    montage: &MontagePlan,
    materials: &Materials<'_>,
    height: usize,
) -> Vec<AudioClip> {
    let tracks = montage.visual().tracks().iter();
    let clips = tracks
        .filter(|track| track.contributes_to_output())
        .flat_map(|track| track.clips())
        .filter(|clip| clip.enabled());
    let mut knocks = Vec::new();
    for clip in clips {
        let Some((physics, media)) = clip.physics().and_then(|own| Some((own, own.sound()?)))
        else {
            continue;
        };
        let Some(sound) = Sound::of(materials, media) else {
            continue;
        };
        let least = physics.number_at(PhysicsKnob::HitLeast, Time::ZERO) / 100.0;
        for (number, strike) in heard(clip, materials.hurries, least).iter().enumerate() {
            knocks.extend(sound.at(strike, volume_of(physics), (clip, number), height));
        }
    }
    knocks
}

/// Ждут ли звуки расчёта, который ещё идёт. Окну ждать нельзя: оно соберёт монтаж ещё раз, когда удары досчитаются.
pub(super) fn awaits(plan: &PlaybackPlan) -> bool {
    let mut clips = plan.every_montage().flat_map(MontagePlan::clips);
    clips.any(|clip| {
        let sounds = clip.physics().is_some_and(|own| own.sound().is_some());
        sounds && clip.is_still_falling()
    })
}

fn volume_of(physics: &Physics) -> f32 {
    physics.number_at(PhysicsKnob::HitVolume, Time::ZERO) / 100.0
}

/// Удары, которые слышно. Из слившихся остаётся самый сильный.
fn heard(clip: &PlaybackClip, hurries: bool, least: f32) -> Vec<Strike> {
    let strikes = if hurries {
        clip.known_strikes()
    } else {
        clip.strikes_of(&[clip.id()], clip.timeline())
    };
    let mut heard: Vec<Strike> = Vec::new();
    for strike in strikes {
        if strike.force < least {
            continue;
        }
        match heard.last_mut() {
            Some(last) if strike.at.ticks() - last.at.ticks() < TOGETHER.ticks() => {
                if strike.effect() > last.effect() {
                    (last.force, last.share) = (strike.force, strike.share);
                }
            }
            _ => heard.push(strike),
        }
    }
    heard
}

struct Sound<'a> {
    material: Material,
    materials: &'a Materials<'a>,
    media: MediaId,
    length: Time,
}

impl<'a> Sound<'a> {
    fn of(materials: &'a Materials<'a>, media: MediaId) -> Option<Self> {
        let file = materials.files.get(&media)?;
        let mut sources = materials.plan.sources().iter();
        let source = sources.find(|source| source.resolved().media() == media)?;
        Some(Self {
            material: Material::File(file.path.clone()),
            length: source.duration(),
            materials,
            media,
        })
    }

    fn at(
        &self,
        strike: &Strike,
        volume: f32,
        (clip, number): (&PlaybackClip, usize),
        height: usize,
    ) -> Option<AudioClip> {
        // Звук, который не успел доиграть, у конца клипа не обрывается: предмет исчез, а звон остался.
        let start = to_media_time(strike.at);
        let end = Time::from_ticks(strike.at.ticks().checked_add(self.length.ticks())?);
        let file = self.materials.files.get(&self.media)?;
        Some(AudioClip {
            id: id_of(clip.id().value(), number),
            height,
            range: MediaRange::new(start, to_media_time(end)),
            segment: MediaSegment {
                material: self.material.clone(),
                profile: file.color.profile(),
                retouch: Box::new(Retouch::default()),
                source_start: MediaTime::ZERO,
                pace: Pace::Steady(PlaybackSpeed {
                    numerator: 1,
                    denominator: 1,
                }),
                pitch: Pitch::Keep,
                frames: FrameFill::Repeat,
                parts: None,
            },
            cleaning: None,
            // Громче самого сильного обычного удара звук не делают: он бы захрипел.
            style: Arc::new(Loudness(strike.effect().min(1.0) * volume)),
            effects: Effects::default(),
            fade_in: MediaTime::ZERO,
            fade_out: MediaTime::ZERO,
        })
    }
}

/// Номер, которого нет ни у одного клипа документа: свои номера он раздаёт подряд от единицы.
const fn id_of(clip: u64, number: usize) -> u64 {
    const OWN: u64 = 1 << 63;
    OWN | clip << 20 | number as u64
}

/// Одна и та же громкость от начала до конца.
#[derive(Debug)]
struct Loudness(f32);

impl StyleSource for Loudness {
    fn visual_at(&self, _: Moment<'_>) -> VisualStyle {
        VisualStyle::default()
    }

    fn gain_at(&self, _: MediaTime) -> f32 {
        self.0
    }
}
