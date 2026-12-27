//! Обход двух снимков документа: какие объекты появились, ушли и что поменялось у остальных.
//!
//! Неизменённое у снимков общее, и обход пропускает его по указателям: правка одного клипа не заставляет сверять
//! остальные тысячи.
mod clips;

use super::{
    Clip, Compound, Look, Project, SequenceId, Track, compound::MontageView, frames::FrameFormat,
    parts, place::Place, writing::Earlier,
};
use crate::model::{
    copies::Copies,
    creative::{EffectInstance, Transition},
    difference::{Compare, DocumentObject, ObjectChange, Property, Touched},
    ids::{ClipId, MarkerId, TrackId, TransitionId},
    marker::Marker,
    mask::Mask,
    media::MediaSource,
    shape::Shape,
    simulation::Simulation,
    table::Table,
    tracking::TrackedObject,
};
use std::{collections::BTreeMap, ops::Deref};

/// То, что было, и то, что стало.
type Both<T> = [T; 2];

/// Клип на своей дорожке.
#[derive(Clone, Copy)]
struct Placed<'a> {
    place: Place,
    track: TrackId,
    clip: &'a Clip,
}

/// Что есть в снимке, а у второго другое или отсутствует. Порядок дорожек не сверяется: готовые дорожки местами не
/// меняются.
#[derive(Default)]
struct Apart<'a> {
    tracks: BTreeMap<TrackId, (Place, &'a Track)>,
    clips: BTreeMap<ClipId, Placed<'a>>,
    markers: BTreeMap<MarkerId, (Place, &'a Marker)>,
    transitions: BTreeMap<TransitionId, (Place, &'a Transition)>,
}

impl<'a> Apart<'a> {
    fn between(one: &'a Project, other: &Project) -> Self {
        let mut apart = Self::default();
        for (sequence, montage) in one.sequences() {
            let twin = other.montage(sequence);
            if !twin.is_some_and(|twin| twin.is_same(&montage)) {
                apart.take(Place::of(sequence), &montage, twin.as_ref());
            }
        }
        apart
    }

    fn take(&mut self, place: Place, montage: &MontageView<'a>, twin: Option<&MontageView<'_>>) {
        let earlier = Earlier::new(twin.map_or(&[], MontageView::tracks));
        for (row, track) in montage.tracks().iter().enumerate() {
            let twin = earlier.track(row, track.id());
            if !twin.is_some_and(|twin| twin.is_same(track)) {
                self.tracks.insert(track.id(), (place, track));
                self.take_clips(place, track, twin);
            }
        }
        if !twin.is_some_and(|twin| twin.has_same_markers(montage)) {
            self.markers
                .extend(by_number(place, montage.markers(), Marker::id));
        }
        if !twin.is_some_and(|twin| twin.has_same_transitions(montage)) {
            let transitions = by_number(place, montage.transitions(), Transition::id);
            self.transitions.extend(transitions);
        }
    }

    /// Клипы дорожки, которых под тем же указателем у её близнеца нет. Остальные в списки не попадают: их тысячи.
    fn take_clips(&mut self, place: Place, track: &'a Track, twin: Option<&Track>) {
        let earlier = Earlier::new(twin.map_or(&[], std::slice::from_ref));
        for (at, clip) in track.clips().iter().enumerate() {
            let known = earlier.clip(0, at, clip);
            if !known.is_some_and(|known| known.is_same(clip)) {
                let track = track.id();
                self.clips.insert(clip.id(), Placed { place, track, clip });
            }
        }
    }
}

/// Найденные отличия.
#[derive(Default)]
struct Found(Vec<Touched>);

impl Found {
    fn note(&mut self, place: Place, object: DocumentObject, change: ObjectChange) {
        if change != ObjectChange::Changed(Vec::new()) {
            self.0.push(Touched {
                object,
                place,
                change,
            });
        }
    }

    /// Сверяет объекты одного вида по номерам. `None` со стороны «было» — объект новый, со стороны «стало» — ушёл.
    fn compare<K: Ord + Copy, T: Copy>(
        &mut self,
        [before, after]: Both<BTreeMap<K, T>>,
        address: impl Fn(K, T) -> (Place, DocumentObject),
        mut changes: impl FnMut(&mut Self, Both<Option<T>>) -> Vec<Property>,
    ) {
        let gone = before.iter().filter(|(key, _)| !after.contains_key(key));
        for (key, item) in after.iter().chain(gone) {
            let (was, now) = (before.get(key).copied(), after.get(key).copied());
            let inside = changes(self, [was, now]);
            let change = match (was, now) {
                (None, _) => ObjectChange::Created,
                (_, None) => ObjectChange::Removed,
                (Some(_), Some(_)) => ObjectChange::Changed(inside),
            };
            let (place, object) = address(*key, *item);
            self.note(place, object, change);
        }
    }

    /// Объекты, у которых внутри других объектов нет.
    fn compare_plain<K: Ord + Copy, T: Compare>(
        &mut self,
        lists: Both<BTreeMap<K, (Place, &T)>>,
        name: impl Fn(K) -> DocumentObject,
    ) {
        self.compare(
            lists,
            |key, (place, _)| (place, name(key)),
            |_, both| own_changes(both.map(|one| one.map(|(_, item)| item))),
        );
    }

    fn track(&mut self, place: Place, tracks: Both<Option<&Track>>) -> Vec<Property> {
        let effects = self.effects(place, tracks.map(|one| one.map(Track::effects)));
        let own = tracks.map(|one| one.map(|track| -> &parts::Track { track }));
        own_changes(own).into_iter().chain(effects).collect()
    }

    /// Виды графики. Отвечает, поменялся ли сам их список.
    fn looks(&mut self, documents: Both<&Project>, graphics: Both<Option<&Compound>>) -> bool {
        let lists = graphics.map(|one| one.map(Compound::looks).unwrap_or_default());
        let of_graphic = |(document, graphic): (_, Option<&Compound>)| {
            let sequence = SequenceId::Compound(graphic?.id());
            Project::montage(document, sequence)
        };
        let [was, now] = documents;
        let montages = [(was, graphics[0]), (now, graphics[1])].map(of_graphic);
        let Some(compound) = graphics.into_iter().flatten().next().map(Compound::id) else {
            return false;
        };
        let inside = Place::of(SequenceId::Compound(compound));
        let place = |look| Place {
            look: Some(look),
            ..inside
        };
        self.compare(
            lists.map(|list| list.iter().map(|look| (look.id(), look)).collect()),
            |look, _| (place(look), DocumentObject::Look { compound, look }),
            |found, looks| {
                if let Some(look) = looks.into_iter().flatten().next() {
                    found.look_clips(place(look.id()), montages, looks);
                }
                own_changes(looks)
            },
        );
        let [was, now] = lists.map(|list| list.iter().map(Look::id));
        !was.eq(now)
    }
}

/// Поля, о перемене которых скажет [`Project::touched_since`], по видам объектов. По этому списку сверяют чтения: у
/// каждого названного поля обязано быть место, где его видно.
pub fn compared_fields() -> Vec<(&'static str, &'static [&'static str])> {
    vec![
        ("clip", parts::Clip::FIELDS),
        ("clip", Copies::FIELDS),
        ("clip", Simulation::FIELDS),
        ("clip", Shape::FIELDS),
        ("track", parts::Track::FIELDS),
        ("effect", EffectInstance::FIELDS),
        ("mask", Mask::FIELDS),
        ("transition", Transition::FIELDS),
        ("marker", Marker::FIELDS),
        ("media", <MediaSource as Deref>::Target::FIELDS),
        ("compound", Compound::FIELDS),
        ("look", Look::FIELDS),
        ("format", FrameFormat::FIELDS),
        ("table", Table::FIELDS),
        ("tracked_object", TrackedObject::FIELDS),
    ]
}

/// Поля, которые поменялись у объекта. У нового и у ушедшего называть их незачем.
fn own_changes<T: Compare>([was, now]: Both<Option<&T>>) -> Vec<Property> {
    let both = was.zip(now);
    both.map_or_else(Vec::new, |(was, now)| now.changed_since(was))
}

fn by_number<'a, T: 'a, K: Ord>(
    place: Place,
    items: impl IntoIterator<Item = &'a T>,
    id: impl Fn(&T) -> K,
) -> BTreeMap<K, (Place, &'a T)> {
    let items = items.into_iter();
    items.map(|item| (id(item), (place, item))).collect()
}

impl Project {
    /// Чем этот снимок отличается от `before`: по строке на объект и место, без повторов.
    pub fn touched_since(&self, before: &Self) -> Vec<Touched> {
        let mut found = Found::default();
        found.note(
            Place::MAIN,
            DocumentObject::Project,
            ObjectChange::Changed(self.own_changes_since(before)),
        );
        self.compare_registers(before, &mut found);
        let (was, now) = (Apart::between(before, self), Apart::between(self, before));
        found.compare(
            [was.tracks, now.tracks],
            |track, (place, _)| (place, DocumentObject::Track(track)),
            |found, both| {
                let place = both.into_iter().flatten().next();
                let place = place.map_or(Place::MAIN, |(place, _)| place);
                found.track(place, both.map(|one| one.map(|(_, track)| track)))
            },
        );
        found.compare(
            [was.clips, now.clips],
            |clip, placed| (placed.place, DocumentObject::Clip(clip)),
            Found::placed_clip,
        );
        found.compare_plain(
            [was.transitions, now.transitions],
            DocumentObject::Transition,
        );
        found.compare_plain([was.markers, now.markers], DocumentObject::Marker);
        found.0
    }

    fn own_changes_since(&self, before: &Self) -> Vec<Property> {
        let settings = self.settings.edits_since(before.settings);
        let settings = settings.iter().map(|edit| edit.property());
        let formats = self.formats.own_changes_since(&before.formats);
        let fixes = self.speech_fixes != before.speech_fixes;
        let fixes = fixes.then_some(Property::Field("speech_fixes"));
        settings.chain(formats).chain(fixes).collect()
    }

    /// Форматы, файлы, предметы, таблицы и составные клипы: они ни в одном монтаже не стоят.
    fn compare_registers(&self, before: &Self, found: &mut Found) {
        let both = [before, self];
        found.compare_plain(
            both.map(|one| by_number(Place::MAIN, one.formats.iter(), FrameFormat::id)),
            DocumentObject::Format,
        );
        if !self.media.is_same(&before.media) {
            found.compare(
                both.map(|one| by_number(Place::MAIN, one.media_sources(), MediaSource::id)),
                |media, (place, _)| (place, DocumentObject::Media(media)),
                |found, both| {
                    let sources = both.map(|one| one.map(|(_, source)| source));
                    if let [Some(was), Some(now)] = sources
                        && was.is_same(now)
                    {
                        return Vec::new();
                    }
                    let common = sources.map(|one| one.map(MediaSource::corrections));
                    let common = found.effects(Place::MAIN, common);
                    let own = sources.map(|one| one.map(|source| -> &_ { &**source }));
                    own_changes(own).into_iter().chain(common).collect()
                },
            );
        }
        if !self.objects.is_same(&before.objects) {
            found.compare_plain(
                both.map(|one| by_number(Place::MAIN, one.objects.iter(), TrackedObject::id)),
                DocumentObject::Tracked,
            );
        }
        if !self.tables.is_same(&before.tables) {
            found.compare_plain(
                both.map(|one| by_number(Place::MAIN, one.tables.iter(), Table::id)),
                DocumentObject::Table,
            );
        }
        if !self.compounds.has_same_list(&before.compounds) {
            found.compare(
                both.map(|one| by_number(Place::MAIN, one.compounds(), Compound::id)),
                |compound, (place, _)| (place, DocumentObject::Compound(compound)),
                |found, graphics| {
                    let graphics = graphics.map(|one| one.map(|(_, graphic)| graphic));
                    let looks = found.looks(both, graphics);
                    let looks = looks.then_some(Property::Field("looks"));
                    own_changes(graphics).into_iter().chain(looks).collect()
                },
            );
        }
    }
}

#[cfg(test)]
#[path = "difference_tests.rs"]
mod tests;
