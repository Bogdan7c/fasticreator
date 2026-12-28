//! Сравнение output-смысла отдельно от полного снимка для диагностики.
//! Подписи, link-группы монтажа и неиспользуемая библиотека не меняют playback.
use super::{MontagePlan, PlaybackBranch, PlaybackPlan, track::PlaybackClip};
use crate::model::{ids::MediaId, project::ClipContent, sound_mix::TrackMix};
use std::collections::{BTreeMap, BTreeSet};

impl PlaybackPlan {
    /// Read-only boundary для документных переходов. Не меняет plan, clocks,
    /// leases или историю; полные metadata остаются в исходном snapshot.
    pub fn has_same_playback_as(&self, other: &Self) -> bool {
        if self.settings() != other.settings()
            || !self.montage().has_same_playback_as(other.montage())
            || self.compounds.len() != other.compounds.len()
            || !self.compounds.iter().zip(&other.compounds).all(
                |((id, inner), (other_id, other))| {
                    id == other_id && inner.has_same_playback_as(other)
                },
            )
        {
            return false;
        }
        // Индекс строится один раз на переход, а не линейным поиском для
        // каждого media instance: большая библиотека не даёт quadratic cost.
        let sources: BTreeMap<_, _> = self
            .sources()
            .iter()
            .map(|source| (source.resolved().media(), source))
            .collect();
        let other_sources: BTreeMap<_, _> = other
            .sources()
            .iter()
            .map(|source| (source.resolved().media(), source))
            .collect();
        self.used_sources().into_iter().all(|media| {
            let source = sources.get(&media);
            let other_source = other_sources.get(&media);
            match (source, other_source) {
                (Some(source), Some(other)) => {
                    source.content_key() == other.content_key()
                        && source.streams() == other.streams()
                        && source.duration() == other.duration()
                        && source.resolved() == other.resolved()
                }
                (None, None) => true,
                _ => false,
            }
        })
    }

    fn used_sources(&self) -> BTreeSet<MediaId> {
        self.every_montage()
            .flat_map(MontagePlan::clips)
            .filter_map(|clip| match clip.content() {
                ClipContent::Media(media) => Some(*media),
                ClipContent::Simulation(simulation) => simulation.media(),
                ClipContent::Text { .. }
                | ClipContent::Shape(_)
                | ClipContent::Adjustment
                | ClipContent::Group { .. }
                | ClipContent::Matter
                | ClipContent::Instrument(_)
                | ClipContent::Force
                | ClipContent::Compound(_) => None,
            })
            .collect()
    }
}

impl MontagePlan {
    /// Одинаково ли выглядят и звучат сами монтажи; вложенные в них сравнивают отдельно.
    pub(in crate::engine) fn has_same_playback_as(&self, other: &Self) -> bool {
        self.duration() == other.duration()
            && self.frame() == other.frame()
            && self.view() == other.view()
            && self.after_end() == other.after_end()
            && self.transitions() == other.transitions()
            && self.forces().len() == other.forces().len()
            && self
                .forces()
                .iter()
                .zip(other.forces())
                .all(|(own, other)| same_clip(own, other))
            && same_branch(self.visual(), other.visual())
            && same_branch(self.audio(), other.audio())
    }
}

fn same_branch(left: &PlaybackBranch, right: &PlaybackBranch) -> bool {
    left.tracks().len() == right.tracks().len()
        && left
            .tracks()
            .iter()
            .zip(right.tracks())
            .all(|(left, right)| {
                left.id() == right.id()
                && left.kind() == right.kind()
                && left.layer_order() == right.layer_order()
                // Для video/text mute не выключает изображение; audio visible
                // не выключает звук. Правило принадлежит track boundary.
                && left.contributes_to_output() == right.contributes_to_output()
                && left.clips_are_heard() == right.clips_are_heard()
                && same_mix(left.mix(), right.mix())
                && left.effects() == right.effects()
                && left.clips().len() == right.clips().len()
                && left.clips().iter().zip(right.clips()).all(|(l, r)| same_clip(l, r))
            })
}

/// Соло сравнивать незачем: оно уже видно по тому, чьи клипы слышны.
fn same_mix(left: TrackMix, right: TrackMix) -> bool {
    let without_solo = |mix| TrackMix { solo: false, ..mix };
    without_solo(left) == without_solo(right)
}

fn same_clip(left: &PlaybackClip, right: &PlaybackClip) -> bool {
    left.id() == right.id()
        && left.content() == right.content()
        && left.selected_stream() == right.selected_stream()
        && left.timeline() == right.timeline()
        && left.source_start() == right.source_start()
        && left.speed() == right.speed()
        && left.speed_rendering() == right.speed_rendering()
        && left.motion() == right.motion()
        && left.enabled() == right.enabled()
        && left.fades() == right.fades()
        && left.motions().looks_like(right.motions())
        && left.voice_care() == right.voice_care()
        && left.steady_order() == right.steady_order()
        && left.shutter() == right.shutter()
        && left.style() == right.style()
        && left.keyframes() == right.keyframes()
        && left.text_presentation() == right.text_presentation()
        && left.effects() == right.effects()
        && left.masks() == right.masks()
        && left.silhouette() == right.silhouette()
        && left.matte() == right.matte()
        && left.pins() == right.pins()
        && left.copies() == right.copies()
        && left.physics() == right.physics()
        && left.repaint() == right.repaint()
        && left.follows_same_as(right)
        && left.plays_same_as(right)
        && left.wears_same_as(right)
}
