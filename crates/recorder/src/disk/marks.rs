//! Что сталось с просьбами сберечь. Папок у запуска бывает две, нынешняя и прежняя, и судить о моменте по одной нельзя: в одной его не было
//! вовсе, а в другой он лежит и отмечен.
use crate::{entry::Period, fragments::FragmentId};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError},
};

/// Просьбы сберечь глазами одной папки.
#[derive(Clone, Default)]
pub(crate) struct Marks {
    /// Отметка лежит рядом с записью.
    pub set: Vec<FragmentId>,
    /// Запись об этом здесь есть или может быть, а отметить её не вышло: пробуют снова.
    pub waiting: Vec<FragmentId>,
    /// Запись об этом сюда не попала: отмечать нечего.
    pub missed: Vec<FragmentId>,
}

impl Marks {
    /// Известно ли, что с этим моментом. Нет — глава о нём ещё не приходила.
    pub fn know(&self, id: FragmentId) -> bool {
        let mut known = self.set.iter().chain(&self.waiting).chain(&self.missed);
        known.any(|own| *own == id)
    }

    /// Что перезапуска не переживёт: отметить ещё не вышло или записи об этом нет ни в одной папке.
    pub fn unmarked(folders: &[Self]) -> Vec<FragmentId> {
        let every = |of: fn(&Self) -> &Vec<FragmentId>| -> BTreeSet<FragmentId> {
            folders.iter().flat_map(of).copied().collect()
        };
        let set = every(|marks| &marks.set);
        let missed = every(|marks| &marks.missed);
        let nowhere = missed.difference(&set).copied();
        let unmarked: BTreeSet<_> = every(|marks| &marks.waiting)
            .into_iter()
            .chain(nowhere)
            .collect();
        unmarked.into_iter().collect()
    }
}

/// Время глав, которые за весь запуск не дошли до диска, от первой до последней. Приёмники сменяются, а потерянное остаётся потерянным.
#[derive(Clone, Default)]
pub(crate) struct Missed(Arc<Mutex<Option<Period>>>);

impl Missed {
    pub fn add(&self, period: Period) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *known = Some(known.map_or(period, |known| known.joined(period)));
    }

    pub fn overlaps(&self, period: Period) -> bool {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.is_some_and(|known| known.overlaps(period))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Момент лежит и отмечен в прежней папке, а в нынешней его и не было: он сбережён. Не отмечен там, где лежит, или не лежит нигде — нет.
    #[test]
    fn a_moment_is_safe_when_the_folder_that_has_it_says_so() {
        let [whole, waiting, nowhere] = [1, 2, 3].map(FragmentId);
        let former = Marks {
            set: vec![whole],
            waiting: vec![waiting],
            missed: vec![nowhere],
        };
        let current = Marks {
            set: vec![waiting],
            waiting: Vec::new(),
            missed: vec![whole, nowhere],
        };
        let unmarked = Marks::unmarked(&[former, current]);
        assert_eq!(unmarked, [waiting, nowhere]);
    }
}
