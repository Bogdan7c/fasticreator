//! Составные клипы: монтаж, который внутри другого монтажа выглядит одним клипом.
//!
//! Проект хранит несколько монтажей: главный и по одному на каждый составной клип. В копии, которую читают или правят,
//! один из них **открыт** — его дорожки, маркеры и переходы лежат в самом [`Project`], поэтому все правки
//! (подрезка, разрез, магнит, вставка) работают внутри составного клипа без отдельного кода.
//! Остальные лежат на полке целиком и меняются только через [`Project::in_sequence`].
//!
//! Какой монтаж открыт, решает место, на котором копия стоит (`place.rs`): хранимый документ всегда стоит в главном.

use super::{
    Clip, ClipContent, ClipOpError, ClipSpec, EndLengths, Project, Track, TrackCleanup,
    writing::rejoin_montage,
};
use crate::model::chart::Chart;
use crate::model::creative::{EffectInstance, EffectKind, Transition};
use crate::model::difference::compares;
use crate::model::drawing::DrawingFile;
use crate::model::ids::{ClipId, CompoundId, TrackId};
use crate::model::marker::Marker;
use crate::model::media::{MediaKind, MediaStreams};
use crate::model::outside::{Face, FaceKnob, OutsideKnob};
use crate::model::settings::FrameSize;
use crate::model::shared::Shared;
use crate::model::time::{Time, TimeRange};
use crate::model::weight::{PartsApart, Weight, weighs};
use property::Id;
use std::collections::BTreeMap;
use std::sync::Arc;

mod center;
mod chart;
mod chosen;
mod detach;
mod drawing;
mod dress;
mod fold;
mod follow;
mod frame;
mod library;
mod looks;
mod merge;
mod renumber;
mod seats;
mod stacking;
mod stretch;
mod swap;
mod template;
mod three_way;
mod together;
mod twins;
mod unfold;
mod worlds;

pub use dress::{Dressing, Stage};
#[cfg(any(test, feature = "test-support"))]
pub use fold::FoldedClips;
pub use library::CompoundOpError;
pub(in crate::model::project) use looks::look_knob_id;
pub use looks::{Look, LookEdit};
pub use stacking::FoldedPicture;
pub use template::TemplateMark;
pub use together::{Joined, KeptApart, Surrounded};
pub use unfold::LostOnUnfold;

const NO_STREAMS: MediaStreams = MediaStreams {
    video: false,
    audio: false,
};

/// Один из монтажей проекта.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SequenceId {
    /// Главный монтаж: он и есть готовый фильм.
    #[default]
    Root,
    Compound(CompoundId),
}

/// Составной клип как материал: имя, длина и что в нём есть.
#[derive(Debug, Clone, PartialEq)]
pub struct Compound {
    id: CompoundId,
    name: String,
    /// Длина содержимого. У опустевшего составного клипа остаётся прежней: клипы, которые
    /// его показывают, не могут иметь нулевую длину.
    length: Time,
    /// Что в составном клипе есть или было: звук, раз появившись, материалом быть не перестаёт.
    streams: MediaStreams,
    /// Файл, из которого графика пришла.
    file: Option<DrawingFile>,
    /// Что внутри можно поменять снаружи, по порядку показа.
    outside: Vec<OutsideKnob>,
    /// Где кончается появление и начинается уход. `None` — это подсказывает само содержимое.
    ends: Option<EndLengths>,
    /// Виды: первый — само содержимое. Пусто — вид один.
    looks: Vec<Look>,
    /// Диаграмма, по которой собрано содержимое. `None` — графику собрали руками.
    chart: Option<Box<Chart>>,
    /// Кадр содержимого. `None` — тот же, что у проекта.
    frame: Option<FrameSize>,
    /// Шаблон, из которого графика пришла.
    template: Option<TemplateMark>,
}

