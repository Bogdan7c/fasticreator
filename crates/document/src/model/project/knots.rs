//! Поиск кругов среди вопросов, которые ждут друг друга.
//!
//! Круг — это вопросы, от каждого из которых можно дойти до каждого. Все такие круги находят за один проход по связям (алгоритм Тарьяна) и своим списком, а
//! не вызовом в вызове: цепочка бывает длиннее, чем хватило бы стека потока.
use std::{collections::HashMap, hash::Hash};

/// Вопросы по кругам: у каждого круга свой номер. Кто ни в каком круге не стоит, того здесь нет.
#[derive(Debug, Clone)]
pub(super) struct Knots<N> {
    number_of: HashMap<N, usize>,
    count: usize,
}

impl<N> Default for Knots<N> {
    fn default() -> Self {
        Self {
            number_of: HashMap::new(),
            count: 0,
        }
    }
}

/// Что известно о вопросе, пока идёт проход.
struct Seen {
    number: usize,
    /// Самый ранний вопрос, до которого отсюда можно дойти.
    earliest: usize,
    /// Ещё не решено, в каком он круге.
    is_open: bool,
}

impl<N: Copy + Eq + Hash> Knots<N> {
    /// Круги, до которых можно дойти от `roots`. `next` — чего ждёт вопрос.
    pub(super) fn from(roots: impl IntoIterator<Item = N>, next: impl Fn(N) -> Vec<N>) -> Self {
        let mut seen: HashMap<N, Seen> = HashMap::new();
        let mut open: Vec<N> = Vec::new();
        let mut knots = Self::default();
        for root in roots {
            if seen.contains_key(&root) {
                continue;
            }
            // Путь от корня: вопрос и то, чего он ждёт и куда ещё не ходили.
            let mut way = vec![(root, enter(root, &mut seen, &mut open, &next))];
            while let Some((question, left)) = way.last_mut() {
                let question = *question;
                if let Some(asked) = left.pop() {
                    match seen.get(&asked) {
                        None => way.push((asked, enter(asked, &mut seen, &mut open, &next))),
                        Some(known) if known.is_open => {
                            let number = known.number;
                            reach(&mut seen, question, number);
                        }
                        Some(_) => {}
                    }
                    continue;
                }
                way.pop();
                let (number, earliest) = {
                    let own = &seen[&question];
                    (own.number, own.earliest)
                };
                if let Some((before, _)) = way.last() {
                    reach(&mut seen, *before, earliest);
                }
                if number == earliest {
                    knots.close(question, &mut seen, &mut open, &next);
                }
            }
        }
        knots
    }

    /// Вопрос, раньше которого отсюда никуда не дойти: всё, что открыто после него, — один круг.
    fn close(
        &mut self,
        first: N,
        seen: &mut HashMap<N, Seen>,
        open: &mut Vec<N>,
        next: &impl Fn(N) -> Vec<N>,
    ) {
        let from = open.iter().rposition(|own| *own == first).unwrap_or(0);
        let knot = open.split_off(from);
        for own in &knot {
            if let Some(own) = seen.get_mut(own) {
                own.is_open = false;
            }
        }
        // Один вопрос — круг, только когда он ждёт сам себя.
        if knot.len() > 1 || next(first).contains(&first) {
            let number = self.count;
            self.number_of
                .extend(knot.into_iter().map(|own| (own, number)));
            self.count += 1;
        }
    }

    /// Добавляет круги, найденные среди других вопросов.
    pub(super) fn join(&mut self, other: Self) {
        let other_numbers = other.number_of.into_iter();
        let before = self.count;
        self.number_of
            .extend(other_numbers.map(|(own, number)| (own, before + number)));
        self.count += other.count;
    }

    pub(super) fn contains(&self, question: N) -> bool {
        self.number_of.contains_key(&question)
    }

    pub(super) fn are_one(&self, one: N, other: N) -> bool {
        let own = self.number_of.get(&one);
        own.is_some() && own == self.number_of.get(&other)
    }

    pub(super) fn questions(&self) -> impl Iterator<Item = N> + '_ {
        self.number_of.keys().copied()
    }
}

fn enter<N: Copy + Eq + Hash>(
    question: N,
    seen: &mut HashMap<N, Seen>,
    open: &mut Vec<N>,
    next: &impl Fn(N) -> Vec<N>,
) -> Vec<N> {
    let number = seen.len();
    let known = Seen {
        number,
        earliest: number,
        is_open: true,
    };
    seen.insert(question, known);
    open.push(question);
    next(question)
}

/// Отсюда дошли до вопроса с номером `number`.
fn reach<N: Copy + Eq + Hash>(seen: &mut HashMap<N, Seen>, from: N, number: usize) {
    if let Some(own) = seen.get_mut(&from) {
        own.earliest = own.earliest.min(number);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knots(ways: &[(u32, &[u32])]) -> Knots<u32> {
        let next = |own: u32| {
            let way = ways.iter().find(|(from, _)| *from == own);
            way.map(|(_, to)| to.to_vec()).unwrap_or_default()
        };
        Knots::from(ways.iter().map(|(from, _)| *from), next)
    }

    #[test]
    fn a_way_that_meets_again_is_not_a_circle() {
        assert!(
            knots(&[(1, &[2, 3]), (2, &[4]), (3, &[4]), (4, &[])])
                .number_of
                .is_empty()
        );
    }

    #[test]
    fn circles_are_told_apart() {
        // 1 → 2 → 3 → 1, оттуда к 4 ⇄ 5, а 6 ждёт сам себя.
        let found = knots(&[
            (1, &[2]),
            (2, &[3]),
            (3, &[1, 4]),
            (4, &[5]),
            (5, &[4, 6]),
            (6, &[6]),
        ]);
        assert!(found.are_one(1, 2) && found.are_one(2, 3) && found.are_one(4, 5));
        assert!(!found.are_one(3, 4) && !found.are_one(5, 6));
        assert!(found.are_one(6, 6));
        let found = knots(&[(7, &[1]), (1, &[2]), (2, &[1])]);
        assert!(!found.contains(7) && found.contains(1));
    }

    #[test]
    fn joined_circles_stay_apart() {
        let mut found = knots(&[(1, &[2]), (2, &[1])]);
        found.join(knots(&[(3, &[4]), (4, &[3])]));
        assert!(found.are_one(1, 2) && found.are_one(3, 4) && !found.are_one(1, 3));
    }

    /// Цепочка длиннее любого стека.
    #[test]
    fn a_very_long_way_is_walked() {
        const LENGTH: u32 = 200_000;
        let next = |own: u32| vec![(own + 1) % LENGTH];
        let found = Knots::from([0], next);
        assert!(found.are_one(0, LENGTH - 1));
    }
}
