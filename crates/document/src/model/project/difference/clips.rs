//! Чем отличается клип: свойства, эффекты, маски, булавки, зоны, силы и своё в видах графики и форматах кадра.
//!
//! Титр и физика клипа пока названы каждый одним полем: правки двух их ручек по списку не различить.
use super::{Both, Found, Placed, by_number, own_changes};
use crate::model::{
    copies::{Copies, ZoneKnob, ZoneNumber},
    creative::{EffectInstance, EffectStack},
    difference::{Detail, DocumentObject, ObjectChange, Property},
    dispute::{CLOCK, Unit, Written},
    ids::ClipId,
    inherit::Way,
    mask::{Mask, MaskStack},
    performance::INSTRUMENT,
    pins::{PinKnob, PinNumber, PinRecord, Pins},
    project::{
        Clip, ClipContent,
        compound::{Look, MontageView},
        parts,
        place::Place,
    },
    simulation::{ForceKnob, ForceNumber, Simulation},
    text::LETTERS,
};
use property::Id;
use std::collections::{BTreeMap, BTreeSet};

/// Вещь с номером на клипе. Её ручки лежат у клипа вместе с ручками того, чьей частью она стала.
trait Mark: Ord + Copy {
    /// Под каким именем у клипа меняется список таких вещей.
    const LIST: &'static str;
    /// Часть клипа, у которой лежат их ручки.
    const PART: &'static str;

    fn object(self, clip: ClipId) -> DocumentObject;

    /// Чья это ручка. `None` — самой части.
    fn owner(knob: Id) -> Option<Self>;
}

impl Mark for PinNumber {
    const LIST: &'static str = "pins";
    const PART: &'static str = "pins";

    fn object(self, clip: ClipId) -> DocumentObject {
        DocumentObject::Pin { clip, pin: self }
    }

    fn owner(knob: Id) -> Option<Self> {
        PinKnob::from_id(knob)?.pin()
    }
}

impl Mark for ZoneNumber {
    const LIST: &'static str = "zones";
    const PART: &'static str = "copies";

    fn object(self, clip: ClipId) -> DocumentObject {
        DocumentObject::Zone { clip, zone: self }
    }

    fn owner(knob: Id) -> Option<Self> {
        ZoneKnob::from_id(knob).map(|(zone, _)| zone)
    }
}

impl Mark for ForceNumber {
    const LIST: &'static str = "forces";
    const PART: &'static str = "particles";

    fn object(self, clip: ClipId) -> DocumentObject {
        DocumentObject::Force { clip, force: self }
    }

    fn owner(knob: Id) -> Option<Self> {
        ForceKnob::from_id(knob).map(|(force, _)| force)
    }
}

/// Части титра, которые стали другими. Титр появился или пропал вместе с содержимым, и об этом скажет оно.
fn text_parts([was, now]: Both<&Clip>) -> Vec<Property> {
    let both = was.text_presentation().zip(now.text_presentation());
    both.map_or_else(Vec::new, |(was, now)| now.parts_since(was))
}

/// Имя части клипа, которую рисует фигура.
const SHAPE: &str = "shape";

impl Found {
    pub(super) fn placed_clip(&mut self, both: Both<Option<Placed<'_>>>) -> Vec<Property> {
        let Some(Placed { place, .. }) = both[1].or(both[0]) else {
            return Vec::new();
        };
        let moved = match both {
            [Some(was), Some(now)] => was.track != now.track,
            _ => false,
        };
        let own = self.clip(place, both.map(|one| one.map(|placed| placed.clip)));
        let track = moved.then_some(Property::Field("track"));
        track.into_iter().chain(own).collect()
    }

    fn clip(&mut self, place: Place, clips: Both<Option<&Clip>>) -> Vec<Property> {
        let [was, now] = clips;
        let Some(id) = now.or(was).map(Clip::id) else {
            return Vec::new();
        };
        if was.zip(now).is_some_and(|(was, now)| was.is_same(now)) {
            return Vec::new();
        }
        let mut changed = self.lists(place, clips);
        changed.extend(self.pins(place, id, clips));
        changed.extend(self.copies(place, id, clips));
        changed.extend(self.content(place, id, clips));
        if let [Some(was), Some(now)] = clips {
            let own: Both<Option<&parts::Clip>> = [Some(was), Some(now)];
            changed.extend(own_changes(own));
            if self.detail == Detail::Writes {
                changed.retain(|one| *one != Property::Field("text_presentation"));
                changed.extend(text_parts([was, now]));
                let has_other_clock = now.counts_keys_otherwise(was);
                changed.extend(has_other_clock.then_some(Property::Field(CLOCK)));
            }
            let look = match self.detail {
                Detail::Report => now.style.edits_since(&was.style),
                Detail::Writes => now.style.settled_on(&was.style).edits_since(&was.style),
            };
            changed.extend(look.iter().map(|edit| edit.property()));
            changed.extend(now.keyframes.changed_since(&was.keyframes, self.detail));
            for (format, own) in now.frames.changed_since(&was.frames, self.detail) {
                let place = Place {
                    format: Some(format),
                    ..place
                };
                let object = DocumentObject::Clip(id);
                self.note(place, object, ObjectChange::Changed(own));
            }
        }
        changed
    }

