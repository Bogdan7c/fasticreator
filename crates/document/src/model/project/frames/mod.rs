//! Форматы кадра: один монтаж для горизонтального видео, вертикального и квадратного.
//!
//! Склейки, тексты и звук у форматов общие. Место клипа в другом формате редактор считает сам
//! ([`fit`]), а поправленное руками лежит на самом клипе. Какой формат показан, говорит место, с которого
//! документ читают ([`view`]).
mod fit;
mod laid;
mod reframe;
mod view;

pub(super) use fit::land_in;
pub(in crate::model) use laid::Layouts;

use super::{Clip, ClipOpError, EditOutcome, Project, SequenceId, Track};
use crate::model::weight::{Weight, weighs};
use crate::model::{
    difference::{Compare, DocumentObject, Property, compares},
    frame_place::{Fit, PlacePart},
    ids::ClipId,
    inherit::{inherits, merge_listed, pick},
    settings::FrameSize,
    wanted::{Picked, TakesOrder, Wanted},
};
use property::Id;

/// Место у краёв кадра, которое закроет сама площадка. Доли ширины и высоты кадра.
#[derive(Debug, Clone, PartialEq)]
pub struct SafeZone {
    pub name: String,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

inherits!(SafeZone { name, left, top, right, bottom; });

impl SafeZone {
    /// Уже этой доли свободного места не остаётся ни по одной стороне.
    const LEAST_FREE: f32 = 0.1;

    /// Свободное место есть, и края — числа.
    pub fn is_sound(&self) -> bool {
        let edges = [self.left, self.top, self.right, self.bottom];
        edges
            .iter()
            .all(|edge| edge.is_finite() && (0.0..1.0).contains(edge))
            && self.left + self.right <= 1.0 - Self::LEAST_FREE
            && self.top + self.bottom <= 1.0 - Self::LEAST_FREE
    }
}

/// Другой кадр того же монтажа.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameFormat {
    id: Id,
    name: String,
    size: FrameSize,
    zone: Option<SafeZone>,
}

compares!(FrameFormat { name, size, zone; id });

impl FrameFormat {
    pub(crate) const fn restored(
        id: Id,
        name: String,
        size: FrameSize,
        zone: Option<SafeZone>,
    ) -> Self {
        Self {
            id,
            name,
            size,
            zone,
        }
    }

    pub const fn id(&self) -> Id {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub const fn size(&self) -> FrameSize {
        self.size
    }

    pub const fn zone(&self) -> Option<&SafeZone> {
        self.zone.as_ref()
    }
}

/// Все форматы, кроме основного: его размер лежит в настройках проекта.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Formats {
    main_zone: Option<SafeZone>,
    list: Vec<FrameFormat>,
}

/// Правка форматов. `None` вместо номера — основной кадр.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameEdit {
    Add {
        size: FrameSize,
        name: String,
    },
    Rename {
        format: Id,
        name: String,
    },
    Remove(Id),
    SetZone {
        format: Option<Id>,
        zone: Option<SafeZone>,
    },
    /// Как клипы встают в кадр формата. Место, поправленное руками, при этом забывается.
    Fit {
        format: Id,
        clips: Vec<ClipId>,
        fit: Fit,
    },
    /// Клипы снова стоят там, где их поставил редактор. Пустой список частей — всё.
    Forget {
        format: Id,
        clips: Vec<ClipId>,
        parts: Vec<PlacePart>,
    },
}

impl Formats {
    /// Что поменялось помимо самих форматов: их список и края основного кадра.
    pub(super) fn own_changes_since(&self, before: &Self) -> Vec<Property> {
        let Self { main_zone, list: _ } = self;
        let list = !self
            .iter()
            .map(FrameFormat::id)
            .eq(before.iter().map(FrameFormat::id));
        let zone = (*main_zone != before.main_zone).then_some("main_zone");
        let changed = list.then_some("formats").into_iter().chain(zone);
        changed.map(Property::Field).collect()
    }

    /// Берёт у `now` выбранное: новые и убранные форматы, их поля и края основного кадра.
    pub(in crate::model::project) fn take(&mut self, now: &Self, picked: Picked<'_>) {
        let take = |own: &FrameFormat, now: &FrameFormat| {
            let has = |property| picked.takes(DocumentObject::Format(own.id), property);
            let mut taken = own.clone();
            taken.take(now, Wanted::of(&has));
            taken
        };
        let has = |property| picked.takes(DocumentObject::Project, property);
        Wanted::of(&has).put("main_zone", &mut self.main_zone, &now.main_zone);
        self.list = picked.listed(
            [&self.list, &now.list],
            FrameFormat::id,
            DocumentObject::Format,
            TakesOrder::No,
            take,
        );
    }

    /// Форматы двух правок: `[один, было, другой]`.
    pub(in crate::model::project) fn merged([own, was, now]: [&Self; 3]) -> Self {
        let lists = [own, was, now].map(|formats| formats.list.as_slice());
        Self {
            main_zone: pick(&own.main_zone, &was.main_zone, &now.main_zone),
            list: merge_listed(lists, FrameFormat::id, pick),
        }
    }

    pub(super) fn weight(&self) -> usize {
        self.main_zone.heap() + self.list.heap()
    }

