//! Список объектов проекта под их номерами: инструменты и паттерны.
//!
//! Копия дешёвая: история хранит документ целиком, а снимки делят между собой всё, чего правка не коснулась.
use crate::model::{
    difference::DocumentObject,
    inherit::{Inherit, Way},
    wanted::Picked,
    weight::{PartsApart, SharedPart, Weight, whole},
};
use std::{collections::BTreeMap, sync::Arc};

/// То, что в таком списке лежит.
pub trait Entry: Clone + PartialEq {
    type Id: Copy + Ord;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Register<T: Entry>(Arc<BTreeMap<T::Id, Arc<T>>>);

impl<T: Entry> Default for Register<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T: Entry> Register<T> {
    /// Одна ли это память: ответ стоит сравнения указателей.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn get(&self, id: T::Id) -> Option<&Arc<T>> {
        self.0.get(&id)
    }

    /// По порядку появления.
    pub fn iter(&self) -> impl Iterator<Item = (T::Id, &Arc<T>)> {
        self.0.iter().map(|(id, one)| (*id, one))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(in crate::model) fn put(&mut self, id: T::Id, one: impl Into<Arc<T>>) {
        Arc::make_mut(&mut self.0).insert(id, one.into());
    }

    /// Возвращает общими с `before` записи, которые такие же.
    pub(in crate::model) fn rejoin(&mut self, before: &Self) {
        if self.is_same(before) {
            return;
        }
        if self == before {
            self.0 = Arc::clone(&before.0);
            return;
        }
        let same = |(id, own): (T::Id, &Arc<T>)| {
            let known = before.get(id)?;
            (known == own).then(|| (id, Arc::clone(known)))
        };
        let shared: Vec<_> = self.iter().filter_map(same).collect();
        for (id, known) in shared {
            self.put(id, known);
        }
    }

    /// Берёт у `now` выбранное: новые и убранные объекты, а у общих — то, что возьмёт `take`.
    pub(in crate::model) fn take(
        &mut self,
        now: &Self,
        picked: Picked<'_>,
        object: impl Fn(T::Id) -> DocumentObject,
        take: impl Fn(T::Id, &mut T, &T),
    ) {
        for (id, theirs) in now.iter() {
            match self.get(id) {
                None if picked.creates(object(id)) => self.put(id, Arc::clone(theirs)),
                Some(own) if !Arc::ptr_eq(own, theirs) => {
                    let mut taken = T::clone(own);
                    take(id, &mut taken, theirs);
                    if taken != **own {
                        self.put(id, taken);
                    }
                }
                _ => {}
            }
        }
        self.retain(|id| !picked.removes(object(id)));
    }

    /// Оставляет только нужное. Когда лишнего нет, память остаётся общей с соседним снимком.
    pub(in crate::model) fn retain(&mut self, is_needed: impl Fn(T::Id) -> bool) {
        if self.0.keys().any(|id| !is_needed(*id)) {
            Arc::make_mut(&mut self.0).retain(|id, _| is_needed(*id));
        }
    }
}

#[expect(private_bounds, reason = "вес считает только сам документ")]
impl<T: Entry + Weight> Register<T> {
    /// Байты объектов, которых у `other` нет.
    pub(in crate::model) fn weight_apart(&self, other: &Self, parts: &mut PartsApart) -> usize {
        let own = self.iter().filter_map(|(id, one)| {
            let known = other.get(id);
            if known.is_some_and(|known| Arc::ptr_eq(known, one)) {
                return None;
            }
            parts.compare(&**one, known.map(Arc::as_ref));
            Some(whole(&**one))
        });
        own.sum()
    }

    /// Называет то, что объекты держат под общими указателями.
    pub(in crate::model) fn note_shared(&self, found: &mut Vec<SharedPart>) {
        self.iter().for_each(|(_, one)| one.note_shared(found));
    }
}

impl<T: Entry + Inherit> Inherit for Register<T> {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        if self.is_same(then) {
            return now.clone();
        }
        if now.is_same(then) {
            return self.clone();
        }
        let fresh = now.0.keys().filter(|id| !self.0.contains_key(id));
        let merged = self.0.keys().chain(fresh).filter_map(|id| {
            let one = match (self.get(*id), then.get(*id), now.get(*id)) {
                (Some(own), Some(then), Some(now)) if Arc::ptr_eq(own, then) => now.clone(),
                (Some(own), Some(then), Some(now)) if Arc::ptr_eq(now, then) => own.clone(),
                (Some(own), Some(then), Some(now)) => Arc::new(own.inherited(then, now, way)),
                (Some(own), None, _) => own.clone(),
                (None, None, Some(now)) => now.clone(),
                // Один из двоих его убрал.
                _ => return None,
            };
            Some((*id, one))
        });
        Self(Arc::new(merged.collect()))
    }
}
