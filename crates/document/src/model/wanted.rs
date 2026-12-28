//! Выбранная часть чужой правки: что взять у другой стороны, а что оставить своим.
//!
//! Спрашивают теми же именами, какими перемены называет сравнение ([`Property`], [`DocumentObject`]). Поэтому «взять всё
//! названное» и «стать таким же» — одно и то же, и новое поле, которое научились сравнивать, научились и брать.
use crate::model::{
    difference::{DocumentObject, Property},
    ids::ClipId,
    inherit::merged_order,
    project::Place,
};
use effect_catalog::KnobValues;
use property::Id;
use std::collections::{BTreeMap, HashSet};

/// Берут ли это свойство объекта. Копия стоит указателя: её передают вглубь.
#[derive(Clone, Copy)]
pub(crate) struct Wanted<'a>(&'a dyn Fn(Property) -> bool);

impl<'a> Wanted<'a> {
    pub(crate) const fn of(asks: &'a dyn Fn(Property) -> bool) -> Self {
        Self(asks)
    }

    pub(crate) fn has(self, property: Property) -> bool {
        (self.0)(property)
    }

    pub(crate) fn has_field(self, field: &'static str) -> bool {
        self.has(Property::Field(field))
    }

    /// Ставит `own` таким, как у другой стороны, если свойство берут.
    pub(crate) fn put<T: Clone>(self, field: &'static str, own: &mut T, now: &T) {
        if self.has_field(field) {
            own.clone_from(now);
        }
    }

    /// Берёт постоянные значения ручек. Ручки, которой у другой стороны нет, не станет и здесь.
    pub(crate) fn put_values(self, own: &mut KnobValues, now: &KnobValues) {
        let gone = own.keys().filter(|knob| !now.contains_key(knob));
        let knobs: Vec<_> = gone.chain(now.keys()).copied().collect();
        for knob in knobs {
            if self.has(Property::Knob(knob)) {
                match now.get(&knob) {
                    Some(value) => own.insert(knob, value.clone()),
                    None => own.remove(&knob),
                };
            }
        }
    }
}

/// Что случилось с объектом у другой стороны: одна строка того, что она записала.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum What {
    Created,
    Removed,
    Changed(Property),
}

/// Всё выбранное, по объектам и местам.
#[derive(Debug, Default)]
pub(crate) struct Basket {
    taken: HashSet<(DocumentObject, Place, What)>,
    /// Объекты, у которых взяли хоть что-нибудь.
    touched: HashSet<(DocumentObject, Place)>,
    look_clips: HashSet<(ClipId, Place)>,
}

impl Basket {
    pub(crate) fn put(&mut self, object: DocumentObject, place: Place, what: What) {
        self.touched.insert((object, place));
        self.taken.insert((object, place, what));
    }

    pub(crate) const fn at(&self, place: Place) -> Picked<'_> {
        Picked {
            basket: self,
            place,
        }
    }

    /// Берут ли это свойство объекта, где бы он теперь ни стоял.
    pub(crate) fn takes_anywhere(&self, object: DocumentObject, property: Property) -> bool {
        let mut taken = self.taken.iter();
        taken.any(|(known, _, what)| *known == object && *what == What::Changed(property))
    }

    /// Запоминает, что в виде графики на месте `place` берут клип `clip`: вместе со всем, что на нём лежит.
    pub(crate) fn put_look_clip(&mut self, clip: ClipId, place: Place) {
        self.look_clips.insert((clip, place));
    }

    pub(crate) fn takes_look_clip(&self, clip: ClipId, place: Place) -> bool {
        self.look_clips.contains(&(clip, place))
    }
}

/// Выбранное в одном месте.
#[derive(Clone, Copy)]
pub(crate) struct Picked<'a> {
    basket: &'a Basket,
    place: Place,
}