impl Compound {
    pub(super) const fn restored(
        id: CompoundId,
        name: String,
        length: Time,
        streams: MediaStreams,
    ) -> Self {
        Self {
            id,
            name,
            length,
            streams,
            file: None,
            outside: Vec::new(),
            ends: None,
            looks: Vec::new(),
            chart: None,
            frame: None,
            template: None,
        }
    }

    /// Составной клип без длины: такого не бывает, и проверка правил обязана это заметить.
    #[cfg(test)]
    pub(in crate::model::project) const fn empty(&mut self) {
        self.length = Time::ZERO;
    }

    /// Виды, которых проверка правил не должна пропустить.
    #[cfg(test)]
    pub(in crate::model::project) fn spoil_looks(&mut self, looks: Vec<Look>) {
        self.looks = looks;
    }

    pub(in crate::model::project) const fn set_streams(&mut self, streams: MediaStreams) {
        self.streams = streams;
    }

    pub(super) const fn with_ends(mut self, ends: Option<EndLengths>) -> Self {
        self.ends = ends;
        self
    }

    pub(super) fn with_outside(mut self, outside: Vec<OutsideKnob>) -> Self {
        self.outside = outside;
        self
    }

    /// Ручки, вынесенные наружу, вместе со спрятанными.
    pub fn outside(&self) -> &[OutsideKnob] {
        &self.outside
    }

    pub(in crate::model::project) fn set_outside(&mut self, outside: Vec<OutsideKnob>) {
        self.outside = outside;
    }

    pub(super) fn with_file(mut self, file: Option<DrawingFile>) -> Self {
        self.file = file;
        self
    }

    pub const fn id(&self) -> CompoundId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub const fn length(&self) -> Time {
        self.length
    }

    pub const fn streams(&self) -> MediaStreams {
        self.streams
    }
}

/// Содержимое одного монтажа.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Montage {
    pub(super) tracks: Vec<Track>,
    pub(super) markers: Shared<Vec<Marker>>,
    pub(super) transitions: Shared<Vec<Transition>>,
}

/// Монтаж для чтения: открытый и лежащий на полке выглядят одинаково.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MontageView<'a>(&'a Shared<Montage>);

impl<'a> MontageView<'a> {
    pub fn tracks(&self) -> &'a [Track] {
        &self.0.tracks
    }

    pub fn markers(&self) -> &'a [Marker] {
        &self.0.markers
    }

    pub fn transitions(&self) -> &'a [Transition] {
        &self.0.transitions
    }

    pub fn clips(&self) -> impl Iterator<Item = &'a Clip> + use<'a> {
        self.tracks().iter().flat_map(Track::clips)
    }

    /// Клипы вместе с номером дорожки и местом на ней.
    pub(super) fn placed_clips(&self) -> impl Iterator<Item = (usize, usize, &'a Clip)> + use<'a> {
        let tracks = self.tracks().iter().enumerate();
        tracks.flat_map(|(row, track)| {
            let clips = track.clips().iter().enumerate();
            clips.map(move |(place, clip)| (row, place, clip))
        })
    }

    /// Конец последнего клипа; у пустого монтажа — ноль.
    pub fn duration(&self) -> Time {
        self.clips().map(Clip::end).max().unwrap_or(Time::ZERO)
    }

    /// Что в монтаже видно и слышно.
    pub(in crate::model::project) fn streams(&self) -> MediaStreams {
        let shows = |stream| {
            self.clips()
                .any(|clip| !clip.is_adjustment() && clip.stream() == stream)
        };
        MediaStreams {
            video: shows(MediaKind::Video),
            audio: shows(MediaKind::Audio),
        }
    }

    /// Один ли это монтаж в памяти.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        self.0.is_same(other.0)
    }

    pub(super) fn has_same_markers(&self, other: &Self) -> bool {
        self.0.markers.is_same(&other.0.markers)
    }

    pub(super) fn has_same_transitions(&self, other: &Self) -> bool {
        self.0.transitions.is_same(&other.0.transitions)
    }

    /// Байты списков маркеров и переходов, которых у `other` нет.
    pub(super) fn lists_apart(&self, other: Option<&Self>) -> usize {
        let has_markers = other.is_some_and(|other| self.has_same_markers(other));
        let has_transitions = other.is_some_and(|other| self.has_same_transitions(other));
        let markers = if has_markers {
            0
        } else {
            self.0.markers.heap()
        };
        let transitions = if has_transitions {
            0
        } else {
            self.0.transitions.heap()
        };
        markers + transitions
    }

    /// Тот же монтаж для другого документа: копируется указатель.
    fn to_shared(self) -> Shared<Montage> {
        self.0.clone()
    }
}