    /// Эффекты и маски клипа.
    fn lists(&mut self, place: Place, clips: Both<Option<&Clip>>) -> Vec<Property> {
        let effects = self.effects(place, clips.map(|clip| clip.map(Clip::effects)));
        let masks = clips.map(|clip| clip.map(|clip| &clip.masks));
        let masks = self.masks(place, masks).then_some("masks");
        let silhouettes = clips.map(|clip| clip.map(|clip| &clip.silhouette));
        let silhouette = self.masks(place, silhouettes).then_some("silhouette");
        let masks = masks.into_iter().chain(silhouette).map(Property::Field);
        effects.into_iter().chain(masks).collect()
    }

    /// Маски одного списка. Отвечает, поменялся ли сам список: его состав или порядок.
    fn masks(&mut self, place: Place, stacks: Both<Option<&MaskStack>>) -> bool {
        let lists = stacks.map(|stack| stack.map(MaskStack::masks).unwrap_or_default());
        self.compare_plain(
            lists.map(|list| by_number(place, list, Mask::id)),
            DocumentObject::Mask,
        );
        let [was, now] = lists.map(|list| list.iter().map(Mask::id));
        self.is_other_list(now, was)
    }

    /// Эффекты одного списка вместе с их масками. Папки — часть самого списка.
    pub(super) fn effects(
        &mut self,
        place: Place,
        stacks: Both<Option<&EffectStack>>,
    ) -> Option<Property> {
        let lists = stacks.map(|stack| stack.map(EffectStack::instances).unwrap_or_default());
        self.compare(
            lists.map(|list| by_number(place, list, EffectInstance::id)),
            |effect, _| (place, DocumentObject::Effect(effect)),
            |found, both| {
                let [was, now] = both.map(|one| one.map(|(_, effect)| effect));
                let masks = [was, now].map(|one| one.map(EffectInstance::masks));
                let masks = found.masks(place, masks);
                let own = was.zip(now);
                let own = own.map_or_else(Vec::new, |(was, now)| {
                    now.all_changes_since(was, found.detail)
                });
                let masks = masks.then_some(Property::Field("masks"));
                own.into_iter().chain(masks).collect()
            },
        );
        let folders = stacks.map(|stack| stack.map(EffectStack::folders).unwrap_or_default());
        let [was, now] = lists.map(|list| list.iter().map(EffectInstance::id));
        let is_other = self.is_other_list(now, was) || folders[0] != folders[1];
        is_other.then_some(Property::Field("effects"))
    }

    /// Подпись вещи для сравнения. Записью она не считается: «Pin 2» программа назвала сама.
    const fn told_label(&self, label: u64) -> u64 {
        match self.detail {
            Detail::Report => label,
            Detail::Writes => 0,
        }
    }

    fn pins(&mut self, place: Place, clip: ClipId, clips: Both<Option<&Clip>>) -> Vec<Property> {
        let pins = clips.map(|clip| clip.map(|clip| &clip.pins));
        let marks = pins.map(|pins| {
            let records = pins.into_iter().flat_map(Pins::records);
            let numbered = records.map(|pin: PinRecord| {
                let label = self.told_label(pin.label);
                (pin.number, PinRecord { label, ..pin })
            });
            numbered.collect()
        });
        let knobs = match pins {
            [Some(was), Some(now)] => now.changed_knobs_since(was, self.detail),
            _ => Vec::new(),
        };
        self.marks::<PinNumber, _>(place, clip, marks, knobs)
    }

    fn copies(&mut self, place: Place, clip: ClipId, clips: Both<Option<&Clip>>) -> Vec<Property> {
        let copies = clips.map(|clip| clip.and_then(|clip| clip.copies.as_ref()));
        let zones = copies.map(|copies| {
            let zones = copies.into_iter().flat_map(Copies::labelled_zones);
            let zones = zones.map(|(zone, label)| (zone, self.told_label(label)));
            zones.collect()
        });
        let knobs = match copies {
            [Some(was), Some(now)] => now.all_changes_since(was, self.detail),
            [None, None] => Vec::new(),
            [None, Some(_)] | [Some(_), None] => vec![Property::Field("copies")],
        };
        self.marks::<ZoneNumber, _>(place, clip, zones, knobs)
    }

