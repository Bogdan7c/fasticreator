//! Графика из файла: ввоз и обновление, при котором правки человека остаются при нём.
use super::{Compound, Montage, Project, SequenceId};
use crate::model::project::track_cleanup::automatic_name;
use crate::model::{
    clip_style::ClipStyle,
    drawing::{Drawing, DrawingFile, DrawingUpdate, DrawnPart, Origin},
    ids::{ClipId, CompoundId, IdAllocator},
    keyframe::{KeyframeParameter, StyleParameter},
    knowledge::Knowledge,
    mask::MaskVector,
    project::{
        Clip, ClipOpError, ClipSpec, EditOutcome, GapPolicy, LaidArea, LinkPolicy, MediaPlace,
        NewTrackPlace, Track, TrackKind,
    },
    shape::Shape,
    time::{Time, TimeRange},
};

impl Compound {
    /// Файл, из которого графика пришла. `None` — её собрали в редакторе.
    pub const fn file(&self) -> Option<&DrawingFile> {
        self.file.as_ref()
    }
}

impl DrawnPart {
    /// Клип этой детали на весь срок `span`.
    fn spec(self, span: TimeRange) -> ClipSpec {
        let style = ClipStyle {
            pos_x: self.place.x,
            pos_y: self.place.y,
            ..ClipStyle::default()
        };
        let shape = self.shape.came_from(self.name.clone(), self.place);
        ClipSpec {
            name: self.name,
            style: Some(Box::new(style)),
            ..ClipSpec::shape(shape, span)
        }
    }
}

impl Clip {
    /// Место, на котором клип появился: у детали из файла — её место в рисунке, у остальных — середина.
    pub fn home_place(&self) -> MaskVector {
        self.origin()
            .map_or(MaskVector::ZERO, |origin| origin.place)
    }

    fn origin(&self) -> Option<&Origin> {
        self.shape().and_then(Shape::origin)
    }

    fn stands_at_origin(&self, origin: &Origin) -> bool {
        let is_still = |parameter| !self.moves(parameter);
        (self.style.pos_x, self.style.pos_y) == (origin.place.x, origin.place.y)
            && is_still(KeyframeParameter::Position)
            && StyleParameter::PLACE
                .into_iter()
                .all(|axis| is_still(KeyframeParameter::Style(axis)))
    }

    /// Не трогала ли рука ничего: ни саму деталь, ни её место, ни срок.
    fn is_as_read(&self, span: TimeRange) -> bool {
        let Some((shape, origin)) = self.shape().zip(self.origin()) else {
            return false;
        };
        let part = DrawnPart {
            name: origin.name.clone(),
            shape: shape.clone(),
            place: origin.place,
        };
        let mut fresh = Self::from_spec(&mut IdAllocator::default(), part.spec(span));
        fresh.id = self.id;
        fresh.name.clone_from(&self.name);
        shape.is_as_read() && fresh == *self
    }

    /// Берёт из файла всё, чего не касалась рука.
    fn reread(&mut self, part: DrawnPart) {
        let Some(origin) = self.origin().cloned() else {
            return;
        };
        if self.stands_at_origin(&origin) {
            self.style.pos_x = part.place.x;
            self.style.pos_y = part.place.y;
        }
        self.change_shape(|shape| shape.reread(part.shape, part.name, part.place));
    }
}

impl Project {
    /// Заводит в библиотеке графику из файла длиной `length`.
    pub(crate) fn add_drawing(
        &mut self,
        drawing: Drawing,
        length: Time,
    ) -> Result<CompoundId, ClipOpError> {
        let span =
            TimeRange::new(Time::ZERO, length).map_err(|_| ClipOpError::TimelineOutOfRange)?;
        let mut montage = Montage::default();
        for (number, part) in (1..).zip(drawing.parts) {
            let name = automatic_name(TrackKind::Text, number);
            let mut track = Track::new(self.ids.track(), TrackKind::Text, &name);
            track
                .clips
                .push(Clip::from_spec(&mut self.ids, part.spec(span)));
            // Верхняя дорожка стоит в списке первой, а детали идут снизу вверх.
            montage.tracks.insert(0, track);
        }
        if montage.tracks.is_empty() {
            return Err(ClipOpError::ClipNotFound);
        }
        let name = self.free_compound_name(&drawing.name);
        let id = self.add_compound(name, montage);
        self.set_drawing_file(id, Some(drawing.file));
        Ok(id)
    }

