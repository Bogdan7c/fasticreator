//! Что баланс в этом монтаже поставит, а что оставит, каким оно есть.
//!
//! Отвечает на это одно место. По нему баланс и ставит громкости, и говорит заранее, что заменит: назови он лишнее, нужное дело остановили бы зря, а назови не всё — поставленное рукой
//! пропало бы молча.
use crate::automation::{Occupation, TrackRoles};
use crate::model::ids::{ClipId, TrackId};
use crate::model::project::{Clip, Project, Track, TrackKind};
use crate::model::sound_care::SoundRole;
use crate::model::sound_mix::TrackMix;

/// Поставит ли баланс это своё.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// Оставит, каким оно есть.
    Leaves,
    /// Файлы ещё не слушали, и чем занята дорожка, неизвестно: может и поставить.
    MaySet,
    Sets,
}

/// Звуковая дорожка главного монтажа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackReach {
    pub track: TrackId,
    /// Чем она занята, насколько это уже слышно.
    pub(super) role: Option<SoundRole>,
    pub volume: Reach,
    pub ducking: Reach,
}

/// Ответ обо всём монтаже. Громкость и потолок общего выхода баланс ставит всегда.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reached {
    pub tracks: Vec<TrackReach>,
    /// Ровность каждого клипа с голосом.
    pub voices: Vec<(ClipId, Reach)>,
}

impl Reached {
    /// Соло здесь не спрашивают: его включают, чтобы послушать одну дорожку, а ровняется весь ролик.
    pub fn in_montage(document: &Project, roles: &TrackRoles) -> Self {
        Self::by(document, |track| roles.of_track(track))
    }

    pub(super) fn by(document: &Project, occupied: impl Fn(TrackId) -> Occupation) -> Self {
        let sounding = document.tracks().iter();
        let sounding = sounding.filter(|track| track.kind() == TrackKind::Audio);
        let mut tracks: Vec<_> = sounding
            .map(|track| {
                let occupied = occupied(track.id());
                TrackReach {
                    track: track.id(),
                    role: occupied.role(),
                    volume: placed(track, occupied),
                    ducking: ducked(track.mix(), occupied),
                }
            })
            .collect();
        // Без голоса музыке не под чем лежать: хватит громкости всего ролика.
        let spoken = tracks.iter().filter(|own| own.volume > Reach::Leaves);
        let spoken = spoken.map(|own| is(occupied(own.track), SoundRole::Voice));
        let spoken = spoken.max().unwrap_or(Reach::Leaves);
        for own in &mut tracks {
            own.volume = own.volume.min(spoken);
            own.ducking = own.ducking.min(own.volume);
        }
        let voices = document.tracks().iter().flat_map(|track| {
            let speaks = is(occupied(track.id()), SoundRole::Voice);
            let clips = track.clips().iter().filter(|clip| clip.has_own_voice());
            clips.map(move |clip| {
                let is_ours = is_even_up_to_us(track, clip);
                (clip.id(), if is_ours { speaks } else { Reach::Leaves })
            })
        });
        let voices = voices.collect();
        Self { tracks, voices }
    }
}

/// Ползунок, который уже двигали рукой, остаётся как есть, а закрытую дорожку не трогают.
pub(super) fn is_even_up_to_us(track: &Track, clip: &Clip) -> bool {
    !track.locked() && !clip.voice_care().is_even_needed()
}

/// Насколько дорожка уступает речи, решает рука: баланс только включает это, если оно выключено.
pub(super) fn is_ducking_up_to_us(mix: TrackMix) -> bool {
    !mix.ducking.is_on()
}

/// Ставят голос и музыку, которые слышно. Звуки не трогают: удар и шорох и должны различаться по громкости.
fn placed(track: &Track, occupied: Occupation) -> Reach {
    if track.muted() || track.mix().volume.is_silent() {
        return Reach::Leaves;
    }
    is(occupied, SoundRole::Voice).max(is(occupied, SoundRole::Music))
}

fn ducked(mix: TrackMix, occupied: Occupation) -> Reach {
    if is_ducking_up_to_us(mix) {
        is(occupied, SoundRole::Music)
    } else {
        Reach::Leaves
    }
}

fn is(occupied: Occupation, role: SoundRole) -> Reach {
    match occupied {
        Occupation::Known(own) if own == Some(role) => Reach::Sets,
        Occupation::Known(_) => Reach::Leaves,
        Occupation::Unheard(_) => Reach::MaySet,
    }
}
