//! Полный неизменяемый снимок монтажного смысла, без второго mutable Project.
//!
//! Валидированные Clip копируются как доменные значения: это сохраняет обе оси
//! scale, crop, все ключи и единственный evaluator Hold/Linear. Наружу доступны
//! только shared references, команд редактирования и interval-cache здесь нет.

mod equivalence;
pub mod particle;
mod source;
mod wardrobe;

pub use source::{PlaybackSource, SnapshotError};
pub use track::PlaybackTrack;
pub mod track;

use crate::model::creative::Transition;
use crate::model::ids::{CompoundId, MediaId};
use crate::model::project::{ClipContent, MontageView, Project, SequenceId, TrackKind};
use crate::model::settings::{FrameSize, ProjectSettings};
use crate::model::time::Time;
use media_engine::timeline::AfterEnd;
use std::collections::{BTreeMap, HashSet};
use track::PlaybackClip;
use wardrobe::Surroundings;

/// Owned runtime-план открытого монтажа вместе со всем, что в него вложено.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackPlan {
    settings: ProjectSettings,
    sources: Vec<PlaybackSource>,
    montage: MontagePlan,
    /// Содержимое составных клипов, до которых можно дойти из открытого монтажа. Каждый лежит
    /// здесь один раз, сколько бы копий его ни показывало.
    compounds: BTreeMap<CompoundId, MontagePlan>,
}

/// Один монтаж: дорожки и переходы. Порядок дорожек внутри каждой ветви сохраняет порядок
/// документа; original layer order остаётся доступен даже после разделения ветвей.
#[derive(Debug, Clone, PartialEq)]
pub struct MontagePlan {
    duration: Time,
    /// Кадр, в котором лежат клипы, когда монтаж вложен в другой. `None` — монтажа нет.
    frame: Option<FrameSize>,
    /// Что видно в клипе, который длиннее этого монтажа.
    after_end: AfterEnd,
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
        let montage = project
            .montage(project.open_sequence())
            .map(|montage| MontagePlan::snapshot(project, &montage, &Surroundings::default()))
            .unwrap_or_default();
        let mut compounds = BTreeMap::new();
        let mut pending = montage.compounds();
        while let Some(id) = pending.pop() {
            if compounds.contains_key(&id) {
                continue;
            }
            // Ссылку на несуществующий составной клип документ не допускает.
            let inside = project.measured_for(id);
            if let Some(view) = inside.montage(SequenceId::Compound(id)) {
                let inner = MontagePlan::snapshot(&inside, &view, &Surroundings::default());
                pending.extend(inner.compounds());
                compounds.insert(id, inner);
            }
        }
        Ok(Self {
            settings: project.settings(),
            sources,
            montage,
            compounds,
        })
    }

    /// Геометрия, точный FPS, preview quality и настройки общего звука.
    pub fn settings(&self) -> ProjectSettings {
        self.settings
    }
    /// Полная длительность, включая скрытые/выключенные дорожки и gaps.
    pub fn duration(&self) -> Time {
        self.montage.duration
    }
    /// Подтверждённые описания источников, включая пока неиспользуемые материалы.
    pub fn sources(&self) -> &[PlaybackSource] {
        &self.sources
    }
    pub fn montage(&self) -> &MontagePlan {
        &self.montage
    }
    pub fn compound(&self, id: CompoundId) -> Option<&MontagePlan> {
        self.compounds.get(&id)
    }
    /// Содержимое составного клипа, каким его видит эта копия.
    pub fn inside_of<'a>(&'a self, clip: &'a PlaybackClip) -> Option<&'a MontagePlan> {
        match clip.content() {
            ClipContent::Compound(id) => clip.dressed().or_else(|| self.compound(*id)),
            _ => None,
        }
    }
    /// Открытый монтаж и всё, что в него вложено.
    pub fn every_montage(&self) -> impl Iterator<Item = &MontagePlan> {
        let shared = std::iter::once(&self.montage).chain(self.compounds.values());
        shared.flat_map(MontagePlan::with_dressed)
    }
    /// Виден ли в момент `at` хоть один из материалов `media`, пусть и внутри составного клипа.
    pub fn shows_any_of(&self, media: &HashSet<MediaId>, at: Time) -> bool {
        self.montage_shows(&self.montage, media, at)
    }

    fn montage_shows(&self, montage: &MontagePlan, media: &HashSet<MediaId>, at: Time) -> bool {
        montage
            .visual
            .tracks
            .iter()
            .filter(|track| track.contributes_to_output())
            .flat_map(PlaybackTrack::clips)
            .filter(|clip| clip.timeline().contains(at))
            .any(|clip| match clip.content() {
                ClipContent::Media(id) => media.contains(id),
                ClipContent::Compound(_) => self
                    .inside_of(clip)
                    .is_some_and(|inner| self.montage_shows(inner, media, clip.source_time_at(at))),
                ClipContent::Simulation(simulation) => {
                    simulation.media().is_some_and(|id| media.contains(&id))
                }
                ClipContent::Text { .. }
                | ClipContent::Shape(_)
                | ClipContent::Adjustment
                | ClipContent::Group { .. } => false,
            })
    }
}