    /// Включает и выключает обновление вслед за файлом.
    pub(crate) fn follow_drawing_file(
        &mut self,
        id: CompoundId,
        is_followed: bool,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.compound(id).ok_or(ClipOpError::CompoundNotFound)?;
        let file = known.file().ok_or(ClipOpError::CompoundNotFound)?;
        if file.is_followed == is_followed {
            return Ok(EditOutcome::Unchanged);
        }
        let file = DrawingFile {
            is_followed,
            ..file.clone()
        };
        self.set_drawing_file(id, Some(file));
        Ok(EditOutcome::Changed)
    }

    /// Приводит графику к новому содержимому её файла. Детали находят друг друга по именам.
    pub(crate) fn update_drawing(
        &mut self,
        id: CompoundId,
        drawing: Drawing,
        knowledge: &Knowledge,
    ) -> Result<DrawingUpdate, ClipOpError> {
        let known = self.compound(id).ok_or(ClipOpError::CompoundNotFound)?;
        let before = known
            .file()
            .ok_or(ClipOpError::CompoundNotFound)?
            .names
            .clone();
        let length = known.length();
        let span = TimeRange::new(Time::ZERO, length).map_err(|_| ClipOpError::CompoundNotFound)?;
        let Drawing { file, parts, .. } = drawing;
        let old_middle = self.drawing_area(id).map(|area| area.center);
        let done = self.in_sequence(SequenceId::Compound(id), |project| {
            project.reread_parts(&before, parts, span, knowledge)
        });
        let update = done.map_err(|_| ClipOpError::CompoundNotFound)??;
        self.set_drawing_file(id, Some(file));
        let new_middle = self.drawing_area(id).map(|area| area.center);
        if let Some((old, new)) = old_middle.zip(new_middle) {
            self.recenter_pivots(id, old, new, knowledge)?;
        }
        Ok(update)
    }

    /// Рисунок стал другим, и середина у него новая. Точка вращения, которая стояла в прежней, переезжает
    /// вслед; поставленную рукой не трогают.
    fn recenter_pivots(
        &mut self,
        id: CompoundId,
        old: MaskVector,
        new: MaskVector,
        knowledge: &Knowledge,
    ) -> Result<(), ClipOpError> {
        let was_centered = |clip: &Clip| clip.compound() == Some(id) && clip.style.pivot == old;
        let sequences: Vec<_> = self
            .sequences()
            .filter(|(_, montage)| montage.clips().any(was_centered))
            .map(|(sequence, _)| sequence)
            .collect();
        for sequence in sequences.into_iter().filter(|_| old != new) {
            let done = self.in_sequence(sequence, |project| {
                let clips = project.tracks().iter().flat_map(Track::clips);
                let clips: Vec<_> = clips
                    .filter(|clip| was_centered(clip))
                    .map(|clip| (clip.id(), clip.start()))
                    .collect();
                // Клип на запертой дорожке остаётся как был: обновлению это не помеха.
                for (clip, start) in clips {
                    if project.editable_track_of(clip).is_ok() {
                        project.set_clip_pivot(clip, new, start, knowledge)?;
                    }
                }
                Ok(())
            });
            done.map_err(|_| ClipOpError::CompoundNotFound)??;
        }
        Ok(())
    }

