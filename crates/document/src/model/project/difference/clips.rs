//! Чем отличается клип: свойства, эффекты, маски, булавки, зоны, силы и своё в видах графики и форматах кадра.
//!
//! Титр и физика клипа пока названы каждый одним полем: правки двух их ручек по списку не различить.
use super::{Both, Found, Placed, by_number, own_changes};
use crate::model::{
    copies::{Copies, ZoneKnob, ZoneNumber},
    creative::{EffectInstance, EffectStack},
    difference::{DocumentObject, ObjectChange, Property},
    ids::ClipId,
    mask::{Mask, MaskStack},
    pins::{PinKnob, PinNumber, PinRecord, Pins},
    project::{
        Clip, ClipContent,
        compound::{Look, MontageView},
        parts,
        place::Place,
    },
    simulation::{ForceKnob, ForceNumber, Simulation},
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
            let look = now.style.edits_since(&was.style);
            changed.extend(look.iter().map(|edit| edit.property()));
            changed.extend(now.keyframes.changed_since(&was.keyframes));
            for (format, own) in now.frames.changed_since(&was.frames) {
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
        !was.eq(now)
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
                let own = own.map_or_else(Vec::new, |(was, now)| now.all_changes_since(was));
                let masks = masks.then_some(Property::Field("masks"));
                own.into_iter().chain(masks).collect()
            },
        );
        let folders = stacks.map(|stack| stack.map(EffectStack::folders).unwrap_or_default());
        let [was, now] = lists.map(|list| list.iter().map(EffectInstance::id));
        let is_other = !was.eq(now) || folders[0] != folders[1];
        is_other.then_some(Property::Field("effects"))
    }

    fn pins(&mut self, place: Place, clip: ClipId, clips: Both<Option<&Clip>>) -> Vec<Property> {
        let pins = clips.map(|clip| clip.map(|clip| &clip.pins));
        let marks = pins.map(|pins| {
            let records = pins.into_iter().flat_map(Pins::records);
            let numbered = records.map(|pin: PinRecord| (pin.number, pin));
            numbered.collect()
        });
        let knobs = match pins {
            [Some(was), Some(now)] => now.changed_knobs_since(was),
            _ => Vec::new(),
        };
        self.marks::<PinNumber, _>(place, clip, marks, knobs)
    }

    fn copies(&mut self, place: Place, clip: ClipId, clips: Both<Option<&Clip>>) -> Vec<Property> {
        let copies = clips.map(|clip| clip.and_then(|clip| clip.copies.as_ref()));
        let zones = copies.map(|copies| {
            let zones = copies.into_iter().flat_map(Copies::labelled_zones);
            zones.collect()
        });
        let knobs = match copies {
            [Some(was), Some(now)] => now.all_changes_since(was),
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
            ] => now.all_changes_since(was),
            [Some(ClipContent::Shape(was)), Some(ClipContent::Shape(now))] => {
                let changed = now.all_changes_since(was).into_iter();
                return changed.map(|one| one.of_part(SHAPE)).collect();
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
        let list = !marks[0].keys().eq(marks[1].keys());
        let own = changed.iter().filter(|one| owner(one).is_none());
        let own = own.map(|one| one.of_part(N::PART));
        let list = list.then_some(Property::Field(N::LIST));
        own.chain(list).collect()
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
