//! Простая модель: какая работа где лежит и какую из неё человек обязан получить назад. О том, как устроены запись, копии и вопросы, она не знает
//! ничего, а помнит только, что из чего выросло и на что согласились.
//!
//! Утверждений у неё два. Ни одна подтверждённая правка не исчезла из всех мест сразу. И следующий запуск предложит всё, что человек не сохранил и от
//! чего не отказался, а первой — последнюю работу; старого поверх нового не предлагают вовсе.
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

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
    pub path: PathBuf,
    pub work: Work,
    /// Лежит он там, куда кладут спасённое, а не там, куда просили записать.
    pub is_copy: bool,
}

/// Работа одного проекта, как бы его ни открывали: спасённую копию открыли — линия прежняя.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Line(u32);

/// Сбережённая работа, которую человеку ещё должны предложить.
#[derive(Debug)]
struct Owed {
    line: Line,
    work: Work,
    /// Когда её взяли в копию.
    at: u64,
    /// И когда в последний раз: пришлось ли класть её снова, снаружи не видно.
    again_at: u64,
    /// Файл в памяти компьютера, в который эту работу записали, и что в нём лежит. Пока он цел, о копии молчат, а сотрёт его перезагрузка — обязаны предложить.
    hidden_by: Option<(PathBuf, Work)>,
}

/// Работа, которую класть пробовали, а диск не ответил.
#[derive(Debug)]
pub struct Late {
    line: Line,
    work: Work,
    at: u64,
}

impl Late {
    pub const fn line(&self) -> Line {
        self.line
    }

    pub const fn work(&self) -> &Work {
        &self.work
    }
}

/// Работа, которая лежала на диске.
#[derive(Clone, Copy, Debug)]
struct Kept {
    since: u64,
    /// Лежала она только копиями, и ни в одном файле человека её не было.
    only_in_copies: bool,
}

#[derive(Default)]
pub struct Ledger {
    /// Что из чего выросло правками.
    grown: HashMap<Work, HashSet<Work>>,
    /// Когда эта работа была открыта в последний раз. После отмены прежняя снова новее той, которую отменили.
    open_at: HashMap<Work, u64>,
    clock: u64,
    /// Что лежало на диске в прошлый раз и с каких пор.
    kept: HashMap<Work, Kept>,
    /// Работа, от которой отказались. Копии её лежат свой срок, а потом уходят.
    declined: HashSet<Work>,
    declined_lines: HashSet<Line>,
    /// Работа, которую просили записать: она вправе встать на место той, из которой выросла.
    ///
    /// И когда об этом просили: записали её такой, какой она тогда была.
    asked_to_save: HashMap<Work, u64>,
    /// Работа, которую положили копией: она вправе встать на место своей же прежней копии.
    set_aside: HashSet<Work>,
    /// Копии, из которых открыли проект. Другая копия их не заменит: только запись в файл.
    rescued: HashSet<(PathBuf, Work)>,
    /// Что разрешили потерять.
    given_up: HashSet<Work>,
    /// Работа, которую с диска убрали не мы. Открытой она остаётся сохранённой: узнать об этом редактору не от кого.
    robbed: HashSet<Work>,
    /// Пустой проект, с которого начинают: терять в нём нечего.
    blank: HashSet<Work>,
    /// Последняя самая свежая.
    owed: Vec<Owed>,
    /// Всё, что хоть раз клали копией.
    copied: Vec<(Line, Work)>,
    /// Работа, от которой человек ушёл отменой. Предложить её не обязаны, но и за ошибку это не считают.
    undone: HashSet<Work>,
    lines: u32,
}

impl Ledger {
    pub fn grows(&mut self, from: &Work, into: &Work) {
        let next = self.grown.entry(from.clone()).or_default();
        next.insert(into.clone());
        if self.open_at.contains_key(into) {
            self.undone.insert(from.clone());
        }
        self.is_open(into);
    }

    /// Эта работа сейчас перед человеком.
    pub fn is_open(&mut self, work: &Work) {
        self.clock += 1;
        self.open_at.insert(work.clone(), self.clock);
    }

    pub fn is_blank(&mut self, work: Work) {
        self.is_open(&work);
        self.blank.insert(work);
    }

    pub fn is_asked_to_save(&mut self, work: &Work) {
        self.clock += 1;
        self.asked_to_save.insert(work.clone(), self.clock);
    }

    pub fn was_asked_to_save(&self, work: &Work) -> bool {
        self.asked_to_save.contains_key(work)
    }

    pub fn was_set_aside(&self, work: &Work) -> bool {
        self.set_aside.contains(work)
    }