    /// Правит открытый монтаж так, чтобы детали стали такими, как в файле.
    fn reread_parts(
        &mut self,
        before: &[String],
        parts: Vec<DrawnPart>,
        span: TimeRange,
        knowledge: &Knowledge,
    ) -> Result<DrawingUpdate, ClipOpError> {
        let mut update = DrawingUpdate::default();
        let owners = self.part_owners();
        let mut emptied = Vec::new();
        for (name, clips) in &owners {
            if parts.iter().any(|part| part.name == *name) {
                continue;
            }
            for clip in clips {
                if self.clip(*clip).is_some_and(|clip| clip.is_as_read(span)) {
                    emptied.extend(self.track_of_clip(*clip).map(Track::id));
                    self.delete_clips(
                        &[*clip],
                        GapPolicy::Keep,
                        LinkPolicy::IgnoreLinks,
                        knowledge,
                    )?;
                    update.removed += 1;
                } else {
                    update.orphans.push(name.clone());
                }
            }
        }
        self.remove_tracks(|track| emptied.contains(&track.id()));
        // Новая деталь ложится прямо на ту, над которой стоит в файле.
        let mut beneath = None;
        for part in parts {
            let known = owners.iter().find(|(name, _)| *name == part.name);
            if let Some((_, clips)) = known {
                for clip in clips {
                    self.editable_clip_mut(*clip)?.reread(part.clone());
                }
                beneath = clips.last().copied().or(beneath);
                continue;
            }
            if before.contains(&part.name) {
                // Эту деталь человек убрал сам.
                continue;
            }
            let place = match beneath.and_then(|clip| self.track_of_clip(clip)) {
                Some(track) => NewTrackPlace::Above(track.id()),
                None => NewTrackPlace::Bottom,
            };
            let added = self.insert_media(part.spec(span), MediaPlace::NewTrack(place))?;
            beneath = Some(added.main.clip);
            update.added += 1;
        }
        Ok(update)
    }

    /// Клипы открытого монтажа по именам деталей, из которых они получились. Разрезанная деталь — это
    /// несколько клипов.
    fn part_owners(&self) -> Vec<(String, Vec<ClipId>)> {
        let mut owners: Vec<(String, Vec<ClipId>)> = Vec::new();
        for clip in self.tracks().iter().flat_map(Track::clips) {
            let Some(origin) = clip.origin() else {
                continue;
            };
            match owners.iter_mut().find(|(name, _)| *name == origin.name) {
                Some((_, clips)) => clips.push(clip.id()),
                None => owners.push((origin.name.clone(), vec![clip.id()])),
            }
        }
        owners
    }

    pub(super) fn set_drawing_file(&mut self, id: CompoundId, file: Option<DrawingFile>) {
        let mut list = self.compounds.list.iter_mut();
        if let Some(entry) = list.find(|entry| entry.id == id) {
            entry.file = file;
        }
    }

    /// Рамка вокруг деталей, пришедших из файла, от середины кадра. `None` — таких нет.
    pub fn drawing_area(&self, id: CompoundId) -> Option<LaidArea> {
        self.compound(id)?.file()?;
        let montage = self.montage(SequenceId::Compound(id))?;
        let corners = montage.clips().filter_map(|clip| {
            let shape = clip.shape().filter(|shape| shape.origin().is_some())?;
            let reach = shape.line_reach_at(Time::ZERO);
            let scale = MaskVector::new(clip.style.scale_x(), clip.style.scale_y());
            let area = shape.own_area().grown(reach.at_scale(scale));
            let place = MaskVector::new(clip.style.pos_x, clip.style.pos_y);
            let (middle, half) = (area.center.plus(place), area.size.times(0.5));
            Some([middle.minus(half), middle.plus(half)])
        });
        LaidArea::around(corners.flatten())
    }

    /// Графики из файлов вместе с самими файлами.
    pub fn drawings(&self) -> impl Iterator<Item = (&Compound, &DrawingFile)> {
        let compounds = self.compounds().iter();
        compounds.filter_map(|compound| Some((compound, compound.file()?)))
    }
}

#[cfg(test)]
#[path = "drawing_tests.rs"]
mod tests;
