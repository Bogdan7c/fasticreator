//! Настройки, к которым пришёл расчёт, и команды, которые к ним приводят.
//!
//! Хранят их не командами: пока считали, документ ушёл вперёд, и команды собирают по нынешнему. Чего в нём уже нет или что под замком, то пропускают, а
//! соседние настройки того же клипа остаются такими, какими их сделали.
use super::reach::{is_ducking_up_to_us, is_even_up_to_us};
use crate::editor::EditorCommand;
use crate::model::ids::{ClipId, TrackId};
use crate::model::project::{Project, TrackState};
use crate::model::sound_care::Ducking;
use crate::model::sound_mix::Volume;

/// Каждая фраза звучит с одной громкостью.
const FULLY_EVEN: f32 = 100.0;

/// Баланс, какой вышел.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// Голоса, которым звучать ровно.
    even: Vec<ClipId>,
    tracks: Vec<TrackBalance>,
    master: Option<Master>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TrackBalance {
    track: TrackId,
    volume: Volume,
    /// Уступает ли дорожка речи.
    gives_way: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Master {
    volume: Volume,
    ceiling: Volume,
}

impl Settings {
    pub(super) fn make_even(&mut self, clips: impl IntoIterator<Item = ClipId>) {
        self.even.extend(clips);
    }

    pub(super) fn place(&mut self, track: TrackId, volume: Volume, gives_way: bool) {
        self.tracks.push(TrackBalance {
            track,
            volume,
            gives_way,
        });
    }

    pub(super) fn set_master(&mut self, volume: Volume, ceiling: Volume) {
        self.master = Some(Master { volume, ceiling });
    }

    /// Команды для этого документа. Пусто — в нём всё уже стоит как надо.
    pub fn commands_for(&self, document: &Project) -> Vec<EditorCommand> {
        let even = self.even.iter().filter_map(|clip| {
            let track = document.track_of_clip(*clip)?;
            let own = track.clip(*clip)?;
            // Ползунок, который за это время тронули рукой, остаётся как есть.
            is_even_up_to_us(track, own).then(|| EditorCommand::SetClipVoiceCare {
                clip: *clip,
                care: own.voice_care().with_evenness(FULLY_EVEN),
            })
        });
        let tracks = self.tracks.iter().flat_map(|own| {
            let mix = document.track(own.track).map(|track| track.mix());
            let state = |state| EditorCommand::SetTrackState {
                track: own.track,
                state,
            };
            let volume = mix.filter(|mix| mix.volume != own.volume);
            let volume = volume.map(|_| state(TrackState::Volume(own.volume)));
            let ducking = mix.filter(|mix| own.gives_way && is_ducking_up_to_us(*mix));
            let ducking = ducking.map(|_| state(TrackState::Ducking(Ducking::USUAL)));
            volume.into_iter().chain(ducking)
        });
        let master = self.master.and_then(|master| {
            let before = document.project_settings();
            let audio = before.audio().with_master(master.volume);
            let after = before.with_audio(audio.with_ceiling(master.ceiling));
            let edits = after.edits_since(before);
            (!edits.is_empty()).then_some(EditorCommand::EditProjectSettings { edits })
        });
        even.chain(tracks).chain(master).collect()
    }
}