    pub fn is_set_aside(&mut self, work: &Work) {
        self.set_aside.insert(work.clone());
    }

    pub fn is_rescued(&mut self, copy: &Found) {
        self.rescued.insert((copy.path.clone(), copy.work.clone()));
    }

    pub fn is_given_up(&mut self, work: &Work) {
        self.given_up.insert(work.clone());
    }

    pub fn is_taken_by_others(&mut self, work: &Work) {
        self.robbed.insert(work.clone());
    }

    pub fn was_taken_by_others(&self, work: &Work) -> bool {
        self.robbed.contains(work)
    }

    /// Пустой ли это проект: терять в нём нечего, и отказываться не от чего.
    pub fn is_nothing(&self, work: &Work) -> bool {
        self.blank.contains(work)
    }

    /// Согласие было на одно дело, и оно кончилось.
    pub fn forget_consents(&mut self) {
        self.given_up.clear();
    }

    /// Проект открыли. Спасённый — это по-прежнему та же работа, а остальные начинают свою.
    pub fn line_of(&mut self, rescued: Option<&Work>) -> Line {
        let owed = self.owed.iter().rev();
        let known = rescued.and_then(|work| {
            let mut owed = owed.filter(|owed| owed.work == *work);
            owed.next().map(|owed| owed.line)
        });
        known.unwrap_or_else(|| {
            self.lines += 1;
            Line(self.lines)
        })
    }

    /// Работа этой линии сбережена копией, и предложить обязаны её. Прежняя той же линии после этого не нужна.
    pub fn owes(&mut self, line: Line, work: &Work) {
        let late = self.is_late(line, work);
        let is_known = |owed: &&mut Owed| owed.line == line && owed.work == *work;
        match self.owed.iter_mut().find(is_known) {
            Some(known) => known.again_at = late.at,
            None => self.owes_late(late),
        }
    }

    /// То же о копии, которую нашли и открыли. Когда её взяли, здесь могли и не знать, и последней она быть не обязана.
    pub fn owes_found(&mut self, line: Line, work: &Work) {
        let is_known = self.owed.iter().any(|owed| owed.line == line);
        self.owes(line, work);
        if let Some(found) = self.owed.iter_mut().find(|owed| owed.line == line)
            && !is_known
        {
            found.at = 0;
        }
    }

    /// То же, а работа с тех пор ушла вперёд и вернулась: в копию её взяли позже всего, что просили записать, и прежней такой же тут мало.
    pub fn owes_anew(&mut self, line: Line, work: &Work) {
        self.is_settled(line);
        self.owes(line, work);
    }

    pub fn is_late(&mut self, line: Line, work: &Work) -> Late {
        self.clock += 1;
        let (work, at) = (work.clone(), self.clock);
        Late { line, work, at }
    }

    /// То же, а копия легла позже, чем её взяли. Новее сбережённой с тех пор она уже могла и не быть.
    pub fn owes_late(&mut self, late: Late) {
        let Late { line, work, at } = late;
        let has_newer = |owed: &Owed| owed.line == line && owed.at > at;
        if !self.owed.iter().any(has_newer) {
            self.is_settled(line);
            self.copied.push((line, work.clone()));
            let again_at = at;
            self.owed.push(Owed {
                line,
                work,
                at,
                again_at,
                hidden_by: None,
            });
        }
    }

    /// Увидели копии, о которых сказать было некому: их кладут и тогда, когда замолчал диск. Предложить их вправе, пока работа не лежит в файле.
    pub fn sees_copies(&mut self, line: Line, disk: &[Found]) {
        for copy in disk.iter().filter(|found| found.is_copy) {
            if !self.copied.iter().any(|(_, work)| *work == copy.work) {
                self.copied.push((line, copy.work.clone()));
            }
        }
    }

    /// Записать, что о копии этой линии спрашивать не надо, сейчас негде: могут спросить и ещё раз.
    pub fn may_be_asked_again(&mut self, line: Line) {
        // И о прежних копиях той же работы: убрать их тоже было нельзя.
        let copied = self.copied.iter().filter(|(own, _)| *own == line);
        self.undone.extend(copied.map(|(_, work)| work.clone()));
    }

    /// В файле лежит `saved`. Есть ли в нём и та, которую эта линия оставила в копии. `None` — взяли её в копию и раньше, и позже, чем просили записать.
    pub fn is_in_the_file(&self, line: Line, saved: &Work) -> Option<bool> {
        let asked_at = self.asked_to_save.get(saved);
        let owed = self.owed.iter().find(|owed| owed.line == line);
        let (Some(asked_at), Some(owed)) = (asked_at, owed) else {
            return Some(false);
        };
        match (owed.at <= *asked_at, owed.again_at <= *asked_at) {
            _ if owed.work == *saved => Some(true),
            (true, false) => None,
            (is_earlier, _) => Some(is_earlier),
        }
    }

