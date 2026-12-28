//! Обход двух снимков документа: какие объекты появились, ушли и что поменялось у остальных.
//!
//! Неизменённое у снимков общее, и обход пропускает его по указателям: правка одного клипа не заставляет сверять
//! остальные тысячи.
mod clips;
mod leans;
mod music;

use super::{
    Clip, Compound, Look, Project, SequenceId, Track, compound::MontageView, frames::FrameFormat,
    parts, place::Place, writing::Earlier,
};
use crate::model::{
    copies::Copies,
    creative::{EffectInstance, Transition},
    difference::{Compare, Detail, DocumentObject, ObjectChange, Property, Touched},
    dispute::{Claims, Written},
    ids::{ClipId, MarkerId, TrackId, TransitionId},
    inherit::is_reordered,
    instrument::Instrument,
    labour,
    marker::Marker,
    mask::Mask,
    media::MediaSource,
    pattern::{Note, Pattern},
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
struct Found {
    written: Vec<Written>,
    detail: Detail,
    /// Внутри чего сейчас идёт обход, от ближнего хозяина к дальнему.
    holders: Vec<DocumentObject>,
}

/// Монтаж, вид и формат тоже хозяева: убрать их — убрать и то, что в них лежит.
fn holders_of(place: Place) -> impl Iterator<Item = DocumentObject> {
    let compound = match place.sequence {
        SequenceId::Compound(compound) => Some(compound),
        SequenceId::Root => None,
    };
    let look = compound.zip(place.look);
    let look = look.map(|(compound, look)| DocumentObject::Look { compound, look });
    let format = place.format.map(DocumentObject::Format);
    let compound = compound.map(DocumentObject::Compound);
    look.into_iter().chain(compound).chain(format)
}

impl Found {
    const fn with(detail: Detail) -> Self {
        Self {
            written: Vec::new(),
            detail,
            holders: Vec::new(),
        }
    }

    fn note(&mut self, place: Place, object: DocumentObject, change: ObjectChange) {
        self.note_held(place, object, change, None);
    }

    /// То же об объекте, который положили на другой: на дорожку.
    fn note_held(
        &mut self,
        place: Place,
        object: DocumentObject,
        change: ObjectChange,
        put_on: Option<DocumentObject>,
    ) {
        if change != ObjectChange::Changed(Vec::new()) {
            let mut holders: Vec<_> = put_on.into_iter().chain(holders_of(place)).collect();
            holders.extend(&self.holders);
            holders.retain(|holder| *holder != object);
            // Вид и его графика названы и обходом, и самим местом.
            holders.sort_unstable();
            holders.dedup();
            self.written.push(Written {
                object,
                place,
                change,
                holders,
                leans: Vec::new(),
            });
        }
    }

    /// Стал ли другим сам список. В отчёте это любая перемена его состава, а записано в нём только то, что переставили:
    /// о новом и убранном уже сказано под их именами, и двое, добавившие каждый своё, друг другу не мешают.
    fn is_other_list<K: Ord>(
        &self,
        now: impl Iterator<Item = K>,
        was: impl Iterator<Item = K>,
    ) -> bool {
        match self.detail {
            Detail::Report => !now.eq(was),
            Detail::Writes => is_reordered(now, was),
        }
    }

    /// Сверяет объекты одного вида по номерам. `None` со стороны «было» — объект новый, со стороны «стало» — ушёл.
    fn compare<K: Ord + Copy, T: Copy>(
        &mut self,
        sides: Both<BTreeMap<K, T>>,
        address: impl Fn(K, T) -> (Place, DocumentObject),
        changes: impl FnMut(&mut Self, Both<Option<T>>) -> Vec<Property>,
    ) {
        self.compare_put(sides, address, |_| None, changes);
    }

    /// То же, когда объект кладут на другой: клип — на дорожку. `put_on` отвечает, на что его положила эта перемена: убрать
    /// это — спорить с тем, кто клал. Пока клип просто лежит, дорожка ему не хозяйка: её убирают вместе с ним или увезя его.
    fn compare_put<K: Ord + Copy, T: Copy>(
        &mut self,
        [before, after]: Both<BTreeMap<K, T>>,
        address: impl Fn(K, T) -> (Place, DocumentObject),
        put_on: impl Fn(Both<Option<T>>) -> Option<DocumentObject>,
        mut changes: impl FnMut(&mut Self, Both<Option<T>>) -> Vec<Property>,
    ) {
        let gone = before.iter().filter(|(key, _)| !after.contains_key(key));
        for (key, item) in after.iter().chain(gone) {
            let (was, now) = (before.get(key).copied(), after.get(key).copied());
            let (place, object) = address(*key, *item);
            let depth = self.holders.len();
            self.holders.push(object);
            let mut inside = changes(self, [was, now]);
            self.holders.truncate(depth);
            let change = match (was, now) {
                (None, _) => ObjectChange::Created,
                (_, None) => ObjectChange::Removed,
                (Some(was), Some(_)) => {
                    // Свёрнутый клип уходит в другой монтаж под прежним номером. Правка, которая застала его в старом, туда
                    // не дошла бы, поэтому спорят о нём целиком.
                    let has_left = address(*key, was).0.sequence != place.sequence;
                    inside.extend(has_left.then_some(Property::Field("montage")));
                    ObjectChange::Changed(inside)
                }
            };
            self.note_held(place, object, change, put_on([was, now]));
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
        let mut changed = own_changes(own);
        if let (Detail::Writes, [Some(was), Some(now)]) = (self.detail, tracks) {
            // Имя «V2» придумала программа, и соседние она переименовывает сама.
            let is_automatic = now.has_automatic_name() && was.has_automatic_name();
            changed.retain(|one| match one {
                Property::Field("name") => !is_automatic,
                other => *other != Property::Field("mix"),
            });
            changed.extend(now.mix.fields_since(&was.mix).map(Property::Field));
        }
        changed.into_iter().chain(effects).collect()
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
                    let place = place(look.id());
                    match found.detail {
                        Detail::Report => found.look_clips(place, montages, looks),
                        Detail::Writes => found.own_look_clips(place, montages, looks),
                    }
                }
                own_changes(looks)
            },
        );
        let is_first_other = lists[0].first().map(Look::id) != lists[1].first().map(Look::id);
        let [was, now] = lists.map(|list| list.iter().map(Look::id));
        self.is_other_list(now, was) || is_first_other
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
        ("instrument", Instrument::FIELDS),
        ("pattern", Pattern::FIELDS),
        ("note", Note::FIELDS),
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
        let found = self.differences_from(before, Detail::Report).into_iter();
        let touched = found.map(|one| Touched {
            object: one.object,
            place: one.place,
            change: one.change,
        });
        touched.collect()
    }

    /// Какие части документа заняла правка, превратившая `before` в этот снимок. Выведенное из остального сюда не входит:
    /// его посчитают заново, что бы ни сошлось.
    pub fn claims_since(&self, before: &Self) -> Claims {
        Claims::of(self.written_since(before))
    }

    /// Те же перемены до раскладки по частям: каждая помнит и свойство, и на что опирается.
    pub(super) fn written_since(&self, before: &Self) -> Vec<Written> {
        let mut written = self.differences_from(before, Detail::Writes);
        self.note_leans(before, &mut written);
        written
    }

    /// Стоят ли виды графики на том же содержимом. Сам вид мог и не поменяться, а своё в нём — да: в основе поставили ключ, вид
    /// остался без него, и теперь это уже его отличие.
    fn has_same_ground_under_looks(&self, before: &Self) -> bool {
        let with_looks = self.compounds().iter();
        let mut with_looks = with_looks.filter(|graphic| graphic.looks().len() > 1);
        with_looks.all(|graphic| {
            let inside = SequenceId::Compound(graphic.id());
            let montages = [self, before].map(|document| document.montage(inside));
            matches!(montages, [Some(now), Some(was)] if now.is_same(&was))
        })
    }

    fn differences_from(&self, before: &Self, detail: Detail) -> Vec<Written> {
        labour::note();
        let mut found = Found::with(detail);
        let mut own = self.own_changes_since(before);
        if detail == Detail::Writes {
            // Формат — свой объект, и переставлять их негде.
            own.retain(|one| *one != Property::Field("formats"));
        }
        found.note(
            Place::MAIN,
            DocumentObject::Project,
            ObjectChange::Changed(own),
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
        found.compare_put(
            [was.clips, now.clips],
            |clip, placed| (placed.place, DocumentObject::Clip(clip)),
            |[was, now]| {
                let was = was.map(|placed| placed.track);
                let now = now.map(|placed| placed.track);
                now.filter(|_| now != was).map(DocumentObject::Track)
            },
            Found::placed_clip,
        );
        found.compare_plain(
            [was.transitions, now.transitions],
            DocumentObject::Transition,
        );
        found.compare_plain([was.markers, now.markers], DocumentObject::Marker);
        found.written
    }

    fn own_changes_since(&self, before: &Self) -> Vec<Property> {
        let settings = self.settings.edits_since(before.settings);
        let settings = settings.iter().map(|edit| edit.property());
        let formats = self.formats.own_changes_since(&before.formats);
        let fixes = self.speech_fixes != before.speech_fixes;
        let fixes = fixes.then_some(Property::Field("speech_fixes"));
        let music = self.music.changed_since(&before.music);
        settings.chain(formats).chain(fixes).chain(music).collect()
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
        if !self.band.is_same(&before.band) {
            found.band(both.map(Self::band));
        }
        let looks_stand_alike =
            found.detail == Detail::Report || self.has_same_ground_under_looks(before);
        if !self.compounds.has_same_list(&before.compounds) || !looks_stand_alike {
            found.compare(
                both.map(|one| by_number(Place::MAIN, one.compounds(), Compound::id)),
                |compound, (place, _)| (place, DocumentObject::Compound(compound)),
                |found, graphics| {
                    let graphics = graphics.map(|one| one.map(|(_, graphic)| graphic));
                    let looks = found.looks(both, graphics);
                    let looks = looks.then_some(Property::Field("looks"));
                    let mut changed = own_changes(graphics);
                    if found.detail == Detail::Writes {
                        // Какие в графике потоки, видно по содержимому. Длина тоже следует из него, но на ней стоят копии.
                        changed.retain(|one| *one != Property::Field("streams"));
                    }
                    changed.into_iter().chain(looks).collect()
                },
            );
        }
    }
}

#[cfg(test)]
#[path = "difference_tests.rs"]
mod tests;
