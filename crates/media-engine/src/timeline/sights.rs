//! Когда какой клип дорожки видно и кто из них стоит там, где велел расчёт.
//!
//! О расчётах спрашивают на каждом кадре, а клипов и переходов на дорожке бывают тысячи. Монтаж после сборки не меняется, поэтому дорожку
//! обходят один раз, с первым вопросом, и дальше берут из готового списка только тех, кто виден в названном отрезке.
use super::{Material, Plate, VisualClip, VisualContent, VisualTrack};
use crate::time::{MediaRange, MediaTime};
use std::{collections::HashMap, fmt, sync::OnceLock};

/// Память дорожки о том, что в ней когда видно. Заполняется сама.
///
/// Копия начинает с пустой: дорожку копируют, чтобы поменять в ней клипы. По той же причине спрашивать дорожку о расчётах раньше, чем она
/// собрана до конца, нельзя.
#[derive(Default)]
pub struct TrackSights(OnceLock<Known>);

impl Clone for TrackSights {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl fmt::Debug for TrackSights {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("TrackSights")
    }
}

struct Known {
    /// Когда переходы показывают клип, в том числе за его краями.
    in_transitions: HashMap<u64, MediaRange>,
    /// Клипы, которые опираются на расчёт, сами или содержимым. Стоят по началу показа.
    leaning: Vec<LeaningClip>,
}

/// Клип, который без расчёта на место не поставить.
#[derive(Clone, Copy, Debug)]
pub(super) struct LeaningClip {
    /// Место на дорожке.
    clip: usize,
    seen: MediaRange,
    /// Самый поздний конец показа среди этого клипа и всех, кто стоит в списке раньше: по нему прошедших отбрасывают разом.
    latest_end: MediaTime,
}

impl Known {
    fn of(track: &VisualTrack) -> Self {
        let mut in_transitions: HashMap<u64, MediaRange> = HashMap::new();
        for transition in &track.transitions {
            for clip in transition.sides.clips().into_iter().flatten() {
                let known = in_transitions.entry(clip).or_insert(transition.range);
                *known = known.joined_with(transition.range);
            }
        }
        let clips = track.clips.iter().enumerate();
        let leaning = clips.filter(|(_, clip)| clip.leans_on_anything());
        let mut leaning: Vec<_> = leaning
            .map(|(number, clip)| LeaningClip {
                clip: number,
                seen: seen_by(&in_transitions, clip),
                latest_end: MediaTime::ZERO,
            })
            .collect();
        leaning.sort_by_key(|own| own.seen.start);
        let mut latest_end = MediaTime::ZERO;
        for own in &mut leaning {
            latest_end = latest_end.max(own.seen.end);
            own.latest_end = latest_end;
        }
        Self {
            in_transitions,
            leaning,
        }
    }
}

fn seen_by(in_transitions: &HashMap<u64, MediaRange>, clip: &VisualClip) -> MediaRange {
    let extra = in_transitions.get(&clip.id);
    extra.map_or(clip.range, |extra| clip.range.joined_with(*extra))
}

impl VisualTrack {
    fn known(&self) -> &Known {
        self.sights.0.get_or_init(|| Known::of(self))
    }

    /// Когда клип виден, считая переходы, которые заглядывают за его края.
    pub(crate) fn seen_range(&self, clip: &VisualClip) -> MediaRange {
        seen_by(&self.known().in_transitions, clip)
    }

    /// Те, на кого придётся посмотреть ради отрезка `span`. Кого в нём не видно, сюда почти не попадают: лишним бывает только короткий
    /// клип рядом с длинным соседом.
    pub(super) fn leaning_near(&self, span: MediaRange) -> &[LeaningClip] {
        let all = &self.known().leaning;
        let first = all.partition_point(|own| own.latest_end <= span.start);
        let rest = &all[first..];
        &rest[..rest.partition_point(|own| own.seen.start < span.end)]
    }

    /// Клипы, которые в отрезке `span` стоят по расчёту, и когда их в нём видно.
    pub(super) fn leaning_within(
        &self,
        span: MediaRange,
    ) -> impl Iterator<Item = (&VisualClip, MediaRange)> {
        let near = self.leaning_near(span).iter();
        near.filter_map(move |own| Some((self.clips.get(own.clip)?, own.seen.common_with(span)?)))
    }

    fn leans_on_anything(&self) -> bool {
        !self.known().leaning.is_empty()
    }
}

impl VisualClip {
    /// Опирается ли на расчёт он сам, его маска, соседи его частиц или его содержимое.
    fn leans_on_anything(&self) -> bool {
        let mut masks = self.matte.iter().flat_map(|matte| &matte.tracks);
        if self.reckoning.is_some() || masks.any(VisualTrack::leans_on_anything) {
            return true;
        }
        match &self.content {
            VisualContent::Dust(dust) => {
                dust.neighbours().all().any(VisualTrack::leans_on_anything)
            }
            VisualContent::Media(segment) | VisualContent::Plate(Plate { segment, .. }) => {
                let Material::Montage(inner) = &segment.material else {
                    return false;
                };
                let mut tracks = inner.visual_tracks.iter();
                tracks.any(VisualTrack::leans_on_anything)
            }
            _ => false,
        }
    }
}
