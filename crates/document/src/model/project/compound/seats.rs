//! Дорожки для содержимого: составной клип и то, что из него достали, встают так, чтобы никого
//! не закрыть и самим не спрятаться.

use super::{Clip, ClipOpError, Project, Track};
use crate::model::creative::EffectStack;
use crate::model::ids::TrackId;
use crate::model::project::TrackKind;
use crate::model::sound_care::{Ducking, RoleChoice};
use crate::model::sound_mix::{Balance, TrackMix, Volume};
use crate::model::time::TimeRange;

/// Куда растёт стопка дорожек, когда на одной не помещается.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Growth {
    /// Верхняя картинка закрывает нижнюю.
    Up,
    /// Звук принято добавлять снизу.
    Down,
}

/// Видна ли дорожка и слышна ли: клип не должен попасть на дорожку с другим состоянием.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Presence {
    pub(super) visible: bool,
    pub(super) muted: bool,
    pub(super) mix: TrackMix,
    pub(super) effects: EffectStack,
}

impl Presence {
    pub(super) fn of(track: &Track) -> Self {
        Self {
            visible: track.visible,
            muted: track.muted,
            mix: track.mix,
            effects: track.effects.clone(),
        }
    }

    pub(super) const NORMAL: Self = Self {
        visible: true,
        muted: false,
        mix: TrackMix {
            volume: Volume::UNITY,
            balance: Balance::CENTER,
            solo: false,
            role: RoleChoice::Guessed,
            ducking: Ducking::OFF,
        },
        effects: EffectStack::EMPTY,
    };

    pub(super) fn with_solo(mut self, solo: bool) -> Self {
        self.mix.solo = solo;
        self
    }

    pub(super) fn with_ducking(mut self, ducking: Ducking) -> Self {
        self.mix.ducking = ducking;
        self
    }

    /// Дорожка составного клипа, который сам лежит на дорожке `outer`.
    pub(super) fn under(self, outer: &Self) -> Self {
        Self {
            visible: self.visible && outer.visible,
            muted: self.muted || outer.muted,
            mix: self.mix.through(outer.mix),
            effects: self.effects.followed_by(&outer.effects),
        }
    }
}

/// Что ищет место.
pub(super) struct Newcomers {
    pub(super) kind: TrackKind,
    pub(super) presence: Presence,
    /// Время, на которое дорожка обязана быть свободна.
    pub(super) span: TimeRange,
    /// Одни слои эффектов: их можно класть к другим слоям.
    pub(super) only_layers: bool,
    pub(super) suits_main_track: bool,
}

impl Newcomers {
    /// Один обычный клип на видимой и слышной дорожке.
    pub(super) const fn one_clip(kind: TrackKind, span: TimeRange) -> Self {
        Self {
            kind,
            presence: Presence::NORMAL,
            span,
            only_layers: false,
            suits_main_track: true,
        }
    }
}

impl Project {
    /// Годится ли дорожка целиком: она того же вида и состояния и свободна на всё время.
    pub(super) fn seats(&self, track: &Track, newcomers: &Newcomers) -> bool {
        track.kind == newcomers.kind
            && !track.locked
            && Presence::of(track) == newcomers.presence
            && track.is_free_at(newcomers.span)
            && (newcomers.only_layers || !track.holds_only_layers())
            && (!self.is_main_track(track.id) || newcomers.suits_main_track)
    }

    /// Соседняя дорожка со стороны роста, а если она не годится — новая рядом с `beside`.
    pub(super) fn seat_beside(
        &mut self,
        beside: TrackId,
        growth: Growth,
        newcomers: &Newcomers,
    ) -> Result<TrackId, ClipOpError> {
        let index = self
            .tracks()
            .iter()
            .position(|track| track.id == beside)
            .ok_or(ClipOpError::TrackNotFound)?;
        let (neighbour, new_index) = match growth {
            Growth::Up => (index.checked_sub(1), index),
            Growth::Down => (Some(index + 1), index + 1),
        };
        let neighbour = neighbour.and_then(|index| self.tracks().get(index));
        if let Some(track) = neighbour.filter(|track| self.seats(track, newcomers)) {
            return Ok(track.id);
        }
        Ok(self.add_seat(new_index, newcomers.kind, &newcomers.presence))
    }

    /// Новая дорожка на указанной строке списка.
    pub(super) fn add_seat(
        &mut self,
        index: usize,
        kind: TrackKind,
        presence: &Presence,
    ) -> TrackId {
        let name = self.next_track_name(kind);
        let id = self.ids.track();
        let mut track = Track::new(id, kind, &name);
        track.visible = presence.visible;
        track.muted = presence.muted;
        track.mix = presence.mix;
        track.effects = presence.effects.with_fresh_ids(&mut self.ids);
        self.tracks_mut().insert(index, track);
        id
    }
}

/// На главной дорожке клипы не накладываются, а слоям под ней менять нечего.
pub(super) fn suits_main_track(clips: &[Clip]) -> bool {
    let mut occupied_until = None;
    clips.iter().all(|clip| {
        let free = occupied_until.is_none_or(|until| until <= clip.start());
        occupied_until = Some(clip.end());
        free && !clip.is_adjustment()
    })
}
