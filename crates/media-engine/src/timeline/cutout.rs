//! Вырезанный предмет в описании монтажа: что показал человек и как смотреть на край. Сами вычисления — в
//! [`crate::cutouts`].
use super::{
    Mask, MaskShape, Material, MediaSegment, Timeline, VisualClip, VisualContent, VisualTrack,
};
use crate::time::{MediaRange, MediaTime};
use color::Profile;
use neural::{follow::Hint, matte::Band};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Папка, где лежат готовые маски. Копия дешёвая.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CutoutShelf(Arc<Path>);

impl CutoutShelf {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder.into())
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.0
    }
}

/// Как смотреть на край предмета.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeCare {
    /// Папка сети мягкого края.
    pub model: PathBuf,
    /// Насколько широкую полосу вдоль края она разбирает.
    pub band: Band,
    /// Короткая сторона кадра, в котором смотрят на край. Крупнее исходника он не бывает.
    pub detail: u32,
}

/// Предмет, который вырезают из файла. Маска живёт во времени файла, поэтому монтаж её не портит: половинки
/// разрезанного клипа пользуются одной.
#[derive(Clone, Debug, PartialEq)]
pub struct Cutout {
    pub source: PathBuf,
    /// Профиль съёмки, который назвал владелец.
    pub profile: Option<Profile>,
    /// Кадр файла, на котором показали предмет, и как показали.
    pub at: MediaTime,
    pub hint: Hint,
    /// Папка сети, которая держит предмет.
    pub follower: PathBuf,
    /// `None` — край остаётся грубым.
    pub edge: Option<EdgeCare>,
    pub shelf: CutoutShelf,
}

/// Какая часть маски нужна монтажу.
#[derive(Clone, Debug, PartialEq)]
pub struct CutoutNeed {
    pub cutout: Arc<Cutout>,
    pub span: MediaRange,
}

/// Столько кадров монтажа запаса по краям: смесь кадров на замедлении заглядывает в соседний, а край успокаивают ещё
/// по одному с каждой стороны. У редкой съёмки кадр файла длиннее кадра монтажа.
const SPARE_FRAMES: i64 = 4;

impl Timeline {
    /// Все вырезанные предметы монтажа вместе с составными клипами. Клип с одной маской несколько раз
    /// называет её один раз.
    pub fn cutouts_to_make(&self) -> Vec<CutoutNeed> {
        let mut needs = Vec::new();
        self.collect_cutouts(&mut HashSet::new(), &mut needs);
        needs
    }

    fn collect_cutouts(&self, seen: &mut HashSet<u64>, needs: &mut Vec<CutoutNeed>) {
        for track in &self.visual_tracks {
            for clip in &track.clips {
                // Один составной клип бывает показан много раз.
                if !seen.insert(clip.id) {
                    continue;
                }
                let VisualContent::Media(segment) = &clip.content else {
                    continue;
                };
                if let Material::Montage(inner) = &segment.material {
                    inner.collect_cutouts(seen, needs);
                    continue;
                }
                let span = self.span_of(track, clip, segment);
                for cutout in cutouts_of(clip) {
                    let need = CutoutNeed { cutout, span };
                    if !needs.contains(&need) {
                        needs.push(need);
                    }
                }
            }
        }
    }

    /// Какую часть файла показывает клип, считая переходы, которые заглядывают за его края.
    fn span_of(
        &self,
        track: &VisualTrack,
        clip: &VisualClip,
        segment: &MediaSegment,
    ) -> MediaRange {
        let transitions = track.transitions.iter();
        let own =
            transitions.filter(|transition| transition.sides.clips().contains(&Some(clip.id)));
        let seen = own.fold(clip.range, |seen, transition| {
            let MediaRange { start, end } = transition.range;
            MediaRange::new(seen.start.min(start), seen.end.max(end))
        });
        let spare = self.frame_rate.frame_start(SPARE_FRAMES);
        let moment = |at: MediaTime| segment.source_time(at.saturating_sub(clip.range.start));
        // Скорость клипа меняется, но идёт он всегда в одну сторону.
        let ends = [
            moment(seen.start.saturating_sub(spare)),
            moment(seen.end.saturating_add(spare)),
        ];
        let start = ends[0].min(ends[1]).max(MediaTime::ZERO);
        // У стоп-кадра отрезок пуст, а кадр в нём есть.
        let least = start.saturating_add(MediaTime::from_ticks(1));
        MediaRange::new(start, ends[0].max(ends[1]).max(least))
    }
}

/// Предметы, которые вырезаны в клипе и в его эффектах. Набор масок от времени не зависит.
pub(crate) fn cutouts_of(clip: &VisualClip) -> Vec<Arc<Cutout>> {
    let mut cutouts: Vec<Arc<Cutout>> = Vec::new();
    let mut take = |masks: &[Mask]| {
        for mask in masks {
            if let MaskShape::Object(object) = &mask.shape
                && !cutouts.contains(&object.cutout)
            {
                cutouts.push(object.cutout.clone());
            }
        }
    };
    take(&clip.masks.at(clip.range.start));
    for effect in clip.effects.at(clip.range.start).iter() {
        effect.each(&mut |masked| take(&masked.masks));
    }
    cutouts
}
