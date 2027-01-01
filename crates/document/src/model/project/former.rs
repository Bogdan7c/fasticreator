//! Посчитанное по прежнему видео: файл подменили другим под тем же именем, а путь предмета или вырезанный предмет остались от прежнего.
//!
//! Само такое не убирают и не пересчитывают: маска может закрывать лицо, и без неё его увидят. Что с этим делать, решает человек: найти путь заново
//! ([`TrackingEdit::Retrack`](super::TrackingEdit)), показать предмет ещё раз или сказать, что и так всё верно.
use super::{Clip, ClipOpError, EditOutcome, Project, SequenceId, Track};
use crate::{
    file_stamp::ContentMark,
    model::{
        ids::{ClipId, MaskId, MediaId, ObjectId},
        mask::Mask,
        media::MadeFrom,
        steadiness::SteadyMode,
        time::TimeRange,
        tracking::TrackedObject,
    },
};

/// Что на клипе держится на прежнем видео.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormerWork {
    /// Путь предмета, за которым едет клип, его маска или конец линии, или который держит стабилизация.
    Path(ObjectId),
    /// Предмет, который вырезан маской: показали его на прежнем видео.
    CutOut(MaskId),
}

impl Clip {
    /// Предметы, от пути которых зависит этот клип. Один может встретиться и дважды.
    fn leading_objects(&self) -> impl Iterator<Item = ObjectId> {
        let masks = self.all_masks().filter_map(|(_, mask)| mask.follow());
        let ends = self.shape().into_iter().flat_map(|shape| shape.ties());
        let follows = self.follow().into_iter().chain(masks).chain(ends.flatten());
        let held = self.steadiness().map(|own| own.mode());
        let held = held.and_then(|mode| match mode {
            SteadyMode::Object(object) => Some(object),
            SteadyMode::Smooth | SteadyMode::Tripod => None,
        });
        follows.map(|follow| follow.object).chain(held)
    }
}

impl Project {
    /// По тому ли видео найден путь предмета, которое лежит в файле сейчас.
    pub fn path_made_from(&self, object: &TrackedObject) -> MadeFrom {
        let source = self.media_source(object.source());
        source.map_or(MadeFrom::Unknown, |source| {
            source.made_from(object.made_from())
        })
    }

    /// На том ли видео показали предмет, который вырезан маской. `None` — маска ничего не вырезает.
    pub fn cut_out_made_from(&self, clip: &Clip, mask: &Mask) -> Option<MadeFrom> {
        mask.object()?;
        let source = clip.media_source().and_then(|id| self.media_source(id));
        Some(source.map_or(MadeFrom::Unknown, |source| {
            source.made_from(mask.made_from())
        }))
    }

    /// Что на этом клипе держится на прежнем видео, каждое по разу. Обычно пусто.
    pub fn former_work_on(&self, clip: &Clip) -> Vec<FormerWork> {
        let mut found = Vec::new();
        for object in clip.leading_objects() {
            let known = self.tracked_objects().get(object);
            let is_former = known.is_some_and(|own| self.path_made_from(own) == MadeFrom::Former);
            let work = FormerWork::Path(object);
            if is_former && !found.contains(&work) {
                found.push(work);
            }
        }
        for (_, mask) in clip.all_masks() {
            if self.cut_out_made_from(clip, mask) == Some(MadeFrom::Former) {
                found.push(FormerWork::CutOut(mask.id()));
            }
        }
        found
    }

    /// Клипы всех монтажей, на которых что-то держится на прежнем видео этого файла. `None` — любого.
    pub fn clips_of_former_work(&self, source: Option<MediaId>) -> Vec<(ClipId, Vec<FormerWork>)> {
        let clips = self.clips_everywhere();
        let found = clips.map(|clip| {
            let mut works = self.former_work_on(clip);
            works.retain(|work| source.is_none_or(|own| self.footage_of(clip, *work) == Some(own)));
            (clip.id(), works)
        });
        found.filter(|(_, works)| !works.is_empty()).collect()
    }