/// Составные клипы проекта и полка закрытых монтажей.
#[derive(Debug, Clone, Default)]
pub(super) struct Compounds {
    list: Shared<Vec<Compound>>,
    /// Все монтажи, кроме открытого.
    shelf: Shared<BTreeMap<SequenceId, Shared<Montage>>>,
    /// Ручки каждой графики, какими их видно снаружи. Не часть документа: находятся после каждой правки.
    faces: Shared<BTreeMap<(CompoundId, Option<Id>), Face>>,
}

compares!(Compound {
    name, length, streams, file, outside, ends, chart, frame, template;
    // Виды — объекты со своими именами.
    id, looks
});

impl Compounds {
    pub(in crate::model::project) fn find_mut(&mut self, id: CompoundId) -> Option<&mut Compound> {
        self.list.iter_mut().find(|compound| compound.id == id)
    }

    pub(super) fn has_same_list(&self, other: &Self) -> bool {
        self.list.is_same(&other.list)
    }

    /// Те же ли это списки в памяти. Найденные ручки сюда входят: от услышанного они меняются, а документ — нет.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        self.list.is_same(&other.list)
            && self.shelf.is_same(&other.shelf)
            && self.faces.is_same(&other.faces)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn face(&self, id: CompoundId) -> &[FaceKnob] {
        self.faces.get(&(id, None)).map_or(&[], |face| face)
    }

    /// Запоминает ручки графики. Те же самые остаются под прежним адресом: копиям незачем меняться.
    pub(super) fn remember_face(
        &mut self,
        id: (CompoundId, Option<Id>),
        face: Vec<FaceKnob>,
    ) -> Face {
        match self.faces.get(&id) {
            Some(known) if **known == *face => Arc::clone(known),
            _ => {
                let face = Face::from(face);
                self.faces.insert(id, Arc::clone(&face));
                face
            }
        }
    }
}

impl Compounds {
    /// Байты списков, которых у `other` нет. Сами монтажи сюда не входят.
    pub(super) fn weight_apart(&self, other: &Self, parts: &mut PartsApart) -> usize {
        let shelf = if self.shelf.is_same(&other.shelf) {
            0
        } else {
            self.shelf.len() * size_of::<(SequenceId, Shared<Montage>)>()
        };
        let faces = if self.faces.is_same(&other.faces) {
            0
        } else {
            let faces = self.faces.iter();
            let own = faces.filter(|(id, face)| {
                let known = other.faces.get(id);
                !known.is_some_and(|known| Arc::ptr_eq(known, face))
            });
            own.map(|(_, face)| size_of_val(&**face)).sum()
        };
        let list = if self.list.is_same(&other.list) {
            0
        } else {
            let looks = self.list.iter().map(|entry| {
                let known = other.list.iter().find(|known| known.id == entry.id);
                looks::clips_apart(entry, known, parts)
            });
            self.list.heap() + looks.sum::<usize>()
        };
        shelf + faces + list
    }

    /// Возвращает общими с `before` монтажи и списки, которые правка скопировала, но не изменила.
    pub(super) fn rejoin(&mut self, before: &Self) {
        if !self.shelf.is_same(&before.shelf) {
            for (sequence, montage) in self.shelf.iter_mut() {
                if let Some(known) = before.shelf.get(sequence) {
                    rejoin_montage(montage, known);
                }
            }
            self.shelf.rejoin(&before.shelf);
        }
        self.list.rejoin(&before.list);
        self.faces.rejoin(&before.faces);
    }
}

