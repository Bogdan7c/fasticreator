//! Полный неизменяемый снимок монтажного смысла, без второго mutable Project.
//!
//! Валидированные Clip копируются как доменные значения: это сохраняет обе оси
//! scale, crop, все ключи и единственный evaluator Hold/Linear. Наружу доступны
//! только shared references, команд редактирования и interval-cache здесь нет.

mod equivalence;
mod source;

pub use source::{PlaybackSource, SnapshotError};
pub use track::PlaybackTrack;
pub mod track;

use crate::model::creative::Transition;
use crate::model::ids::MediaId;
use crate::model::project::{ClipContent, Project, TrackKind};
use crate::model::settings::ProjectSettings;
use crate::model::time::Time;
use std::collections::HashSet;

/// Owned runtime-план. Порядок дорожек внутри каждой ветви сохраняет порядок
/// документа; original layer order остаётся доступен даже после разделения ветвей.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackPlan {
    settings: ProjectSettings,
    duration: Time,
    sources: Vec<PlaybackSource>,
    visual: PlaybackBranch,
    audio: PlaybackBranch,
    transitions: Vec<Transition>,
}

/// Отдельная visual/audio ветвь, включая выключенные и пустые дорожки.
/// Активные queries фильтруют output, но сам snapshot сохраняет все дорожки.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaybackBranch {
    tracks: Vec<PlaybackTrack>,
}

impl PlaybackPlan {
    /// Read-only boundary: вызывается с `controller.document()`, не меняет
    /// revision/history/savepoint и не читает selection или файловую систему.
    pub fn snapshot(project: &Project) -> Result<Self, SnapshotError> {
        let sources = project
            .media_sources()
            .iter()
            .map(PlaybackSource::snapshot)
            .collect::<Result<Vec<_>, _>>()?;
        let mut visual = PlaybackBranch::default();
        let mut audio = PlaybackBranch::default();
        for (layer_order, track) in project.tracks().iter().enumerate() {
            let branch = match track.kind() {
                TrackKind::Video | TrackKind::Text => &mut visual,
                TrackKind::Audio => &mut audio,
            };
            branch
                .tracks
                .push(PlaybackTrack::snapshot(track, layer_order));
        }
        Ok(Self {
            settings: project.settings(),
            duration: project.content_duration(),
            sources,
            visual,
            audio,
            // Общий ordered список сохраняет также переходы audio-дорожек,
            // разрешённые моделью. Исполнитель маршрутизирует их по clip IDs.
            transitions: project.transitions().to_vec(),
        })
    }

    /// Геометрия, точный FPS, preview quality и настройки общего звука.
    pub fn settings(&self) -> ProjectSettings {
        self.settings
    }
    /// Полная длительность, включая скрытые/выключенные дорожки и gaps.
    pub fn duration(&self) -> Time {
        self.duration
    }
    /// Подтверждённые описания источников, включая пока неиспользуемые материалы.
    pub fn sources(&self) -> &[PlaybackSource] {
        &self.sources
    }
    /// Видео и текст в исходном порядке слоёв.
    pub fn visual(&self) -> &PlaybackBranch {
        &self.visual
    }
    /// Звуковые экземпляры, независимые от visual transport.
    pub fn audio(&self) -> &PlaybackBranch {
        &self.audio
    }
    /// Виден ли в момент `at` хоть один из материалов `media`.
    pub fn shows_any_of(&self, media: &HashSet<MediaId>, at: Time) -> bool {
        self.visual
            .tracks
            .iter()
            .filter(|track| track.contributes_to_output())
            .flat_map(PlaybackTrack::clips)
            .filter(|clip| clip.timeline().contains(at))
            .any(|clip| matches!(clip.content(), ClipContent::Media(id) if media.contains(id)))
    }
    /// Переходы с устойчивыми IDs, параметрами и исходным порядком.
    pub fn transitions(&self) -> &[Transition] {
        &self.transitions
    }
}

impl PlaybackBranch {
    /// Read-only дорожки; их клипы остаются отдельными instances по ClipId.
    pub fn tracks(&self) -> &[PlaybackTrack] {
        &self.tracks
    }
}

#[cfg(test)]
mod tests;