    /// Клипы, которые на этом отрезке открытого монтажа попадают в кадр и держатся на прежнем видео. Внутри графики время не разбирают: лишнее предупреждение о ней лучше
    /// пропущенного.
    pub fn former_work_shown(&self, range: TimeRange) -> Vec<&Clip> {
        let shown = |track: &&Track| track.visible();
        let tracks = self.tracks().iter().filter(shown);
        let clips = tracks.flat_map(|track| track.clips());
        let mut left: Vec<&Clip> = clips
            .filter(|clip| clip.start() < range.end() && range.start() < clip.end())
            .collect();
        let (mut found, mut opened) = (Vec::<&Clip>::new(), Vec::new());
        while let Some(clip) = left.pop() {
            if !clip.enabled() {
                continue;
            }
            let is_new = found.iter().all(|known| known.id() != clip.id());
            if is_new && !self.former_work_on(clip).is_empty() {
                found.push(clip);
            }
            // Одну графику ставят много раз, а заглянуть в неё довольно однажды.
            let inside = clip.compound().filter(|own| !opened.contains(own));
            if let Some(compound) = inside {
                opened.push(compound);
                let montage = self.montage(SequenceId::Compound(compound));
                let tracks = montage.into_iter().flat_map(|own| own.tracks());
                left.extend(tracks.filter(shown).flat_map(|track| track.clips()));
            }
        }
        found.sort_by_key(|clip| (clip.start(), clip.id()));
        found
    }

    /// Видео, по которым в проекте что-то посчитано: только их содержимое и важно знать.
    pub fn sources_with_works(&self) -> Vec<MediaId> {
        let paths = self.tracked_objects().iter().map(|own| own.source());
        let cut_outs = self.clips_everywhere().filter(|clip| {
            let mut masks = clip.all_masks();
            masks.any(|(_, mask)| mask.object().is_some())
        });
        let mut found: Vec<_> = paths
            .chain(cut_outs.filter_map(Clip::media_source))
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Содержимое файла видно прямо сейчас. Это взгляд на снимок проекта для расчёта в стороне: документ о подмене узнаёт от службы, вместе со всем остальным, что в файле нашлось.
    pub fn sees_content(&mut self, source: MediaId, now: ContentMark) {
        if let Some(own) = self.media.get_mut(source) {
            own.sees(now);
        }
    }

    /// Из какого файла это посчитано.
    fn footage_of(&self, clip: &Clip, work: FormerWork) -> Option<MediaId> {
        match work {
            FormerWork::Path(object) => Some(self.tracked_objects().get(object)?.source()),
            FormerWork::CutOut(_) => clip.media_source(),
        }
    }

    pub(super) fn is_cut_out_former(&self, clip: ClipId, mask: MaskId) -> bool {
        let clip = self.clip(clip);
        clip.is_some_and(|clip| {
            let mask = clip.mask(mask);
            // О маске, которой нет или которая ничего не вырезает, откажет сама правка.
            mask.and_then(|mask| self.cut_out_made_from(clip, mask))
                .is_none_or(|made_from| made_from == MadeFrom::Former)
        })
    }

    /// Что сейчас в файле клипа.
    pub(super) fn footage_in(&self, clip: ClipId) -> Option<ContentMark> {
        let source = self.clip(clip)?.media_source()?;
        self.media_source(source)?.content_mark()
    }

    /// Что сейчас в файле, где ищут этот предмет.
    pub(super) fn content_under(
        &self,
        object: ObjectId,
    ) -> Result<Option<ContentMark>, ClipOpError> {
        let known = self.tracked_objects().get(object);
        let source = known.ok_or(ClipOpError::ObjectNotFound)?.source();
        let source = self.media_source(source);
        Ok(source.and_then(|source| source.content_mark()))
    }

    /// Человек посмотрел: прежний путь годится и для нынешнего видео.
    pub(super) fn accept_object(&mut self, object: ObjectId) -> Result<EditOutcome, ClipOpError> {
        let content = self.content_under(object)?;
        let known = self.tracked_objects().get(object);
        if !known.is_some_and(|own| self.path_made_from(own) == MadeFrom::Former) {
            return Ok(EditOutcome::Unchanged);
        }
        self.change_object(object, |spec| spec.made_from = content)
    }
}

#[cfg(test)]
#[path = "former_tests.rs"]
mod tests;
