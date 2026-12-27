//! Слияние трёх состояний: основа прежняя, основа новая и вид, который отличался от прежней.
//!
//! Чего вид не трогал, то он берёт из новой основы, а своё оставляет. Так правка основной плашки доходит до
//! светлой, и светлая остаётся светлой.
mod listed;

pub(crate) use listed::{is_reordered, merge_listed, merged_order};
use std::collections::BTreeMap;

/// Чьи состояния сходятся.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// Вид графики берёт у основы то, чего не менял сам. Кривая ручки у него или целиком своя, или целиком основы: иначе ключ,
    /// поставленный в основе, перегнул бы движение, которое виду подобрали отдельно.
    Look,
    /// Две правки, начатые от одного документа. Каждая тронула своё, поэтому и ключи одной кривой сходятся по одному. О том,
    /// что тронули обе, известно до слияния: таких правок сюда не приносят.
    Edits,
}

/// Значение, которое умеет сливаться по частям.
pub(crate) trait Inherit: Sized {
    /// `self` — каким это стало у одного, `then` — каким было у обоих, `now` — каким стало у другого. У вида графики это он
    /// сам, прежняя основа и новая.
    #[must_use]
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self;
}

/// Значение целиком: своё, если вид его менял.
pub(crate) fn pick<T: Clone + PartialEq>(own: &T, then: &T, now: &T) -> T {
    let source = if own == then { now } else { own };
    source.clone()
}

/// По записям: каждая ручка сама по себе. Записи, которой у вида нет, а у основы была, вид убрал сам.
pub(crate) fn pick_each<K: Ord + Clone, V: Clone + PartialEq>(
    own: &BTreeMap<K, V>,
    then: &BTreeMap<K, V>,
    now: &BTreeMap<K, V>,
) -> BTreeMap<K, V> {
    let keys = own.keys().chain(now.keys());
    keys.filter_map(|key| {
        let value = pick(&own.get(key), &then.get(key), &now.get(key));
        value.map(|value| (key.clone(), value.clone()))
    })
    .collect()
}

/// Список, каждая запись которого узнаётся по своему номеру. Если состав у вида прежний, порядок и состав
/// берутся у основы.
pub(crate) fn pick_listed<T, K>(
    [own, then, now]: [&[T]; 3],
    key: impl Fn(&T) -> K,
    merge: impl Fn(&T, &T, &T) -> T,
) -> Vec<T>
where
    T: Clone,
    K: PartialEq,
{
    let find = |list: &[T], wanted: &K| list.iter().find(|item| key(item) == *wanted).cloned();
    let is_same_list = own.iter().map(&key).eq(then.iter().map(&key));
    let merged = |item: &T| {
        let id = key(item);
        match (find(own, &id), find(then, &id), find(now, &id)) {
            (Some(own), Some(then), Some(now)) => Some(merge(&own, &then, &now)),
            // Запись есть только у вида или только что появилась у основы.
            (Some(own), None, _) => Some(own),
            (None, None, Some(now)) => Some(now),
            // Один из двоих её убрал.
            _ => None,
        }
    };
    if is_same_list {
        return now.iter().filter_map(merged).collect();
    }
    let fresh = now.iter().filter(|item| find(own, &key(item)).is_none());
    own.iter().chain(fresh).filter_map(merged).collect()
}

/// Перечисляет все поля структуры: забытое новое поле не соберётся. После точки с запятой — поля, которые
/// сливаются по частям.
macro_rules! inherits {
    ($type:ty { $($field:ident),* $(,)? ; $($deep:ident),* $(,)? }) => {
        impl $crate::model::inherit::Inherit for $type {
            fn inherited(
                &self,
                then: &Self,
                now: &Self,
                way: $crate::model::inherit::Way,
            ) -> Self {
                // Структура может вся состоять из полей, которые берутся целиком.
                let _ = way;
                Self {
                    $($field: $crate::model::inherit::pick(
                        &self.$field, &then.$field, &now.$field,
                    ),)*
                    $($deep: $crate::model::inherit::Inherit::inherited(
                        &self.$deep, &then.$deep, &now.$deep, way,
                    ),)*
                }
            }
        }
    };
}
pub(crate) use inherits;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_touched_value_stays_and_the_rest_follows_the_base() {
        let map = |pairs: &[(&'static str, i32)]| pairs.iter().copied().collect::<BTreeMap<_, _>>();
        let then = map(&[("a", 1), ("b", 1), ("gone", 1), ("cut", 1)]);
        let own = map(&[("a", 5), ("b", 1), ("gone", 1), ("mine", 7)]);
        let now = map(&[("a", 2), ("b", 3), ("cut", 4), ("new", 9)]);
        let merged = pick_each(&own, &then, &now);
        // `cut` вид убрал сам, `gone` убрали у основы.
        assert_eq!(merged, map(&[("a", 5), ("b", 3), ("mine", 7), ("new", 9)]));
    }

    #[test]
    fn lists_are_merged_by_number() {
        let merge = |own: &(u8, u8), then: &(u8, u8), now: &(u8, u8)| {
            (own.0, pick(&own.1, &then.1, &now.1))
        };
        let run = |own: &[(u8, u8)], then: &[(u8, u8)], now: &[(u8, u8)]| {
            pick_listed([own, then, now], |item| item.0, merge)
        };
        // Состав прежний: порядок и новое берутся у основы.
        assert_eq!(
            run(
                &[(1, 5), (2, 0)],
                &[(1, 0), (2, 0)],
                &[(2, 8), (3, 1), (1, 4)]
            ),
            [(2, 8), (3, 1), (1, 5)]
        );
        // Вид добавил своё и убрал общее: и то и другое остаётся.
        assert_eq!(
            run(
                &[(9, 9), (1, 0)],
                &[(1, 0), (2, 0)],
                &[(1, 6), (2, 7), (3, 3)]
            ),
            [(9, 9), (1, 6), (3, 3)]
        );
    }
}
