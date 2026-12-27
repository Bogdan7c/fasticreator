//! Булавки, зоны и силы клипа: у каждой есть номер и подпись.
//!
//! Номер выдаёт счётчик проекта, и второй раз его не получит никто: по нему вещь зовут ключи и команды. Человеку такие
//! числа ни к чему. Он видит подпись, которая идёт подряд внутри клипа: «Zone 1», «Zone 2».
use super::{
    inherit::{Inherit, Way, pick, pick_each},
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
/// у первой подпись остаётся, вторая берёт свободную.
pub(super) fn part_labels<'a>(labels: impl Iterator<Item = &'a mut u64>) {
    let labels: Vec<&mut u64> = labels.collect();
    let mut next = next_label(labels.iter().map(|label| **label));
    let mut taken = BTreeSet::new();
    for label in labels {
        if !taken.insert(*label) {
            *label = next;
            next += 1;
        }
    }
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
                let mut labels = pick_each(&self.labels, &then.labels, &now.labels);
                part_labels(labels.values_mut());
                Self { labels }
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

/// Без подписей: по этому тексту узнают посчитанную физику, а от подписи она не меняется.
impl<N: fmt::Debug> fmt::Debug for Marks<N> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.labels.keys()).finish()
    }
}

impl<N: Copy> Weight for Marks<N> {
    fn heap(&self) -> usize {
        self.labels.room()
    }
}

impl<N: Copy + Ord> Marks<N> {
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