impl Project {
    /// Монтаж, дорожки которого сейчас отдаёт [`Project::tracks`].
    pub const fn open_sequence(&self) -> SequenceId {
        self.standing.place.sequence
    }

    pub fn has_sequence(&self, sequence: SequenceId) -> bool {
        sequence == self.open_sequence() || self.compounds.shelf.contains_key(&sequence)
    }

    /// Открывает монтаж в этой копии. Содержимое проекта не меняется.
    pub(crate) fn enter_sequence(&mut self, sequence: SequenceId) -> Result<(), CompoundOpError> {
        let shown = self.open_sequence();
        if sequence == shown {
            return Ok(());
        }
        let opened = self
            .compounds
            .shelf
            .remove(&sequence)
            .ok_or(CompoundOpError::NotFound)?;
        let closed = std::mem::replace(&mut self.montage, opened);
        self.compounds.shelf.insert(shown, closed);
        self.standing.place.sequence = sequence;
        self.standing.place.look = None;
        Ok(())
    }

    /// Копия проекта, открытая на другом монтаже: ею пользуются показ и запись.
    pub fn opened_at(&self, sequence: SequenceId) -> Result<Self, CompoundOpError> {
        let mut copy = self.clone();
        copy.enter_sequence(sequence)?;
        Ok(copy)
    }

    /// Правит закрытый монтаж теми же командами, что и открытый.
    pub(super) fn in_sequence<R>(
        &mut self,
        sequence: SequenceId,
        edit: impl FnOnce(&mut Self) -> R,
    ) -> Result<R, CompoundOpError> {
        let shown = self.standing.place;
        self.enter_sequence(sequence)?;
        let result = edit(self);
        self.enter_sequence(shown.sequence)?;
        self.standing.place.look = shown.look;
        Ok(result)
    }

    /// Убирает пустые дорожки из всех монтажей сразу.
    pub(super) fn sweep_every_sequence(&mut self) -> TrackCleanup {
        let sequences: Vec<SequenceId> = self.sequences().map(|(sequence, _)| sequence).collect();
        let mut total = TrackCleanup::NothingToRemove;
        for sequence in sequences {
            if self.in_sequence(sequence, |project| project.remove_tracks(|_| true))
                == Ok(TrackCleanup::Removed)
            {
                total = TrackCleanup::Removed;
            }
        }
        total
    }

