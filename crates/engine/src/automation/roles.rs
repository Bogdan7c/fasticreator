//! Догадка, чем занята дорожка: говорят на ней, играет музыка или это отдельные звуки.
use super::heard_tracks;
use super::hearing::{Hearing, Sources};
use crate::model::ids::{CompoundId, TrackId};
use crate::model::project::ClipContent;
use crate::model::sound_care::{RoleChoice, SoundRole};
use crate::model::time::Time;
use crate::plan::{MontagePlan, PlaybackPlan, PlaybackSource, PlaybackTrack, track::PlaybackClip};
use std::collections::{HashMap, HashSet};

/// Файл короче этого — отдельный звук: щелчок, свист, удар.
const LONGEST_EFFECT_SECONDS: f64 = 4.0;

/// Чем занята дорожка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Occupation {
    /// `None` — на ней ничего не звучит.
    Known(Option<SoundRole>),
    /// Не всё на ней ещё прослушано: это догадка по одному виду файлов, и услышанное её может опровергнуть.
    Unheard(Option<SoundRole>),
}

impl Occupation {
    pub const fn role(self) -> Option<SoundRole> {
        match self {
            Self::Known(role) | Self::Unheard(role) => role,
        }
    }
}

/// Чем заняты дорожки, без самих кривых громкости: их считать дольше.
pub struct TrackRoles {
    roles: HashMap<TrackId, SoundRole>,
    unheard: HashSet<TrackId>,
}

impl TrackRoles {
    pub fn of(plan: &PlaybackPlan, hearing: &Hearing) -> Self {
        let sources = Sources::new(plan, hearing);
        let tracks = plan.montage().audio().tracks().iter();
        let unheard = tracks.filter(|track| is_unheard(plan, &sources, track));
        Self {
            roles: of_every_track(plan, &sources),
            unheard: unheard.map(PlaybackTrack::id).collect(),
        }
    }

    /// О дорожке главного монтажа.
    pub fn of_track(&self, track: TrackId) -> Occupation {
        let role = self.roles.get(&track).copied();
        if self.unheard.contains(&track) {
            Occupation::Unheard(role)
        } else {
            Occupation::Known(role)
        }
    }
}

/// Может ли догадка о дорожке ещё измениться, когда её дослушают.
fn is_unheard(plan: &PlaybackPlan, sources: &Sources<'_>, track: &PlaybackTrack) -> bool {
    if matches!(track.mix().role, RoleChoice::Chosen(_)) {
        return false;
    }
    track.clips().iter().any(|clip| match clip.content() {
        ClipContent::Compound(compound) => plan.compound(*compound).is_some_and(|montage| {
            heard_tracks(montage).any(|track| is_unheard(plan, sources, track))
        }),
        _ => {
            // О коротком файле и так понятно, что это отдельный звук.
            let source = sources.of_sound(clip).filter(|own| !is_short(own));
            source.is_some() && sources.heard(clip).is_none()
        }
    })
}

fn is_short(source: &PlaybackSource) -> bool {
    source.duration().as_secs_f64() < LONGEST_EFFECT_SECONDS
}

/// Занятие каждой звуковой дорожки проекта, на которой что-то лежит или занятие выбрано рукой.
pub(super) fn of_every_track(
    plan: &PlaybackPlan,
    sources: &Sources<'_>,
) -> HashMap<TrackId, SoundRole> {
    let mut guess = Guess {
        plan,
        sources,
        compounds: HashMap::new(),
    };
    plan.every_montage()
        .flat_map(|montage| montage.audio().tracks())
        .filter_map(|track| Some((track.id(), guess.track(track)?)))
        .collect()
}

struct Guess<'a> {
    plan: &'a PlaybackPlan,
    sources: &'a Sources<'a>,
    compounds: HashMap<CompoundId, Option<SoundRole>>,
}

impl Guess<'_> {
    fn track(&mut self, track: &PlaybackTrack) -> Option<SoundRole> {
        match track.mix().role {
            RoleChoice::Chosen(role) => Some(role),
            // Дорожка занята тем, что звучит на ней дольше всего.
            RoleChoice::Guessed => longest(track.clips().iter().filter_map(|clip| {
                let role = self.clip(clip)?;
                Some((role, clip.timeline().duration()))
            })),
        }
    }

    fn clip(&mut self, clip: &PlaybackClip) -> Option<SoundRole> {
        match clip.content() {
            ClipContent::Media(_) => {
                let source = self.sources.of_sound(clip)?;
                if is_short(source) {
                    return Some(SoundRole::Effects);
                }
                let heard = self.sources.heard(clip);
                let speech = heard.and_then(|heard| heard.sounds_like_speech());
                Some(match (speech, source.streams().video) {
                    (Some(true), _) | (None, true) => SoundRole::Voice,
                    // Сплошной звук камеры — это шум места, а не музыка.
                    (Some(false), true) => SoundRole::Effects,
                    (_, false) => SoundRole::Music,
                })
            }
            ClipContent::Compound(compound) => self.compound(*compound),
            // Ноты — музыка, а ответ на удары — такой же звук предмета, как и его собственный.
            ClipContent::Instrument(own) => Some(match own.hits() {
                Some(_) => SoundRole::Effects,
                None => SoundRole::Music,
            }),
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Force => None,
        }
    }

    /// Составной клип, внутри которого говорят, — это голос: музыка под ним должна уступать.
    fn compound(&mut self, compound: CompoundId) -> Option<SoundRole> {
        if let Some(known) = self.compounds.get(&compound) {
            return *known;
        }
        let montage: &MontagePlan = self.plan.compound(compound)?;
        let mut roles = Vec::new();
        for track in heard_tracks(montage) {
            if let Some(role) = self.track(track) {
                let lengths = track.clips().iter().map(|clip| clip.timeline().duration());
                let length = lengths.fold(Time::ZERO, plus);
                roles.push((role, length));
            }
        }
        let speaks = roles.iter().any(|(role, _)| *role == SoundRole::Voice);
        let role = if speaks {
            Some(SoundRole::Voice)
        } else {
            longest(roles.into_iter())
        };
        self.compounds.insert(compound, role);
        role
    }
}

fn plus(total: Time, length: Time) -> Time {
    Time::from_ticks(total.ticks().saturating_add(length.ticks()))
}

/// Занятие, на которое приходится больше всего времени.
fn longest(roles: impl Iterator<Item = (SoundRole, Time)>) -> Option<SoundRole> {
    let mut totals = SoundRole::ALL.map(|role| (role, Time::ZERO));
    for (role, length) in roles {
        for (known, total) in &mut totals {
            if *known == role {
                *total = plus(*total, length);
            }
        }
    }
    totals
        .into_iter()
        .filter(|(_, total)| *total > Time::ZERO)
        // Поровну — выигрывает стоящее раньше: голос важнее музыки, музыка важнее звуков.
        .reduce(|best, next| if next.1 > best.1 { next } else { best })
        .map(|(role, _)| role)
}
