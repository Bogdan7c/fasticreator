//! Простая модель: какая работа где лежит. О том, как устроены запись, копии и вопросы, она не знает ничего, а помнит только, что из чего выросло и
//! на что согласились.
//!
//! Утверждение у неё одно: ни одна подтверждённая правка не исчезла из всех мест сразу.
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

/// Работа по её содержимому: ширина кадра и метки. Каждая правка ставит то, чего раньше не было, поэтому двух разных работ с одним содержимым не
/// бывает.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Work {
    pub width: u32,
    pub marks: BTreeSet<i64>,
}

/// Проект, найденный на диске.
#[derive(Debug)]
pub struct Found {
    #[expect(dead_code, reason = "его читает человек, когда проверка упала")]
    pub path: PathBuf,
    pub work: Work,
    /// Лежит он там, куда кладут спасённое, а не там, куда просили записать.
    pub is_copy: bool,
}

#[derive(Default)]
pub struct Ledger {
    /// Что из чего выросло правками.
    grown: HashMap<Work, HashSet<Work>>,
    /// Что лежало на диске в прошлый раз.
    kept: HashSet<Work>,
    /// Работа, которую просили записать: она вправе встать на место той, из которой выросла.
    asked_to_save: HashSet<Work>,
    /// Работа, отложенная копией, когда с проектом и правда расстались.
    set_aside: HashSet<Work>,
    /// Работа, с которой проект открыли из копии. Другая копия её не заменит: только запись в файл.
    rescued: HashSet<Work>,
    /// Что разрешили потерять.
    given_up: HashSet<Work>,
    /// Работа, которую с диска убрали не мы. Открытой она остаётся сохранённой: узнать об этом редактору не от кого.
    robbed: HashSet<Work>,
    /// Пустой проект, с которого начинают: терять в нём нечего.
    blank: HashSet<Work>,
}

impl Ledger {
    pub fn grows(&mut self, from: &Work, into: &Work) {
        let next = self.grown.entry(from.clone()).or_default();
        next.insert(into.clone());
    }

    pub fn is_blank(&mut self, work: Work) {
        self.blank.insert(work);
    }

    pub fn is_asked_to_save(&mut self, work: &Work) {
        self.asked_to_save.insert(work.clone());
    }

    pub fn was_asked_to_save(&self, work: &Work) -> bool {
        self.asked_to_save.contains(work)
    }

    pub fn is_set_aside(&mut self, work: &Work) {
        self.set_aside.insert(work.clone());
    }

    pub fn is_rescued(&mut self, work: &Work) {
        self.rescued.insert(work.clone());
    }

    pub fn is_given_up(&mut self, work: &Work) {
        self.given_up.insert(work.clone());
    }

    pub fn is_taken_by_others(&mut self, work: &Work) {
        self.robbed.insert(work.clone());
    }

    /// Согласие было на одно дело, и оно кончилось.
    pub fn forget_consents(&mut self) {
        self.given_up.clear();
    }

    /// С работой `work` расстались: в памяти её больше нет.
    pub fn check_parted(&self, work: &Work, disk: &[Found]) -> Result<(), String> {
        let is_safe = self.blank.contains(work)
            || self.given_up.contains(work)
            || self.robbed.contains(work)
            || disk.iter().any(|found| found.work == *work);
        is_safe
            .then_some(())
            .ok_or_else(|| format!("из памяти пропала {work:?}"))
    }

    /// Всё, что лежало на диске, на месте. Или вместо него лежит то, что из него выросло и что просили записать либо отложили, расставаясь.
    pub fn check_disk(&mut self, disk: &[Found]) -> Result<(), String> {
        for former in &self.kept {
            let is_here = |found: &Found| found.work == *former;
            let took_its_place = |found: &Found| {
                let is_agreed = match found.is_copy {
                    true => self.set_aside.contains(&found.work) && !self.rescued.contains(former),
                    false => self.asked_to_save.contains(&found.work),
                };
                is_agreed && self.has_grown_into(former, &found.work)
            };
            let is_safe = self.blank.contains(former)
                || self.given_up.contains(former)
                || self.robbed.contains(former)
                || disk.iter().any(is_here)
                || disk.iter().any(took_its_place);
            if !is_safe {
                return Err(format!("с диска пропала {former:?}"));
            }
        }
        self.kept = disk.iter().map(|found| found.work.clone()).collect();
        Ok(())
    }

    fn has_grown_into(&self, from: &Work, into: &Work) -> bool {
        let mut seen = HashSet::from([from]);
        let mut left = vec![from];
        while let Some(work) = left.pop() {
            if work == into {
                return true;
            }
            let next = self.grown.get(work).into_iter().flatten();
            left.extend(next.filter(|work| seen.insert(work)));
        }
        false
    }
}
