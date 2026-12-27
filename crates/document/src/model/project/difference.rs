//! Обход двух снимков документа: какие объекты появились, ушли и что поменялось у остальных.
//!
//! Неизменённое у снимков общее, и обход пропускает его по указателям: правка одного клипа не заставляет сверять
//! остальные тысячи.
use super::{Clip, Compound, Project, Track, compound::MontageView, parts};
use crate::model::{
    creative::{EffectInstance, EffectStack, Transition},
    difference::{Compare, DocumentObject, ObjectChange, Property, Touched},
    ids::{ClipId, MarkerId, TrackId, TransitionId},
    marker::Marker,
    mask::{Mask, MaskStack},
    media::MediaSource,
    table::Table,
    tracking::TrackedObject,
};
use std::collections::BTreeMap;

/// Что есть в снимке, а у второго другое или отсутствует. Порядок дорожек не сверяется: готовые дорожки местами не
/// меняются.
#[derive(Default)]
struct Apart<'a> {
    tracks: BTreeMap<TrackId, &'a Track>,
    clips: BTreeMap<ClipId, (TrackId, &'a Clip)>,
    markers: BTreeMap<MarkerId, &'a Marker>,
    transitions: BTreeMap<TransitionId, &'a Transition>,
}

impl<'a> Apart<'a> {
    fn between(one: &'a Project, other: &Project) -> Self {
        let mut apart = Self::default();
        for (sequence, montage) in one.sequences() {
            let twin = other.montage(sequence);
            if !twin.as_ref().is_some_and(|twin| twin.is_same(&montage)) {
                apart.take(&montage, twin.as_ref());
            }
        }
        apart
    }

    fn take(&mut self, montage: &MontageView<'a>, twin: Option<&MontageView<'_>>) {
        for track in montage.tracks() {
            let mut twins = twin.into_iter().flat_map(MontageView::tracks);
            if twins.any(|twin| twin.id() == track.id() && twin.is_same(track)) {
                continue;
            }
            self.tracks.insert(track.id(), track);
            let clips = track.clips().iter();
            self.clips
                .extend(clips.map(|clip| (clip.id(), (track.id(), clip))));
        }
        let markers = montage.markers().iter();
        self.markers.extend(markers.map(|one| (one.id(), one)));
        let transitions = montage.transitions().iter();
        self.transitions
            .extend(transitions.map(|one| (one.id(), one)));
    }
}

/// Найденные отличия.
#[derive(Default)]
struct Found(Vec<Touched>);

impl Found {
    fn note(&mut self, object: DocumentObject, change: ObjectChange) {
        if change != ObjectChange::Changed(Vec::new()) {
            self.0.push(Touched { object, change });
        }
    }

    /// Сверяет объекты одного вида по номерам. `None` со стороны «было» — объект новый, со стороны «стало» — ушёл.
    fn compare<K: Ord + Copy, T: Copy>(
        &mut self,
        [before, after]: [BTreeMap<K, T>; 2],
        name: impl Fn(K) -> DocumentObject,
        mut changes: impl FnMut(&mut Self, Option<T>, Option<T>) -> Vec<Property>,
    ) {
        let gone = before.keys().filter(|key| !after.contains_key(key));
        for key in after.keys().chain(gone) {
            let (was, now) = (before.get(key).copied(), after.get(key).copied());
            let inside = changes(self, was, now);
            let change = match (was, now) {
                (None, _) => ObjectChange::Created,
                (_, None) => ObjectChange::Removed,
                (Some(_), Some(_)) => ObjectChange::Changed(inside),
            };
            self.note(name(*key), change);
        }
    }

    /// Объекты, у которых внутри других объектов нет.
    fn compare_plain<K: Ord + Copy, T: Compare>(
        &mut self,
        lists: [BTreeMap<K, &T>; 2],
        name: impl Fn(K) -> DocumentObject,
    ) {
        self.compare(lists, name, |_, was, now| {
            let both = was.zip(now);
            both.map_or_else(Vec::new, |(was, now)| now.changed_since(was))
        });
    }

    /// Маски одного списка. Отвечает, поменялся ли сам список: его состав или порядок.
    fn masks(&mut self, stacks: [Option<&MaskStack>; 2]) -> bool {
        let lists = stacks.map(|stack| stack.map(MaskStack::masks).unwrap_or_default());
        self.compare_plain(
            lists.map(|list| by_number(list, Mask::id)),
            DocumentObject::Mask,
        );
        let [was, now] = lists.map(|list| list.iter().map(Mask::id));
        !was.eq(now)
    }

