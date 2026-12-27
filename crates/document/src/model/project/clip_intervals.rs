//! Поиск клипов в окне времени при произвольных перекрытиях на дорожке.
//!
//! Начала клипов упорядочены, концы — нет. Индекс хранит максимальный конец каждого
//! поддерева, чтобы пропускать целые группы клипов, окончившихся до окна. Один длинный
//! клип не заставляет обходить все короткие клипы, лежащие между ним и видимой частью.

use std::sync::{Arc, OnceLock};

use super::{Clip, Track};
use crate::model::time::Time;

/// Производный индекс; его наличие не меняет равенство или сохранность документа.
#[derive(Debug, Clone, Default)]
pub(super) struct ClipIntervals(OnceLock<Arc<IntervalEnds>>);

impl PartialEq for ClipIntervals {
    fn eq(&self, _other: &Self) -> bool {
        // Фактом документа остаётся список клипов; ленивый индекс лишь ускоряет чтение.
        true
    }
}

impl ClipIntervals {
    fn get(&self, clips: &[Clip]) -> &IntervalEnds {
        // Снимки истории разделяют готовый неизменяемый индекс. После правки дорожка
        // забывает только свою копию, не затрагивая индекс другого снимка.
        self.0.get_or_init(|| Arc::new(IntervalEnds::build(clips)))
    }

    fn invalidate(&mut self) {
        self.0.take();
    }
}

#[derive(Debug)]
struct IntervalEnds {
    // Листья лежат начиная с leaf_count; нулевой элемент не используется.
    max_end: Vec<Time>,
    leaf_count: usize,
}

impl IntervalEnds {
    fn build(clips: &[Clip]) -> Self {
        let leaf_count = clips.len().max(1).next_power_of_two();
        let mut max_end = vec![Time::ZERO; leaf_count * 2];
        for (index, clip) in clips.iter().enumerate() {
            max_end[leaf_count + index] = clip.end();
        }
        for node in (1..leaf_count).rev() {
            max_end[node] = max_end[node * 2].max(max_end[node * 2 + 1]);
        }
        Self {
            max_end,
            leaf_count,
        }
    }

    fn window(&self, first: Time, end_limit: usize) -> ClipWindow<'_> {
        ClipWindow {
            ends: self,
            first,
            end_limit,
            pending: vec![(1, 0, self.leaf_count)],
        }
    }
}

/// Обход подходящих листьев слева направо; глубина стека ограничена высотой индекса.
struct ClipWindow<'a> {
    ends: &'a IntervalEnds,
    first: Time,
    end_limit: usize,
    // Номер узла и полуоткрытый диапазон номеров клипов, покрываемый этим узлом.
    pending: Vec<(usize, usize, usize)>,
}

impl Iterator for ClipWindow<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some((node, start, end)) = self.pending.pop() {
            if start >= self.end_limit || self.ends.max_end[node] < self.first {
                continue;
            }
            if end - start == 1 {
                return Some(start);
            }
            let middle = start + (end - start) / 2;
            // Стек сначала обработает левую ветку: порядок совпадёт с порядком дорожки.
            self.pending.push((node * 2 + 1, middle, end));
            self.pending.push((node * 2, start, middle));
        }
        None
    }
}

impl Track {
    /// Номера клипов, пересекающих закрытое окно времени, в порядке дорожки.
    ///
    /// Закрытые границы нужны представлению: клип на самой кромке ещё может иметь
    /// видимый штрих. Метод не меняет клипы, выделение, историю или монтажные правила.
    pub fn clip_indices_in_window(
        &self,
        first: Time,
        last: Time,
    ) -> impl Iterator<Item = usize> + '_ {
        let end_limit = if first <= last {
            self.clips.partition_point(|clip| clip.start() <= last)
        } else {
            0
        };
        self.clip_intervals
            .get(&self.clips)
            .window(first, end_limit)
    }

    /// Геометрия или состав списка изменились: следующий читатель построит новый индекс.
    pub(super) fn invalidate_clip_intervals(&mut self) {
        self.clip_intervals.invalidate();
    }

    /// Изменение начала клипа может поменять порядок на дорожке с перекрытиями.
    pub(super) fn reorder_after_clip_geometry_change(&mut self) {
        self.clips.sort_by_key(Clip::start);
        self.invalidate_clip_intervals();
    }
}

#[cfg(test)]
#[path = "clip_intervals_tests.rs"]
mod tests;