    /// Содержимое. Ручки частиц и фигуры названы по одной, а остальное — само по себе одно свойство.
    fn content(&mut self, place: Place, clip: ClipId, clips: Both<Option<&Clip>>) -> Vec<Property> {
        let contents = clips.map(|clip| clip.map(|clip| &clip.content));
        let changed = match contents {
            [
                Some(ClipContent::Simulation(was)),
                Some(ClipContent::Simulation(now)),
            ] => now.all_changes_since(was, self.detail),
            [
                Some(ClipContent::Instrument(was)),
                Some(ClipContent::Instrument(now)),
            ] => {
                let changed = now.all_changes_since(was, self.detail).into_iter();
                return changed.map(|one| one.of_part(INSTRUMENT)).collect();
            }
            [Some(ClipContent::Shape(was)), Some(ClipContent::Shape(now))] => {
                let changed = now.all_changes_since(was, self.detail).into_iter();
                return changed.map(|one| one.of_part(SHAPE)).collect();
            }
            [
                Some(ClipContent::Text { text: was }),
                Some(ClipContent::Text { text: now }),
            ] if self.detail == Detail::Writes => {
                let letters = (was != now).then_some(Property::Field(LETTERS));
                letters.into_iter().collect()
            }
            [Some(was), Some(now)] if was != now => vec![Property::Field("content")],
            _ => Vec::new(),
        };
        let forces = contents.map(|content| {
            let particles = match content {
                Some(ClipContent::Simulation(particles)) => Some(&**particles),
                _ => None,
            };
            let forces = particles.into_iter().flat_map(Simulation::labelled_forces);
            let forces = forces.map(|(force, label)| (force, self.told_label(label)));
            forces.collect()
        });
        self.marks::<ForceNumber, _>(place, clip, forces, changed)
    }

    /// Раздаёт перемены части клипа вещам, которые на ней стоят. Отдаёт то, что осталось самому клипу.
    fn marks<N: Mark, M: PartialEq>(
        &mut self,
        place: Place,
        clip: ClipId,
        marks: Both<BTreeMap<N, M>>,
        changed: Vec<Property>,
    ) -> Vec<Property> {
        let owner = |property: &Property| property.knob().and_then(N::owner);
        let numbers: BTreeSet<N> = marks.iter().flat_map(BTreeMap::keys).copied().collect();
        for number in numbers {
            let [was, now] = marks.each_ref().map(|marks| marks.get(&number));
            let change = match (was, now) {
                (None, _) => ObjectChange::Created,
                (_, None) => ObjectChange::Removed,
                (Some(was), Some(now)) => {
                    let mark = (was != now).then_some(Property::Field("mark"));
                    let own = changed.iter().filter(|one| owner(one) == Some(number));
                    ObjectChange::Changed(mark.into_iter().chain(own.copied()).collect())
                }
            };
            self.note(place, number.object(clip), change);
        }
        // Каждая такая вещь — объект, и лежат они по номерам: записывать сам список незачем.
        let is_told = self.detail == Detail::Report;
        let list = is_told && !marks[0].keys().eq(marks[1].keys());
        let own = changed.iter().filter(|one| owner(one).is_none());
        let own = own.map(|one| one.of_part(N::PART));
        let list = list.then_some(Property::Field(N::LIST));
        own.chain(list).collect()
    }

    /// Что у вида `place` стало своим или перестало им быть. Чего вид не трогал, то идёт к нему от основы, и перемена основы
    /// записью в виде не считается: прежний вид сперва ставят на новую основу и сверяют уже с ним.
    pub(super) fn own_look_clips(
        &mut self,
        place: Place,
        montages: Both<Option<MontageView<'_>>>,
        looks: Both<Option<&Look>>,
    ) {
        let own = looks.map(|look| -> BTreeMap<ClipId, &Clip> {
            let clips = look.into_iter().flat_map(Look::clips);
            clips.map(|clip| (clip.id(), clip)).collect()
        });
        let ids: BTreeSet<ClipId> = own.iter().flat_map(BTreeMap::keys).copied().collect();
        if ids.is_empty() {
            return;
        }
        let [then, now] = montages.map(|montage| -> BTreeMap<ClipId, &Clip> {
            let clips = montage.into_iter().flat_map(|montage| montage.clips());
            let clips = clips.filter(|clip| ids.contains(&clip.id()));
            clips.map(|clip| (clip.id(), clip)).collect()
        });
        for id in ids {
            let Some(base) = now.get(&id) else {
                // Клип ушёл из самой графики, и об этом уже сказано.
                continue;
            };
            let was = own[0].get(&id).zip(then.get(&id));
            let was = was.map_or_else(
                || (*base).clone(),
                |(was, then)| was.inherited(then, base, Way::Look),
            );
            let is = own[1].get(&id).unwrap_or(base);
            self.look_clip(place, id, [&was, is]);
            let had = then.get(&id).zip(own[0].get(&id));
            let had = had.map(|(then, own)| [*then, *own]);
            let has = own[1].get(&id).map(|own| [*base, *own]);
            self.look_ownership(place, id, [had, has]);
        }
    }

