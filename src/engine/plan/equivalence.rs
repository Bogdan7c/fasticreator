//! Сравнение output-смысла отдельно от полного снимка для диагностики.
//! Подписи, link-группы монтажа и неиспользуемая библиотека не меняют playback.
use super::{PlaybackBranch, PlaybackPlan, track::PlaybackClip};
use crate::model::{ids::MediaId, project::ClipContent};
use std::collections::{BTreeMap, BTreeSet};

impl PlaybackPlan {
    /// Read-only boundary для документных переходов. Не меняет plan, clocks,
    /// leases или историю; полные metadata остаются в исходном snapshot.
    pub fn has_same_playback_as(&self, other: &Self) -> bool {
        if self.settings() != other.settings()
            || self.duration() != other.duration()
            || self.transitions() != other.transitions()
            || !same_branch(self.visual(), other.visual())
            || !same_branch(self.audio(), other.audio())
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
        self.visual()
            .tracks()
            .iter()
            .chain(self.audio().tracks())
            .flat_map(|track| track.clips())
            .filter_map(|clip| match clip.content() {
                ClipContent::Media(media) => Some(*media),
                ClipContent::Text { .. } | ClipContent::Adjustment => None,
            })
            .collect()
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
                && left.clips().len() == right.clips().len()
                && left.clips().iter().zip(right.clips()).all(|(l, r)| same_clip(l, r))
            })
}

fn same_clip(left: &PlaybackClip, right: &PlaybackClip) -> bool {
    left.id() == right.id()
        && left.content() == right.content()
        && left.selected_stream() == right.selected_stream()
        && left.timeline() == right.timeline()
        && left.source_start() == right.source_start()
        && left.speed() == right.speed()
        && left.motion() == right.motion()
        && left.enabled() == right.enabled()
        && left.fades() == right.fades()
        && left.style() == right.style()
        && left.keyframes() == right.keyframes()
        && left.text_presentation() == right.text_presentation()
        && left.effects() == right.effects()
        && left.masks() == right.masks()
}
