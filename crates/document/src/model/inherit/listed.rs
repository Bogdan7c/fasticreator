//! Список, который правили двое: каждая запись узнаётся по номеру, а место — по соседям, не по порядковому числу.
use std::collections::{BTreeMap, BTreeSet};

/// Поменялся ли порядок у того, что есть в обоих списках. Добавить или убрать запись — ещё не переставить.
pub(crate) fn is_reordered<K: Ord>(
    now: impl IntoIterator<Item = K>,
    before: impl IntoIterator<Item = K>,
) -> bool {
    let (now, before): (Vec<K>, Vec<K>) = (now.into_iter().collect(), before.into_iter().collect());
    let known = [&now, &before].map(|list| list.iter().collect::<BTreeSet<_>>());
    let kept = |list: &'_ Vec<K>, other: usize| -> Vec<usize> {
        // Место в `before` вместо самого номера: сравнивать остаётся числа.
        let common = list.iter().filter(|key| known[other].contains(key));
        common
            .filter_map(|key| before.iter().position(|one| one == key))
            .collect()
    };
    kept(&now, 1) != kept(&before, 0)
}

/// Порядок после двух правок: `[один, было, другой]`.
///
/// Общее стоит так, как его переставил тот, кто переставлял. Новое встаёт за тем, за кем стояло у своего автора; а если
/// двое поставили новое в одно место, первым идёт меньший номер, чтобы порядок не зависел от того, чью правку назвали
/// первой. Убранного одним из двоих нет.
pub(crate) fn merged_order<K: Copy + Ord>([one, was, other]: [&[K]; 3]) -> Vec<K> {
    if one == was || one == other {
        return other.to_vec();
    }
    if other == was {
        return one.to_vec();
    }
    let [in_one, in_was, in_other] =
        [one, was, other].map(|list| list.iter().copied().collect::<BTreeSet<K>>());
    let is_common =
        |key: &K| in_one.contains(key) && in_was.contains(key) && in_other.contains(key);
    let common = |list: &[K]| -> Vec<K> { list.iter().copied().filter(is_common).collect() };
    let skeleton = if common(one) == common(was) {
        common(other)
    } else {
        common(one)
    };
    // За кем и что поставил каждый. `None` — в самом начале.
    let mut arrivals: BTreeMap<Option<K>, Vec<Vec<K>>> = BTreeMap::new();
    let mut placed: BTreeSet<K> = skeleton.iter().copied().collect();
    for list in [one, other] {
        let mut after = None;
        let mut run = Vec::new();
        for key in list {
            if is_common(key) {
                arrivals
                    .entry(after)
                    .or_default()
                    .push(std::mem::take(&mut run));
                after = Some(*key);
            } else if !in_was.contains(key) && placed.insert(*key) {
                run.push(*key);
            }
        }
        arrivals.entry(after).or_default().push(run);
    }
    let mut order = Vec::with_capacity(placed.len());
    for anchor in std::iter::once(None).chain(skeleton.into_iter().map(Some)) {
        order.extend(anchor);
        let mut runs = arrivals.remove(&anchor).unwrap_or_default();
        runs.sort_unstable();
        order.extend(runs.into_iter().flatten());
    }
    order
}

/// Список после двух правок. То, чего одна из них не тронула, берётся у другой, а тронутое обеими сводит `merge`.
pub(crate) fn merge_listed<T: Clone, K: Copy + Ord>(
    lists: [&[T]; 3],
    key: impl Fn(&T) -> K,
    merge: impl Fn(&T, &T, &T) -> T,
) -> Vec<T> {
    let keys = lists.map(|list| list.iter().map(&key).collect::<Vec<K>>());
    let known = lists
        .map(|list| -> BTreeMap<K, &T> { list.iter().map(|item| (key(item), item)).collect() });
    let order = merged_order([&keys[0], &keys[1], &keys[2]]);
    let merged = order.into_iter().filter_map(|key| {
        match known.each_ref().map(|list| list.get(&key).copied()) {
            [Some(one), Some(was), Some(other)] => Some(merge(one, was, other)),
            [Some(one), None, _] => Some(one.clone()),
            [None, None, Some(other)] => Some(other.clone()),
            _ => None,
        }
    });
    merged.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both_ways(one: &[u8], was: &[u8], other: &[u8]) -> Vec<u8> {
        let order = merged_order([one, was, other]);
        assert_eq!(
            order,
            merged_order([other, was, one]),
            "порядок сторон не важен"
        );
        order
    }

    #[test]
    fn newcomers_keep_their_neighbours() {
        assert_eq!(
            both_ways(&[1, 7, 2, 3], &[1, 2, 3], &[1, 2, 8, 3]),
            [1, 7, 2, 8, 3]
        );
        assert_eq!(both_ways(&[9, 1], &[1], &[1, 5]), [9, 1, 5]);
        // Соседа, за которым встал новый, другой убрал: новый остаётся за тем, кто был перед ушедшим.
        assert_eq!(both_ways(&[1, 2, 7, 3], &[1, 2, 3], &[1, 3]), [1, 7, 3]);
    }

    #[test]
    fn two_newcomers_in_one_place_stand_by_number() {
        assert_eq!(both_ways(&[1, 8, 9], &[1], &[1, 4]), [1, 4, 8, 9]);
    }

    #[test]
    fn a_new_order_takes_the_newcomer_along() {
        assert_eq!(
            both_ways(&[3, 2, 1], &[1, 2, 3], &[1, 7, 2, 3]),
            [3, 2, 1, 7]
        );
    }

    #[test]
    fn adding_and_removing_is_not_reordering() {
        assert!(!is_reordered([1, 9, 3], [1, 2, 3]));
        assert!(is_reordered([3, 9, 1], [1, 2, 3]));
    }
}