    pub fn montage(&self, sequence: SequenceId) -> Option<MontageView<'_>> {
        if sequence == self.open_sequence() {
            return Some(MontageView(&self.montage));
        }
        self.compounds.shelf.get(&sequence).map(MontageView)
    }

    /// Графика ли это: всё, что внутри видно, нарисовал сам редактор. Такой клип держат за рамку вокруг
    /// деталей, а не за целый кадр.
    pub fn is_graphic(&self, compound: CompoundId) -> bool {
        let Some(montage) = self.montage(SequenceId::Compound(compound)) else {
            return false;
        };
        self.are_drawn(montage.clips())
    }

    /// Нарисовал ли сам редактор всё, что видно у этих клипов.
    pub fn are_drawn<'a>(&self, clips: impl Iterator<Item = &'a Clip>) -> bool {
        let mut seen = clips.filter(|clip| clip.has_place()).peekable();
        seen.peek().is_some()
            && seen.all(|clip| match clip.content() {
                ClipContent::Text { .. }
                | ClipContent::Shape(_)
                | ClipContent::Simulation(_)
                | ClipContent::Matter
                | ClipContent::Group { .. }
                | ClipContent::Force => true,
                // Составной клип сам себя не содержит, поэтому спуск кончается.
                ClipContent::Compound(inner) => self.is_graphic(*inner),
                ClipContent::Media(_) | ClipContent::Adjustment | ClipContent::Instrument(_) => {
                    false
                }
            })
    }

    /// Новый титр или фигура внутри составного клипа его не удлиняет: кончается вместе с ним. У самого
    /// конца, где на такой клип осталось слишком мало, он остаётся своей длины.
    pub fn fitted_inside(&self, spec: ClipSpec) -> ClipSpec {
        const LEAST: i64 = crate::model::time::TICKS_PER_SECOND / 2;
        let range = spec.timeline;
        let end = self.content_duration();
        let room = end.ticks() - range.start().ticks();
        if self.open_sequence() == SequenceId::Root || room < LEAST || range.end() <= end {
            return spec;
        }
        ClipSpec {
            timeline: TimeRange::assume(range.start(), end),
            ..spec
        }
    }

    /// Все монтажи проекта: главный, затем составные клипы в порядке появления.
    pub fn sequences(&self) -> impl Iterator<Item = (SequenceId, MontageView<'_>)> {
        std::iter::once(SequenceId::Root)
            .chain(
                self.compounds
                    .list
                    .iter()
                    .map(|compound| SequenceId::Compound(compound.id)),
            )
            .filter_map(|sequence| Some((sequence, self.montage(sequence)?)))
    }

    /// Клип монтажа `sequence`, открыт тот или нет.
    pub(crate) fn clip_in(&self, sequence: SequenceId, clip: ClipId) -> Option<&Clip> {
        let mut clips = self.montage(sequence)?.clips();
        clips.find(|known| known.id == clip)
    }

    /// То же для правки, которая не меняет ни места, ни длины клипа.
    pub(in crate::model::project) fn clip_in_mut(
        &mut self,
        sequence: SequenceId,
        clip: ClipId,
    ) -> Option<&mut Clip> {
        if sequence == self.open_sequence() {
            return self.clip_mut(clip);
        }
        // Полка отделяется целиком, поэтому сначала спрашивают, есть ли на ней такой клип.
        self.clip_in(sequence, clip)?;
        self.compounds.shelf.get_mut(&sequence)?.clip_mut(clip)
    }

    /// Клипы всех монтажей, а не только открытого.
    pub fn clips_everywhere(&self) -> impl Iterator<Item = &Clip> {
        self.sequences().flat_map(|(_, montage)| montage.clips())
    }

    /// Клипы, какими их видно в видах графики, кроме первого.
    pub fn look_clips(&self) -> impl Iterator<Item = &Clip> {
        let looks = self.compounds().iter().flat_map(Compound::looks);
        looks.flat_map(Look::clips)
    }

    /// Эффекты всех клипов и переходов проекта.
    pub fn effect_kinds_everywhere(&self) -> impl Iterator<Item = &EffectKind> {
        let joined = self
            .sequences()
            .flat_map(|(_, montage)| montage.transitions());
        self.clips_everywhere()
            .chain(self.look_clips())
            .flat_map(Clip::effect_kinds)
            .chain(joined.map(Transition::kind))
            .chain(self.source_corrections().map(EffectInstance::kind))
    }

    /// Дорожка любого монтажа: номера дорожек во всём проекте разные.
    pub(crate) fn track_anywhere(&self, id: TrackId) -> Option<&Track> {
        self.sequences()
            .flat_map(|(_, montage)| montage.tracks())
            .find(|track| track.id() == id)
    }

    pub fn compounds(&self) -> &[Compound] {
        &self.compounds.list
    }

    pub fn compound(&self, id: CompoundId) -> Option<&Compound> {
        self.compounds
            .list
            .iter()
            .find(|compound| compound.id == id)
    }

    /// Содержит ли составной клип `outer` составной клип `inner` — сам или через другие.
    pub fn compound_contains(&self, outer: CompoundId, inner: CompoundId) -> bool {
        let mut pending = vec![outer];
        let mut seen = Vec::new();
        while let Some(current) = pending.pop() {
            if current == inner {
                return true;
            }
            if seen.contains(&current) {
                continue;
            }
            seen.push(current);
            pending.extend(
                self.montage(SequenceId::Compound(current))
                    .into_iter()
                    .flat_map(|montage| montage.clips())
                    .filter_map(Clip::compound),
            );
        }
        false
    }

    /// Можно ли положить составной клип в открытый монтаж: сам в себя он не входит.
    pub fn ensure_compound_fits(&self, id: CompoundId) -> Result<(), ClipOpError> {
        if self.compound(id).is_none() {
            return Err(ClipOpError::CompoundNotFound);
        }
        match self.open_sequence() {
            SequenceId::Compound(open) if self.compound_contains(id, open) => {
                Err(ClipOpError::CompoundIntoItself)
            }
            SequenceId::Compound(_) | SequenceId::Root => Ok(()),
        }
    }

    /// Заводит составной клип с готовым содержимым.
    fn add_compound(&mut self, name: String, montage: Montage) -> CompoundId {
        let id = self.ids.compound();
        let sequence = SequenceId::Compound(id);
        self.compounds.shelf.insert(sequence, montage.into());
        let (length, streams) = self
            .montage(sequence)
            .map(|montage| (montage.duration(), montage.streams()))
            .unwrap_or((Time::ZERO, NO_STREAMS));
        self.compounds
            .list
            .push(Compound::restored(id, name, length, streams));
        id
    }

    /// Заводит пустой составной клип при чтении файла; содержимое кладут следом.
    pub(super) fn restore_compound(&mut self, compound: Compound) {
        self.compounds
            .shelf
            .insert(SequenceId::Compound(compound.id), Shared::default());
        self.compounds.list.push(compound);
    }

    /// Одинаково ли содержимое всех монтажей; какой из них открыт, значения не имеет.
    pub(super) fn same_montages(&self, other: &Self) -> bool {
        self.compounds.list == other.compounds.list
            && self
                .sequences()
                .map(|(_, montage)| montage)
                .eq(other.sequences().map(|(_, montage)| montage))
    }
}

