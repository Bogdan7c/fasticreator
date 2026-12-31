//! Звук ударов: у падающего клипа каждый удар слышен, а сильный — громче.
use super::{Materials, PlaybackPlan, falls::OneWorld, music, to_media_range, to_media_time};
use crate::{
    model::{
        ids::{ClipId, MediaId},
        physics::{Physics, PhysicsKnob, Strike},
        time::{TICKS_PER_SECOND, Time},
    },
    plan::{MontagePlan, track::PlaybackClip},
};
use media_engine::{
    time::{MediaRange, MediaTime},
    timeline::{
        AudioClip, Echo, Effects, FrameFill, Material, MediaSegment, Moment, Pace, Pitch,
        PlaybackSpeed, Retouch, RingsFor, StyleSource, VisualStyle,
    },
};
use std::{collections::HashSet, sync::Arc};

/// Удары ближе этого друг к другу ухо слышит как один: из них звучит самый сильный.
const TOGETHER: Time = Time::from_ticks(TICKS_PER_SECOND / 40);

/// Звуки всех ударов монтажа. `height` — над всеми звуковыми дорожками: слои звука их не меняют.
pub(super) fn knocks(
    montage: &MontagePlan,
    materials: &Materials<'_>,
    height: usize,
) -> Vec<AudioClip> {
    let mut knocks = Vec::new();
    for clip in shown(montage) {
        let Some((physics, media)) = clip.physics().and_then(|own| Some((own, own.sound()?)))
        else {
            continue;
        };
        let Some(sound) = Sound::of(materials, media) else {
            continue;
        };
        for (number, strike) in audible(clip, materials.hurries).iter().enumerate() {
            knocks.extend(sound.at(strike, volume_of(physics), (clip, number), height));
        }
    }
    knocks
}

/// Чьи удары обязаны были прозвучать, даже если ни одного ещё нет.
pub(super) fn echoes(
    montage: &MontagePlan,
    materials: &Materials<'_>,
    world: &OneWorld,
) -> impl Iterator<Item = Echo> {
    let height = montage.audio().tracks().len();
    shown(montage).filter_map(move |clip| {
        let sound = Sound::of(materials, clip.physics()?.sound()?)?;
        // Удар, который слился с прежним, звучит с его места.
        let rings = to_media_time(sound.length).saturating_add(to_media_time(TOGETHER));
        let strikes = to_media_range(clip.timeline());
        Some(Echo {
            height,
            reckoning: world.of(clip.bodies())?,
            strikes,
            rings: Arc::new(RingsFor(rings)),
            heard: MediaRange::new(strikes.start, strikes.end.saturating_add(rings)),
        })
    })
}

/// Клипы, которые видно: предмет скрытой дорожки не стучит.
fn shown(montage: &MontagePlan) -> impl Iterator<Item = &PlaybackClip> {
    let tracks = montage.visual().tracks().iter();
    tracks
        .filter(|track| track.contributes_to_output())
        .flat_map(|track| track.clips())
        .filter(|clip| clip.enabled())
}

/// Те из клипов `wanted`, чьи столкновения слышны.
pub(super) fn struck<'a>(
    montage: &'a MontagePlan,
    wanted: &'a [ClipId],
) -> impl Iterator<Item = &'a PlaybackClip> {
    shown(montage).filter(|clip| clip.physics().is_some() && wanted.contains(&clip.id()))
}

/// Ждут ли звуки расчёта, который ещё идёт. Окну ждать нельзя: оно соберёт монтаж ещё раз, когда удары досчитаются.
pub(super) fn awaits(plan: &PlaybackPlan) -> bool {
    plan.every_montage().any(|montage| {
        let listened: HashSet<ClipId> = music::listened(montage).collect();
        montage.clips().any(|clip| {
            let sounds = clip.physics().is_some_and(|own| own.sound().is_some());
            (sounds || listened.contains(&clip.id())) && clip.is_still_falling()
        })
    })
}

fn volume_of(physics: &Physics) -> f32 {
    physics.number_at(PhysicsKnob::HitVolume, Time::ZERO) / 100.0
}

/// Удары клипа, которые слышно, по порядку. Из слившихся остаётся самый сильный.
pub(super) fn audible(clip: &PlaybackClip, hurries: bool) -> Vec<Strike> {
    let least = clip.physics().map_or(0.0, |physics| {
        physics.number_at(PhysicsKnob::HitLeast, Time::ZERO) / 100.0
    });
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
            tail: MediaTime::ZERO,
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

/// Отметка таких номеров и сколько бит в них отдано номеру удара.
const OWN: u64 = 1 << 63;
const NUMBERS: u32 = 20;

/// Номер, которого нет ни у одного клипа документа: свои номера он раздаёт подряд от единицы.
pub(super) const fn id_of(clip: u64, number: usize) -> u64 {
    OWN | clip << NUMBERS | number as u64
}

/// Чей это удар и какой по счёту. `None` — номер обычный.
pub(crate) const fn origin_of(id: u64) -> Option<(ClipId, u64)> {
    if id & OWN == 0 {
        return None;
    }
    let clip = ClipId::from_value((id & !OWN) >> NUMBERS);
    Some((clip, id & ((1 << NUMBERS) - 1)))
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