impl MontagePlan {
    /// `around` — копия графики, внутри которой этот монтаж лежит.
    fn snapshot(project: &Project, montage: &MontageView, around: &Surroundings) -> Self {
        let mut visual = PlaybackBranch::default();
        let mut audio = PlaybackBranch::default();
        for (layer_order, track) in montage.tracks().iter().enumerate() {
            let branch = match track.kind() {
                TrackKind::Video | TrackKind::Text => &mut visual,
                TrackKind::Audio => &mut audio,
            };
            branch.tracks.push(PlaybackTrack::snapshot(
                project,
                track,
                layer_order,
                montage.tracks(),
                around,
            ));
        }
        Self {
            duration: montage.duration(),
            frame: Some(project.settings().material_frame()),
            after_end: if project.are_drawn(montage.clips()) {
                AfterEnd::LastFrame
            } else {
                AfterEnd::Empty
            },
            visual,
            audio,
            // Общий ordered список сохраняет также переходы audio-дорожек,
            // разрешённые моделью. Исполнитель маршрутизирует их по clip IDs.
            transitions: montage.transitions().to_vec(),
        }
    }

    pub const fn duration(&self) -> Time {
        self.duration
    }
    pub const fn frame(&self) -> Option<FrameSize> {
        self.frame
    }
    pub const fn visual(&self) -> &PlaybackBranch {
        &self.visual
    }
    pub const fn audio(&self) -> &PlaybackBranch {
        &self.audio
    }
    pub const fn after_end(&self) -> AfterEnd {
        self.after_end
    }
    pub fn transitions(&self) -> &[Transition] {
        &self.transitions
    }

    /// Этот монтаж и собственное содержимое копий, которые в нём лежат.
    fn with_dressed(&self) -> Vec<&Self> {
        let own = self.clips().filter_map(PlaybackClip::dressed);
        let own = own.flat_map(Self::with_dressed);
        std::iter::once(self).chain(own).collect()
    }

    pub fn clips(&self) -> impl Iterator<Item = &PlaybackClip> {
        let tracks = self.visual.tracks.iter().chain(&self.audio.tracks);
        tracks.flat_map(PlaybackTrack::clips)
    }

    /// Составные клипы, общее содержимое которых нужно этому монтажу. Копия со своими значениями берёт
    /// вместо него собственное, а оно — свои.
    pub(in crate::engine) fn compounds(&self) -> Vec<CompoundId> {
        self.clips()
            .flat_map(|clip| match (clip.content(), clip.dressed()) {
                (_, Some(own)) => own.compounds(),
                (ClipContent::Compound(id), None) => vec![*id],
                _ => Vec::new(),
            })
            .collect()
    }
}

impl Default for MontagePlan {
    fn default() -> Self {
        Self {
            duration: Time::ZERO,
            frame: None,
            after_end: AfterEnd::Empty,
            visual: PlaybackBranch::default(),
            audio: PlaybackBranch::default(),
            transitions: Vec::new(),
        }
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