    pub(crate) const fn restored(main_zone: Option<SafeZone>, list: Vec<FrameFormat>) -> Self {
        Self { main_zone, list }
    }

    pub fn iter(&self) -> impl Iterator<Item = &FrameFormat> {
        self.list.iter()
    }

    pub const fn main_zone(&self) -> Option<&SafeZone> {
        self.main_zone.as_ref()
    }

    pub const fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get(&self, id: Id) -> Option<&FrameFormat> {
        self.list.iter().find(|format| format.id == id)
    }

    fn get_mut(&mut self, id: Id) -> Result<&mut FrameFormat, ClipOpError> {
        let mut known = self.list.iter_mut();
        known
            .find(|format| format.id == id)
            .ok_or(ClipOpError::FormatNotFound)
    }
}

impl Clip {
    /// Что у клипа своё в других форматах.
    pub fn frames(&self) -> &crate::model::frame_place::FramePlaces {
        &self.frames
    }
}

impl Project {
    pub const fn formats(&self) -> &Formats {
        &self.formats
    }

    /// Формат, который сейчас показан. `None` — основной кадр. Содержимое составных клипов живёт в кадре
    /// материала, поэтому внутри них формата нет.
    pub fn worn_format(&self) -> Option<&FrameFormat> {
        let is_root = self.open_sequence() == SequenceId::Root;
        self.formats
            .get(self.standing.place.format?)
            .filter(|_| is_root)
    }

    /// Свободное от надписей площадки место показанного кадра.
    pub fn shown_zone(&self) -> Option<&SafeZone> {
        match self.worn_format() {
            Some(format) => format.zone(),
            None => self.formats.main_zone(),
        }
    }

    /// Показывает другой формат. Формат, которого нет, — основной кадр.
    pub(in crate::model::project) fn wear_format(&mut self, format: Option<Id>) {
        self.standing.place.format = format.filter(|id| self.formats.get(*id).is_some());
    }

    pub(crate) fn edit_formats(&mut self, edit: FrameEdit) -> Result<EditOutcome, ClipOpError> {
        match edit {
            FrameEdit::Add { size, name } => {
                let id = self.ids.name("format");
                let id = id.ok_or(ClipOpError::FormatNotFound)?;
                let name = name.trim().to_owned();
                let name = if name.is_empty() {
                    size.aspect_label()
                } else {
                    name
                };
                self.formats.list.push(FrameFormat {
                    id,
                    name,
                    size,
                    zone: None,
                });
                Ok(EditOutcome::Changed)
            }
            FrameEdit::Rename { format, name } => {
                let format = self.formats.get_mut(format)?;
                let name = name.trim();
                if name.is_empty() || format.name == name {
                    return Ok(EditOutcome::Unchanged);
                }
                name.clone_into(&mut format.name);
                Ok(EditOutcome::Changed)
            }
            FrameEdit::Remove(format) => {
                self.formats.get_mut(format)?;
                self.formats.list.retain(|known| known.id != format);
                self.wear_format(self.standing.place.format);
                for clip in self.clips_where(|clip| clip.frames.own(format).is_some()) {
                    clip.frames.retain(|known| known != format);
                }
                Ok(EditOutcome::Changed)
            }
            FrameEdit::SetZone { format, zone } => {
                let zone = zone.filter(SafeZone::is_sound);
                let known = match format {
                    Some(format) => &mut self.formats.get_mut(format)?.zone,
                    None => &mut self.formats.main_zone,
                };
                if *known == zone {
                    return Ok(EditOutcome::Unchanged);
                }
                *known = zone;
                Ok(EditOutcome::Changed)
            }
            FrameEdit::Fit { format, clips, fit } => {
                self.change_own_places(format, &clips, |own| {
                    own.fit = fit;
                    own.forget(PlacePart::Position);
                    own.forget(PlacePart::Size);
                })
            }
            FrameEdit::Forget {
                format,
                clips,
                parts,
            } => self.change_own_places(format, &clips, |own| {
                if parts.is_empty() {
                    *own = Default::default();
                }
                for part in &parts {
                    own.forget(*part);
                }
            }),
        }
    }

    fn change_own_places(
        &mut self,
        format: Id,
        clips: &[ClipId],
        change: impl Fn(&mut crate::model::frame_place::OwnPlace),
    ) -> Result<EditOutcome, ClipOpError> {
        self.formats.get_mut(format)?;
        let is_locked = |clip: &ClipId| self.track_of_clip(*clip).is_some_and(Track::locked);
        if clips.iter().any(is_locked) {
            return Err(ClipOpError::TrackLocked);
        }
        let mut is_changed = false;
        for clip in self.clips_where(|clip| clips.contains(&clip.id)) {
            let before = clip.frames.clone();
            clip.frames.change(format, &change);
            is_changed |= clip.frames != before;
        }
        Ok(EditOutcome::of(is_changed))
    }
}

weighs!(FrameFormat {
    heap: [name, zone],
    lists: [],
    plain: [id, size],
    shared: [],
});

weighs!(SafeZone {
    heap: [name],
    lists: [],
    plain: [left, top, right, bottom],
    shared: [],
});