    /// Работу этой линии записали в файл, или человек от неё отказался: предлагать нечего.
    pub fn is_settled(&mut self, line: Line) {
        self.owed.retain(|owed| owed.line != line);
    }

    /// От работы этой линии отказались: копии её теперь лежат, пока не выйдет срок.
    pub fn is_declined(&mut self, line: Line) {
        self.declined_lines.insert(line);
        let copied = self.copied.iter().filter(|(own, _)| *own == line);
        self.declined.extend(copied.map(|(_, work)| work.clone()));
    }

    pub fn was_declined(&self, line: Line) -> bool {
        self.declined_lines.contains(&line)
    }

    /// Всё, что ещё должны предложить: для рассказа о жизни.
    pub fn owed(&self) -> Vec<(Line, &Work)> {
        let owed = self.owed.iter();
        owed.map(|owed| (owed.line, &owed.work)).collect()
    }

    /// Должны ли ещё предложить что-нибудь из этой линии.
    pub fn owes_anything(&self, line: Line) -> bool {
        self.owed.iter().any(|owed| owed.line == line)
    }

    /// Работу этой линии записали в файл, которого перезагрузка не переживёт.
    pub fn is_hidden_by(&mut self, line: Line, file: &Path, saved: &Work) {
        for owed in self.owed.iter_mut().filter(|owed| owed.line == line) {
            owed.hidden_by = Some((file.to_owned(), saved.clone()));
        }
    }

    /// Спросить об этой работе вправе, а обязаны уже не её: чем она кончилась, снаружи не узнать.
    pub fn may_be_asked_about(&mut self, work: &Work) {
        self.undone.insert(work.clone());
    }

    /// Какая копия от какой пошла, уже не узнать: спросить могут о любой, которую когда-нибудь клали.
    pub fn may_be_asked_about_any(&mut self) {
        let copied = self.copied.iter().map(|(_, work)| work.clone());
        self.undone.extend(copied);
    }

    /// Эту копию стёрли не мы. Другой такой нет — предложить её больше нечем, а о прежних той же работы могут и спросить.
    pub fn loses_the_last_copy(&mut self, work: &Work) {
        self.robbed.insert(work.clone());
        let owed = self.owed.extract_if(.., |owed| owed.work == *work);
        let lines: Vec<_> = owed.map(|owed| owed.line).collect();
        for line in lines {
            self.may_be_asked_again(line);
        }
    }

    /// Компьютер перезагрузили: остались только работы из `left`.
    pub fn survives_a_restart(&mut self, left: &[Found]) {
        self.owed
            .retain(|owed| left.iter().any(|found| found.work == owed.work));
    }

    /// От этой работы отказались, когда копия её ещё не легла.
    pub fn declines_late(&mut self, late: Late) {
        self.declined.insert(late.work);
    }

    /// Работа, от которой отказались и которой никому больше не должны.
    pub fn declined(&self) -> HashSet<Work> {
        let is_owed = |work: &&Work| self.owed.iter().any(|owed| owed.work == **work);
        let all = self.declined.iter().filter(|work| !is_owed(work));
        all.cloned().collect()
    }