    /// Чем вид был своим и чем он свой теперь: пары «основа, вид» до правки и после. Основа могла стать такой же, как вид, и
    /// своим это быть перестало; или наоборот. Видно то же самое, а следующая правка основы дойдёт сюда или нет, поэтому и
    /// это запись.
    fn look_ownership(&mut self, place: Place, id: ClipId, sides: Both<Option<[&Clip; 2]>>) {
        let own = sides.map(|pair| -> Vec<(Written, BTreeSet<Unit>)> {
            let mut own = Self::with(self.detail);
            if let Some(pair) = pair {
                own.look_clip(place, id, pair);
            }
            let written = own.written.into_iter().flat_map(Written::one_by_one);
            written
                .map(|one| {
                    let units = one.written_units();
                    (one, units)
                })
                .collect()
        });
        let units = own.each_ref().map(|side| -> BTreeSet<Unit> {
            side.iter().flat_map(|(_, units)| units).copied().collect()
        });
        let [had, has] = own;
        // Вещь, которая была у вида своей, а теперь её нет, для него убрана.
        let gone = |(one, own): (Written, _)| match one.change {
            ObjectChange::Created => {
                let change = ObjectChange::Removed;
                (Written { change, ..one }, own)
            }
            _ => (one, own),
        };
        let lost = had.into_iter().filter(|(_, own)| !own.is_subset(&units[1]));
        let lost = lost.map(gone);
        let gained = has.into_iter().filter(|(_, own)| !own.is_subset(&units[0]));
        let depth = self.holders.len();
        self.holders.push(DocumentObject::Clip(id));
        for (one, _) in lost.chain(gained) {
            self.note(place, one.object, one.change);
        }
        self.holders.truncate(depth);
    }

    fn look_clip(&mut self, place: Place, id: ClipId, [was, is]: [&Clip; 2]) {
        let object = DocumentObject::Clip(id);
        let depth = self.holders.len();
        self.holders.push(object);
        let changed = self.clip(place, [Some(was), Some(is)]);
        self.holders.truncate(depth);
        self.note(place, object, ObjectChange::Changed(changed));
    }

    /// Клипы, у которых в виде `place` есть своё. Без своего клип в виде такой же, как в основе, поэтому с ней его и
    /// сверяют, когда своё появилось или ушло.
    pub(super) fn look_clips(
        &mut self,
        place: Place,
        montages: Both<Option<MontageView<'_>>>,
        looks: Both<Option<&Look>>,
    ) {
        let own = looks.map(|look| -> BTreeMap<ClipId, &Clip> {
            let clips = look.into_iter().flat_map(Look::clips);
            clips.map(|clip| (clip.id(), clip)).collect()
        });
        let ids = own.iter().flat_map(BTreeMap::keys);
        let ids = ids.filter(|id| {
            let [was, now] = own.each_ref().map(|own| own.get(id));
            !was.zip(now).is_some_and(|(was, now)| was.is_same(now))
        });
        let ids: BTreeSet<ClipId> = ids.copied().collect();
        if ids.is_empty() {
            return;
        }
        let [was, now] = montages.map(|montage| -> BTreeMap<ClipId, &Clip> {
            let clips = montage.into_iter().flat_map(|montage| montage.clips());
            let clips = clips.filter(|clip| ids.contains(&clip.id()));
            clips.map(|clip| (clip.id(), clip)).collect()
        });
        let [own_was, own_now] = own;
        let seen = [(was, own_was), (now, own_now)].map(|(mut seen, own)| {
            seen.extend(own.into_iter().filter(|(id, _)| ids.contains(id)));
            seen
        });
        self.compare(
            seen,
            |clip, _| (place, DocumentObject::Clip(clip)),
            |found, clips| found.clip(place, clips),
        );
    }
}
