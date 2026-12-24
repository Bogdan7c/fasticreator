//! Кому какой буфер достанется. Большинство чисел нужно лишь соседней операции, поэтому один
//! буфер по очереди служит многим: у глубокой сети это сотни мегабайт вместо гигабайтов.
use std::ops::RangeInclusive;

/// Числа и операции, в которых они участвуют.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Usage {
    pub(crate) bytes: u64,
    /// `None`: числа нужны и вне прогона, делить их буфер нельзя.
    pub(crate) life: Option<(usize, usize)>,
}

/// Раздача буферов.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Какой буфер достался каждым числам.
    pub(crate) slots: Vec<usize>,
    /// Размер каждого буфера.
    pub(crate) sizes: Vec<u64>,
    /// Переходит ли буфер этих чисел к другим: после прогона в нём может лежать что угодно.
    pub(crate) is_passed_on: Vec<bool>,
}

impl Plan {
    pub(crate) fn new(usages: &[Usage]) -> Self {
        let mut plan = Self {
            slots: vec![0; usages.len()],
            sizes: Vec::new(),
            is_passed_on: usages.iter().map(|usage| usage.life.is_some()).collect(),
        };
        let mut shared = Vec::new();
        for (index, usage) in usages.iter().enumerate() {
            match usage.life {
                Some((from, to)) => shared.push((from..=to, index)),
                None => plan.slots[index] = plan.add(usage.bytes),
            }
        }
        shared.sort_by_key(|(life, index)| (*life.start(), *index));
        // Буферы, которыми делятся, и до какой операции каждый занят.
        let mut busy: Vec<(usize, usize)> = Vec::new();
        for (life, index) in shared {
            plan.slots[index] = plan.share(&mut busy, &life, usages[index].bytes);
        }
        plan
    }

    fn add(&mut self, bytes: u64) -> usize {
        self.sizes.push(bytes);
        self.sizes.len() - 1
    }

    /// Свободный буфер: лучше самый тесный из подходящих, а если все малы — самый большой.
    fn share(
        &mut self,
        busy: &mut Vec<(usize, usize)>,
        life: &RangeInclusive<usize>,
        bytes: u64,
    ) -> usize {
        let best = busy
            .iter_mut()
            .filter(|(_, until)| until < life.start())
            .min_by_key(|(slot, _)| {
                let size = self.sizes[*slot];
                (size < bytes, size.abs_diff(bytes))
            });
        if let Some((slot, until)) = best {
            *until = *life.end();
            self.sizes[*slot] = self.sizes[*slot].max(bytes);
            return *slot;
        }
        let slot = self.add(bytes);
        busy.push((slot, *life.end()));
        slot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn usage(bytes: u64, from: usize, to: usize) -> Usage {
        Usage {
            bytes,
            life: Some((from, to)),
        }
    }

    #[test]
    fn a_chain_of_layers_lives_in_two_buffers() {
        let chain: Vec<_> = (0..10).map(|step| usage(100, step, step + 1)).collect();
        let plan = Plan::new(&chain);
        assert_eq!(plan.sizes, [100, 100]);
        // Вход и выход одной операции всегда в разных буферах.
        assert!(plan.slots.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn numbers_needed_outside_keep_their_own_buffer() {
        let kept = Usage {
            bytes: 7,
            life: None,
        };
        let plan = Plan::new(&[kept, usage(50, 0, 1), kept, usage(50, 2, 3)]);
        assert_eq!(plan.slots, [0, 2, 1, 2]);
        assert_eq!(plan.sizes, [7, 7, 50]);
    }

    #[test]
    fn a_small_buffer_grows_instead_of_adding_another() {
        let plan = Plan::new(&[usage(10, 0, 0), usage(90, 1, 1), usage(20, 2, 2)]);
        assert_eq!(plan.sizes, [90]);
    }
}