    /// То, что предложил запуск, самое свежее первым. `held` — работа, с которой сидят в другом окне: о ней молчат.
    /// `lies` — какая работа лежит в этом файле сейчас, а `saved` — всё, что лежит в проектах человека на постоянных дисках: пришла ли она туда этой дорогой или через другой файл, неважно.
    pub fn check_offered(
        &self,
        offered: &[Work],
        held: Option<Line>,
        saved: &[Work],
        lies: impl Fn(&Path) -> Option<Work>,
    ) -> Result<(), String> {
        let is_hidden = |owed: &Owed| {
            let hidden_by = owed.hidden_by.as_ref();
            // Тот же файл с тех пор могли и дописать: прежняя работа в нём осталась.
            let holds = |lies: &Work, saved| lies == saved || self.is_newer(&owed.work, lies);
            hidden_by
                .is_some_and(|(file, saved)| lies(file).is_some_and(|lies| holds(&lies, saved)))
        };
        let owed = self.owed.iter().filter(|owed| Some(owed.line) != held);
        let owed: Vec<_> = owed.filter(|owed| !is_hidden(owed)).collect();
        let is_saved = |work: &Work| {
            // Предложили то, что из неё выросло, — она там вся. Пустой проект каждый запуск открывает заново, и по часам он всегда последний.
            let is_grown = |into: &Work| match self.is_nothing(work) {
                true => self.has_grown_into(work, into),
                false => self.is_newer(work, into),
            };
            let mut saved = saved.iter().chain(offered);
            saved.any(|saved| saved == work || is_grown(saved))
        };
        let mut missing = owed.iter().filter(|owed| !offered.contains(&owed.work));
        let missing = missing.find(|owed| !is_saved(&owed.work));
        if let Some(missing) = missing {
            return Err(format!("не предложили {missing:?}"));
        }
        let owed_as = |work: &Work| owed.iter().find(|owed| owed.work == *work);
        let spare = offered.iter().find(|work| {
            let is_owed = owed_as(work).is_some();
            !is_owed && !self.undone.contains(work)
        });
        if let Some(spare) = spare {
            return Err(format!("предложили лишнее {spare:?}, а должны {owed:?}"));
        }
        let first = offered.iter().find_map(owed_as);
        // О той, что нашлась в файле, не спросили, и новее предложенной она быть вправе.
        let is_the_last = |first: &Owed| {
            let mut asked = owed.iter().filter(|owed| offered.contains(&owed.work));
            asked.all(|owed| owed.at <= first.again_at)
        };
        // Пустых проектов бывает и два: по содержимому их не различить, и годится любой.
        let is_any_last = |first: &Owed| {
            let mut alike = owed.iter().filter(|owed| owed.work == first.work);
            alike.any(|own| is_the_last(own))
        };
        if first.is_some_and(|first| !is_any_last(first)) {
            return Err(format!("первой предложили {first:?} из {owed:?}"));
        }
        Ok(())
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

    /// Всё, что лежало на диске, на месте. Или вместо него лежит то, что из него выросло и что просили записать либо отложили копией.
    /// `open` — то, что сейчас открыто в окнах.
    /// `may_expire` — вправе ли были убрать копии того, от чего отказались.
    pub fn check_disk(
        &mut self,
        disk: &[Found],
        open: &[&Work],
        may_expire: bool,
    ) -> Result<(), String> {
        let declined = self.declined();
        let is_rescued = |work: &Work| self.rescued.iter().any(|(_, own)| own == work);
        for (former, kept) in &self.kept {
            let is_here = |found: &Found| found.work == *former;
            let took_its_place = |found: &Found| {
                let is_agreed = match found.is_copy {
                    true => self.set_aside.contains(&found.work) && !is_rescued(former),
                    false => self.asked_to_save.contains_key(&found.work),
                };
                // Человек мог и вернуться к ней отменой, уже после просьбы записать следующую: тогда она у него перед глазами.
                let is_here = open.contains(&former);
                let has_grown = || self.has_grown_into(former, &found.work);
                // А мог вернуться и уйти дальше другой дорогой. Записать следующую просили, когда прежняя уже лежала на диске: тогда она и правда следующая.
                let asked_at = self.asked_to_save.get(&found.work);
                let is_next = !found.is_copy && asked_at.is_some_and(|at| *at > kept.since);
                let is_newer = self.is_newer(former, &found.work);
                is_agreed && (is_newer || (is_here || is_next) && has_grown())
            };
            let is_safe = self.blank.contains(former)
                || self.given_up.contains(former)
                || self.robbed.contains(former)
                || may_expire && kept.only_in_copies && declined.contains(former)
                || disk.iter().any(is_here)
                || disk.iter().any(took_its_place);
            if !is_safe {
                return Err(format!("с диска пропала {former:?}"));
            }
        }
        let now = disk.iter().map(|found| {
            let known = self.kept.get(&found.work);
            let kept = Kept {
                since: known.map_or(self.clock, |known| known.since),
                only_in_copies: disk
                    .iter()
                    .all(|other| other.work != found.work || other.is_copy),
            };
            (found.work.clone(), kept)
        });
        self.kept = now.collect();
        // Её уже убрали, а такая же работа могла лечь и заново, обычной копией.
        self.rescued.retain(|(path, work)| {
            let mut left = disk.iter();
            left.any(|found| found.path == *path && found.work == *work)
        });
        Ok(())
    }

    /// Выросла ли `into` из `from` и была ли открыта позже. Одного родства мало: после отмены прежняя выросла из следующей, а следующая из прежней, и
    /// старый снимок поверх нового сошёл бы за законный.
    fn is_newer(&self, from: &Work, into: &Work) -> bool {
        self.open_at.get(into) >= self.open_at.get(from) && self.has_grown_into(from, into)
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