    /// Эффекты одного списка вместе с их масками. Папки — часть самого списка.
    fn effects(&mut self, stacks: [Option<&EffectStack>; 2]) -> Option<Property> {
        let lists = stacks.map(|stack| stack.map(EffectStack::instances).unwrap_or_default());
        self.compare(
            lists.map(|list| by_number(list, EffectInstance::id)),
            DocumentObject::Effect,
            |found, was, now| {
                let masks = [was, now].map(|one| one.map(EffectInstance::masks));
                let masks = found.masks(masks).then_some(Property::Field("masks"));
                let own = was.zip(now);
                let own = own.map_or_else(Vec::new, |(was, now)| now.all_changes_since(was));
                own.into_iter().chain(masks).collect()
            },
        );
        let folders = stacks.map(|stack| stack.map(EffectStack::folders).unwrap_or_default());
        let [was, now] = lists.map(|list| list.iter().map(EffectInstance::id));
        let is_other = !was.eq(now) || folders[0] != folders[1];
        is_other.then_some(Property::Field("effects"))
    }

    fn clip(
        &mut self,
        was: Option<(TrackId, &Clip)>,
        now: Option<(TrackId, &Clip)>,
    ) -> Vec<Property> {
        let is_same = |((_, was), (_, now)): ((_, &Clip), (_, &Clip))| was.is_same(now);
        let moved = was.zip(now).is_some_and(|(was, now)| was.0 != now.0);
        let mut changed = Vec::from_iter(moved.then_some(Property::Field("track")));
        if was.zip(now).is_some_and(is_same) {
            return changed;
        }
        let clips = [was, now].map(|one| one.map(|(_, clip)| clip));
        changed.extend(self.effects(clips.map(|clip| clip.map(Clip::effects))));
        let masks = clips.map(|clip| clip.map(|clip| &clip.masks));
        changed.extend(self.masks(masks).then_some(Property::Field("masks")));
        let silhouettes = clips.map(|clip| clip.map(|clip| &clip.silhouette));
        let is_other = self.masks(silhouettes);
        changed.extend(is_other.then_some(Property::Field("silhouette")));
        if let [Some(was), Some(now)] = clips {
            let (then, own): (&parts::Clip, &parts::Clip) = (was, now);
            changed.extend(own.changed_since(then));
            let look = now.style.edits_since(&was.style);
            changed.extend(look.iter().map(|edit| edit.property()));
            changed.extend(now.keyframes.changed_since(&was.keyframes));
        }
        changed
    }

    fn track(&mut self, was: Option<&Track>, now: Option<&Track>) -> Vec<Property> {
        let effects = self.effects([was, now].map(|one| one.map(Track::effects)));
        let own = was.zip(now).map_or_else(Vec::new, |(was, now)| {
            let (was, now): (&parts::Track, &parts::Track) = (was, now);
            now.changed_since(was)
        });
        own.into_iter().chain(effects).collect()
    }
}

fn by_number<'a, T: 'a, K: Ord>(
    items: impl IntoIterator<Item = &'a T>,
    id: impl Fn(&T) -> K,
) -> BTreeMap<K, &'a T> {
    items.into_iter().map(|item| (id(item), item)).collect()
}

impl Project {
    /// Чем этот снимок отличается от `before`: по объекту на строку, без повторов.
    pub fn touched_since(&self, before: &Self) -> Vec<Touched> {
        let mut found = Found::default();
        found.note(
            DocumentObject::Project,
            ObjectChange::Changed(self.own_changes_since(before)),
        );
        self.compare_registers(before, &mut found);
        let (was, now) = (Apart::between(before, self), Apart::between(self, before));
        found.compare(
            [was.tracks, now.tracks],
            DocumentObject::Track,
            Found::track,
        );
        found.compare([was.clips, now.clips], DocumentObject::Clip, Found::clip);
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
        let apart = [
            (self.formats != before.formats).then_some(Property::Field("formats")),
            (self.speech_fixes != before.speech_fixes).then_some(Property::Field("speech_fixes")),
        ];
        settings.chain(apart.into_iter().flatten()).collect()
    }

    /// Файлы, предметы, таблицы и составные клипы: они ни в одном монтаже не стоят.
    fn compare_registers(&self, before: &Self, found: &mut Found) {
        let both = [before, self];
        if !self.media.is_same(&before.media) {
            let sources = both.map(|one| by_number(one.media_sources(), MediaSource::id));
            found.compare(sources, DocumentObject::Media, |found, was, now| {
                if was.zip(now).is_some_and(|(was, now)| was.is_same(now)) {
                    return Vec::new();
                }
                let common = found.effects([was, now].map(|one| one.map(MediaSource::corrections)));
                let own = was.zip(now);
                let own = own.map_or_else(Vec::new, |(was, now)| now.changed_since(was));
                own.into_iter().chain(common).collect()
            });
        }
        if !self.objects.is_same(&before.objects) {
            let objects = both.map(|one| by_number(one.objects.iter(), TrackedObject::id));
            found.compare_plain(objects, DocumentObject::Tracked);
        }
        if !self.tables.is_same(&before.tables) {
            let tables = both.map(|one| by_number(one.tables.iter(), Table::id));
            found.compare_plain(tables, DocumentObject::Table);
        }
        if !self.compounds.has_same_list(&before.compounds) {
            let compounds = both.map(|one| by_number(one.compounds(), Compound::id));
            found.compare_plain(compounds, DocumentObject::Compound);
        }
    }
}