impl Clip {
    /// Составной клип, который показывает этот клип.
    pub fn compound(&self) -> Option<CompoundId> {
        match self.content {
            ClipContent::Compound(id) => Some(id),
            ClipContent::Media(_)
            | ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Instrument(_)
            | ClipContent::Force => None,
        }
    }

    /// Есть ли у клипа материал со своим временем: файл, составной клип или расчёт. Титр и слой его
    /// не имеют и тянутся на любую длину.
    pub fn has_material(&self) -> bool {
        match self.content {
            ClipContent::Media(_)
            | ClipContent::Compound(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter => true,
            // Ноты лежат на шкале паттерна, а удары — на самом монтаже: ни сдвинуть под клипом, ни ускорить их нельзя.
            ClipContent::Instrument(ref performance) => performance.hits().is_none(),
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Force => false,
        }
    }
}

impl Project {
    /// Сколько материала есть у клипа. `None` — материала нет, или он не кончается: у графики после
    /// конца стоит последний кадр, поэтому её тянут сколько угодно, а внутри ничего не меняется.
    pub fn material_length(&self, clip: &Clip) -> Option<Time> {
        match clip.content() {
            ClipContent::Media(media) => self.media_source(*media).map(|source| source.duration()),
            ClipContent::Compound(compound) if self.is_graphic(*compound) => None,
            ClipContent::Compound(compound) => self.compound(*compound).map(Compound::length),
            // Снег идёт, пока на него смотрят. Клип с инструментом тянут и за последнюю ноту: там тихо.
            ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Instrument(_)
            | ClipContent::Force => None,
        }
    }
}

weighs!(Compound {
    heap: [name, file, outside, looks, chart],
    lists: [],
    plain: [id, length, streams, ends, frame, template],
    shared: [],
});

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
