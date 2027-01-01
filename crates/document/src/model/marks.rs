//! Булавки, зоны и силы клипа: у каждой есть номер и подпись.
//!
//! Номер выдаёт счётчик проекта, и второй раз его не получит никто: по нему вещь зовут ключи и команды. Человеку такие
//! числа ни к чему. Он видит подпись, которая идёт подряд внутри клипа: «Zone 1», «Zone 2».
use super::{
    difference::DocumentObject,
    inherit::{Inherit, Way, pick},
    wanted::Picked,
    weight::{PlainList, Weight},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// Подпись новой вещи: на единицу больше самой большой из тех, что есть.
pub(super) fn next_label(labels: impl Iterator<Item = u64>) -> u64 {
    labels.max().unwrap_or(0) + 1
}

/// Двое, правя один клип порознь, дали своим новым вещам одну и ту же следующую подпись. Вещи приходят по порядку номеров:
/// у первой подпись остаётся, вторая берёт свободную. Подписи, пришедшей к виду от основы (`is_inherited`), не трогают:
/// с другой подписью вещь стала бы у вида своей.
pub(super) fn part_labels<'a, N>(
    labels: impl Iterator<Item = (N, &'a mut u64)>,
    is_inherited: impl Fn(&N) -> bool,
) {
    let labels: Vec<(N, &mut u64)> = labels.collect();
    let mut next = next_label(labels.iter().map(|(_, label)| **label));
    let inherited = labels.iter().filter(|(number, _)| is_inherited(number));
    let mut taken: BTreeSet<u64> = inherited.map(|(_, label)| **label).collect();
    for (number, label) in labels {
        if !is_inherited(&number) && !taken.insert(*label) {
            *label = next;
            next += 1;
        }
    }
}

/// Вещи двух правок вместе с подписями: `[один, было, другой]`. Подпись — не правка: программа меняет её и сама, и вещь с другой
/// подписью всё та же. Иначе убранную одним вещь, у которой сменилась подпись, слияние вернуло бы.
pub(super) fn merge_labelled<N: Copy + Ord, T: Clone + PartialEq>(
    [one, was, other]: [BTreeMap<N, (T, u64)>; 3],
) -> BTreeMap<N, (T, u64)> {
    let numbers: BTreeSet<N> = one.keys().chain(other.keys()).copied().collect();
    let merged = numbers.into_iter().filter_map(|number| {
        let sides = [&one, &was, &other].map(|side| side.get(&number));
        let [own, then, now] = sides.map(|known| known.map(|(thing, _)| thing));
        let kept = pick(&own, &then, &now)?.clone();
        let label = match sides.map(|known| known.map(|(_, label)| *label)) {
            // Подпись сменили обоим: чью взять, от порядка сторон не зависит.
            [Some(own), then, Some(now)] if Some(own) != then && Some(now) != then => own.min(now),
            [own, then, now] => pick(&own, &then, &now).or(own).or(now)?,
        };
        Some((number, (kept, label)))
    });
    merged.collect()
}

/// Вещи одного вида по порядку номеров.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Marks<N> {
    labels: BTreeMap<N, u64>,
}

impl<N: Copy + Ord> Inherit for Marks<N> {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        match way {
            // У вида список вещей или целиком свой, или целиком от основы.
            Way::Look => pick(self, then, now),
            Way::Edits => {
                let nothing = |labels: &BTreeMap<N, u64>| -> BTreeMap<N, ((), u64)> {
                    let labels = labels.iter();
                    labels
                        .map(|(number, label)| (*number, ((), *label)))
                        .collect()
                };
                let merged = merge_labelled([self, then, now].map(|marks| nothing(&marks.labels)));
                let labels = merged.into_iter();
                Self {
                    labels: labels
                        .map(|(number, ((), label))| (number, label))
                        .collect(),
                }
            }
        }
    }
}

impl<N> Default for Marks<N> {
    fn default() -> Self {
        Self {
            labels: BTreeMap::new(),
        }
    }
}

/// Без подписей: в сообщении об ошибке они только мешают.
impl<N: fmt::Debug> fmt::Debug for Marks<N> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.labels.keys()).finish()
    }
}

/// Без подписей: их видит только человек.
impl<N: essence::Essence> essence::Essence for Marks<N> {
    fn tell(&self, words: &mut essence::Words<'_>) {
        let Self { labels } = self;
        words.list(labels.keys());
    }

    fn is_absent(&self) -> bool {
        self.labels.is_empty()
    }
}

impl<N: Copy> Weight for Marks<N> {
    fn heap(&self) -> usize {
        self.labels.room()
    }
}

impl<N: Copy + Ord> Marks<N> {
    /// Берёт у `now` выбранные новые вещи и убирает выбранные убранные. Подпись новой едет вместе с ней.
    pub(super) fn take(
        &mut self,
        now: &Self,
        object: impl Fn(N) -> DocumentObject,
        picked: Picked<'_>,
    ) {
        for (number, label) in &now.labels {
            if picked.creates(object(*number)) {
                self.labels.insert(*number, *label);
            }
        }
        self.labels
            .retain(|number, _| !picked.removes(object(*number)));
    }

    /// Разводит одинаковые подписи; `base` — от кого часть вещей пришла.
    pub(super) fn part_labels(&mut self, base: Option<&Self>) {
        let labels = self.labels.iter_mut();
        part_labels(labels.map(|(number, label)| (*number, label)), |number| {
            base.is_some_and(|base| base.contains(*number))
        });
    }

    /// Номера из файла вместе с подписями, не больше `most`.
    pub(super) fn restored(marks: impl IntoIterator<Item = (N, u64)>, most: usize) -> Self {
        Self {
            labels: marks.into_iter().take(most).collect(),
        }
    }

    pub(super) fn numbers(&self) -> impl Iterator<Item = N> {
        self.labels.keys().copied()
    }

    /// Номера с подписями.
    pub(super) fn labelled(&self) -> impl Iterator<Item = (N, u64)> {
        self.labels.iter().map(|(number, label)| (*number, *label))
    }

    pub(super) fn label_of(&self, number: N) -> Option<u64> {
        self.labels.get(&number).copied()
    }

    pub(super) fn contains(&self, number: N) -> bool {
        self.labels.contains_key(&number)
    }

    pub(super) fn len(&self) -> usize {
        self.labels.len()
    }

    pub(super) fn add(&mut self, number: N) {
        let label = next_label(self.labels.values().copied());
        self.labels.insert(number, label);
    }

    pub(super) fn remove(&mut self, number: N) -> bool {
        self.labels.remove(&number).is_some()
    }
}