impl Picked<'_> {
    fn has(self, object: DocumentObject, what: What) -> bool {
        self.basket.taken.contains(&(object, self.place, what))
    }

    /// Берут ли появление этого объекта.
    pub(crate) fn creates(self, object: DocumentObject) -> bool {
        self.has(object, What::Created)
    }

    /// Берут ли его удаление.
    pub(crate) fn removes(self, object: DocumentObject) -> bool {
        self.has(object, What::Removed)
    }

    pub(crate) fn takes(self, object: DocumentObject, property: Property) -> bool {
        self.has(object, What::Changed(property))
    }

    /// Берут ли у него хоть что-нибудь. Этого хватает тому, о чём спорят целиком.
    pub(crate) fn touches(self, object: DocumentObject) -> bool {
        self.basket.touched.contains(&(object, self.place))
    }

    /// Берут ли вместе с самим списком объекта `owner` то, как он переставлен.
    pub(crate) fn order_of(self, owner: DocumentObject, list: &'static str) -> TakesOrder {
        if self.takes(owner, Property::Field(list)) {
            TakesOrder::Yes
        } else {
            TakesOrder::No
        }
    }

    /// Берут ли свойство части клипа. Ручки вещей, которые на ней стоят, — зон и сил — лежат вместе с её собственными, а
    /// спрашивают о них у самих вещей: `owner` говорит, чья это ручка.
    pub(crate) fn takes_in_part(
        self,
        clip: ClipId,
        part: &'static str,
        property: Property,
        owner: impl Fn(Id) -> Option<DocumentObject>,
    ) -> bool {
        match property.knob().and_then(owner) {
            Some(thing) => {
                self.creates(thing) || self.removes(thing) || self.takes(thing, property)
            }
            None => self.takes(DocumentObject::Clip(clip), property.of_part(part)),
        }
    }

    /// Объекты, у которых независимых частей нет: каждый берут целиком или оставляют.
    pub(crate) fn whole<K: Ord + Copy, T: Clone>(
        self,
        own: &mut BTreeMap<K, T>,
        now: &BTreeMap<K, T>,
        object: impl Fn(K) -> DocumentObject,
    ) {
        let gone = own.keys().filter(|key| !now.contains_key(key));
        let keys: Vec<K> = gone.chain(now.keys()).copied().collect();
        for key in keys {
            if self.touches(object(key)) {
                match now.get(&key) {
                    Some(item) => own.insert(key, item.clone()),
                    None => own.remove(&key),
                };
            }
        }
    }

    /// Список объектов: берёт появившееся, убранное и сам порядок, а остальное сводит `take`: своё и чужое.
    pub(crate) fn listed<T: Clone, K: Copy + Ord>(
        self,
        [own, now]: [&[T]; 2],
        key: impl Fn(&T) -> K,
        object: impl Fn(K) -> DocumentObject,
        order: TakesOrder,
        take: impl Fn(&T, &T) -> T,
    ) -> Vec<T> {
        let is_taken = |key: K| self.creates(object(key)) || self.removes(object(key));
        take_listed([own, now], key, is_taken, order, take)
    }
}

/// Список, из перемен которого взяли не все: `is_taken` отвечает о появлении и уходе каждой записи, а общие сводит `take`.
pub(crate) fn take_listed<T: Clone, K: Copy + Ord>(
    [own, now]: [&[T]; 2],
    key: impl Fn(&T) -> K,
    is_taken: impl Fn(K) -> bool,
    order: TakesOrder,
    take: impl Fn(&T, &T) -> T,
) -> Vec<T> {
    let keys = [own, now].map(|list| list.iter().map(&key).collect::<Vec<K>>());
    let known = [own, now]
        .map(|list| -> BTreeMap<K, &T> { list.iter().map(|item| (key(item), item)).collect() });
    let is_common = |key: &K| known.iter().all(|list| list.contains_key(key));
    let is_taken = |key: &K| is_common(key) || is_taken(*key);
    let order = chosen_order([&keys[0], &keys[1]], is_taken, order);
    let items = order.into_iter().filter_map(|key| {
        match known.each_ref().map(|list| list.get(&key).copied()) {
            [Some(own), Some(now)] => Some(take(own, now)),
            [own, now] => own.or(now).cloned(),
        }
    });
    items.collect()
}

/// Берут ли вместе с самими записями и то, как они переставлены.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TakesOrder {
    Yes,
    No,
}

/// Порядок списка, из перемен которого взяли не все: `is_taken` отвечает о появлении и уходе каждой записи.
fn chosen_order<K: Copy + Ord>(
    [own, now]: [&[K]; 2],
    is_taken: impl Fn(&K) -> bool,
    order: TakesOrder,
) -> Vec<K> {
    // Запись, ухода которой не взяли, для слияния — своя новая: она остаётся за своим соседом.
    let was: Vec<K> = own
        .iter()
        .copied()
        .filter(|key| now.contains(key) || is_taken(key))
        .collect();
    let mut wanted: Vec<K> = now.iter().copied().filter(|key| is_taken(key)).collect();
    if order == TakesOrder::No {
        // Общее стоит как стояло, а новое — за теми же соседями.
        let mut common = own.iter().copied().filter(|key| now.contains(key));
        for key in &mut wanted {
            if own.contains(key)
                && let Some(next) = common.next()
            {
                *key = next;
            }
        }
    }
    merged_order([own, &was, &wanted])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_order_keeps_what_was_not_taken() {
        let order = |own: &[u8], now: &[u8], taken: &[u8], order| {
            chosen_order(
                [own, now],
                |key| (own.contains(key) && now.contains(key)) || taken.contains(key),
                order,
            )
        };
        // Новая 9 пришла, ухода 2 не взяли.
        assert_eq!(
            order(&[1, 2, 3], &[1, 9, 3], &[9], TakesOrder::No),
            [1, 2, 9, 3]
        );
        // Взяли и то и другое.
        assert_eq!(
            order(&[1, 2, 3], &[1, 9, 3], &[9, 2], TakesOrder::No),
            [1, 9, 3]
        );
        // Переставили: взяли порядок или оставили свой.
        assert_eq!(
            order(&[1, 2, 3], &[3, 2, 1], &[], TakesOrder::Yes),
            [3, 2, 1]
        );
        assert_eq!(
            order(&[1, 2, 3], &[3, 2, 1], &[], TakesOrder::No),
            [1, 2, 3]
        );
        // Ничего не взяли — ничего и не поменялось.
        assert_eq!(order(&[1, 2], &[7, 2, 8], &[], TakesOrder::No), [1, 2]);
    }
}
