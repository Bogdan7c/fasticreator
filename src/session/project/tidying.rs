//! Уборка за проектом: лишние копии его работы и файлы, из которых он ушёл.
//!
//! Копия — последнее, что есть у человека. Убирает её только тот, кто подтвердил ту же работу в другом надёжном месте ([`Confirmed`]): записал её в
//! существующий файл или положил второй копией. Отказ, занятость, конец сеанса и «сохранять нечего» — не основание, а переписывать копию нельзя
//! никому: новая работа ложится рядом. Уборка идёт отдельным шагом, уже после подтверждения.
//!
//! Копии при этом не копятся: легла и сверена новая — прежняя своя уходит. А спасённую, с которой проект открыли, вторая копия не заменяет: убирает
//! её только запись в файл проекта. Открывали её запуск за запуском и каждый раз не сохраняли — в записке последней названы все прежние, и первая же
//! запись в файл убирает всю цепочку.
//!
//! Диск при этом бывает и зависшим. Поэтому окно само не убирает ничего: оно просит ([`ProjectHome::chore`]), а делает это другой поток.
use super::{
    KeptCopy, Lifetime, PutAside, Reached, SafePlaces, Work,
    home::{Place, ProjectHome, whole},
};
use crate::{project_file::OwnFile, terminal::say};
use kernel::{Moment, ProjectTurn};
use std::{
    path::Path,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Место, где лежит вся работа проекта `turn` до мига `saved`. Что она там и правда лежит, сверяют с диском ещё раз, прежде чем убирать.
pub(super) struct Confirmed {
    turn: ProjectTurn,
    saved: Moment,
    file: Arc<OwnFile>,
    kind: Kind,
}

/// Чем это место приходится проекту.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Его собственный файл: сюда работу просили записать, и копии отслужили все.
    OwnFile,
    /// Ещё одна копия, которая проживёт столько. Прежнюю свою она заменяет, а спасённую — нет: какой человек её открыл, такой она и лежит,
    /// пока он не сохранит проект.
    Copy(Lifetime),
}

/// Что делать с копией, раз её работа есть и в другом месте.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    Goes,
    /// Уходит вместе со всеми копиями прошлых запусков, от которых пошла.
    GoesWithAncestors,
    /// Остаётся, но спрашивать о ней при запуске незачем: новее неё есть другая.
    StaysQuiet,
    Stays,
}

impl Confirmed {
    pub fn in_file(turn: ProjectTurn, saved: Moment, file: &Arc<OwnFile>) -> Self {
        Self {
            turn,
            saved,
            file: Arc::clone(file),
            kind: Kind::OwnFile,
        }
    }

    pub fn in_copy(work: &Work, copy: &KeptCopy, lives: Lifetime) -> Self {
        Self {
            kind: Kind::Copy(lives),
            ..Self::in_file(work.turn, work.at, copy.file())
        }
    }

    /// Что ждёт эту копию, если место и правда на месте. Спрашивает диск.
    fn fate_of(&self, copy: &KeptCopy, places: &SafePlaces) -> Fate {
        if copy.file().real() == self.file.real() || !copy.is_covered_by(self.saved) {
            return Fate::Stays;
        }
        match self.kind {
            Kind::OwnFile if copy.is_rescued() => Fate::GoesWithAncestors,
            Kind::OwnFile => Fate::Goes,
            // Ту, что лежит на диске, не заменит та, которую сотрёт перезагрузка.
            Kind::Copy(Lifetime::UntilRestart)
                if places.lifetime_of(copy.path()) == Lifetime::Lasting =>
            {
                Fate::Stays
            }
            Kind::Copy(_) if copy.is_rescued() => Fate::StaysQuiet,
            Kind::Copy(_) => Fate::Goes,
        }
    }
}

/// Дела, для которых нужен диск, а ждать их не надо никому.
#[derive(Default)]
pub(super) struct Chores {
    /// Просит окно: ему диска ждать нельзя, и делает их другой поток. У службы и у чужой просьбы поток свой, и делают они всё сразу.
    are_aside: AtomicBool,
    unfinished: Mutex<usize>,
    has_ended: Condvar,
}

/// Дело кончилось, чем бы ни кончилось.
struct End<'a>(&'a Chores);

impl Drop for End<'_> {
    fn drop(&mut self) {
        *whole(&self.0.unfinished) -= 1;
        self.0.has_ended.notify_all();
    }
}

impl ProjectHome {
    /// С этого мига дисковые дела делают в стороне: проектом занялось окно.
    pub fn does_chores_aside(&self) {
        self.chores().are_aside.store(true, Ordering::Release);
    }

    /// Дело, для которого нужен диск. Чем оно кончилось, просившему всё равно.
    pub(crate) fn chore(&self, work: impl FnOnce(&Self) + Send + 'static) {
        if !self.chores().are_aside.load(Ordering::Acquire) {
            return work(self);
        }
        *whole(&self.chores().unfinished) += 1;
        let home = self.clone();
        let spawned = std::thread::Builder::new()
            .name("project-tidy".to_owned())
            .spawn(move || {
                let _end = End(home.chores());
                work(&home);
            });
        if let Err(error) = spawned {
            drop(End(self.chores()));
            say(format_args!("The project was not tidied up: {error}"));
        }
    }

    /// Ждёт, пока диск ответит на всё, о чём просили, но не дольше `patience`: программа уходит, а недоделанное доделает следующий запуск.
    pub fn finish_chores(&self, patience: Duration) {
        let chores = self.chores();
        let unfinished = whole(&chores.unfinished);
        let is_busy = |left: &mut usize| *left > 0;
        let waited = chores
            .has_ended
            .wait_timeout_while(unfinished, patience, is_busy);
        drop(waited.unwrap_or_else(PoisonError::into_inner));
    }

    /// Прибрано ли всё: ждать этого без срока могут только проверки.
    #[cfg(test)]
    pub fn wait_until_tidy(&self) {
        self.finish_chores(Duration::from_secs(60));
        assert_eq!(*whole(&self.chores().unfinished), 0, "диск не отвечает");
    }

    /// Вся работа до места `reached` лежит в своём файле. Файла нет — нет и подтверждения, и копии остаются.
    pub fn is_safe_in_file(&self, reached: Reached) {
        let confirmed = {
            let place = whole(&self.0.place);
            let own = place.own.as_ref().filter(|_| place.turn == reached.turn);
            own.map(|own| {
                let saved = Moment {
                    work: reached.work,
                    choices: place.choices_in_file,
                };
                Confirmed::in_file(reached.turn, saved, &own.file)
            })
        };
        if let Some(confirmed) = confirmed {
            self.tidy(&confirmed);
        }
    }

    /// То же, а лежит она в копии `kept`, которая проживёт столько: из своих остаётся одна эта.
    pub fn is_safe_in_copy(&self, work: &Work, kept: &KeptCopy, lives: Lifetime) {
        self.tidy(&Confirmed::in_copy(work, kept, lives));
    }

    /// Убирает копии открытого проекта, всё из которых есть и в подтверждённом месте. Копии другого не трогают: пока один берегли, открыть
    /// могли и другой, и сбережённое — не о нём.
    pub(super) fn tidy(&self, confirmed: &Confirmed) {
        let copies = {
            let place = whole(&self.0.place);
            if place.turn != confirmed.turn {
                return;
            }
            place.copies.clone()
        };
        let gone = self.remove_spare(&copies, confirmed);
        // Диска к этому мигу уже не касаются.
        let mut place = whole(&self.0.place);
        if place.turn == confirmed.turn {
            let is_needed = |copy: &KeptCopy| !gone.iter().any(|gone| gone.is_same(copy));
            place.copies.retain(is_needed);
        }
    }

    /// Убирает лишние и отдаёт те, о которых помнить больше незачем. Диск не отдал — помнить надо: уберут со следующей записью.
    fn remove_spare(&self, copies: &[KeptCopy], confirmed: &Confirmed) -> Vec<KeptCopy> {
        let places = self.safe_places();
        let spare = copies
            .iter()
            .map(|copy| (copy, confirmed.fate_of(copy, &places)));
        let spare: Vec<_> = spare.filter(|(_, fate)| *fate != Fate::Stays).collect();
        // Место, где та же работа, читают и сверяют, только когда и правда есть что убирать.
        if spare.is_empty() || !confirmed.file.is_as_we_left() {
            return Vec::new();
        }
        let gone = spare.into_iter().filter(|(copy, fate)| match fate {
            Fate::Goes => self.remove(copy),
            // Сама она уходит последней: только она и помнит остальных.
            Fate::GoesWithAncestors => self.remove_ancestors(copy) && self.remove(copy),
            Fate::StaysQuiet => {
                copy.is_known();
                false
            }
            Fate::Stays => false,
        });
        gone.map(|(copy, _)| copy.clone()).collect()
    }

    /// Очередь у файла одна и у того, кто его пишет, и у того, кто убирает. Что он — всё ещё копия, а не дом проекта, смотрят, уже заняв её: начали писать в него проект
    /// раньше — это видно, начнут позже — подождут, пока его уберут, и заведут заново.
    fn remove(&self, copy: &KeptCopy) -> bool {
        let Some(_turn) = self.0.queue.try_take(copy.file().real()) else {
            return false;
        };
        let is_free = whole(&self.0.place).is_free_of(copy);
        is_free && copy.remove()
    }

    /// Работа, которая от них пошла, легла в настоящий файл: копии прошлых запусков больше не нужны ни одна. Чужое на их месте, изменённое и
    /// открытое в другом окне остаётся. `false` — какую-то диск не отдал: помнить о них ещё надо.
    fn remove_ancestors(&self, copy: &KeptCopy) -> bool {
        let known = copy.ancestors().iter();
        let left = known.filter_map(|known| KeptCopy::remembered(known, &self.0.locks));
        // Не отдал одну — остальные всё равно пробуют.
        left.fold(true, |are_gone, left| self.remove(&left) && are_gone)
    }

    /// Проект записали прямо в копию, и она теперь его дом. А те, от которых она пошла, лежат по-прежнему.
    pub(super) fn tidy_ancestors(&self, moved_in: &[KeptCopy], confirmed: &Confirmed) {
        let mut heirs = moved_in
            .iter()
            .filter(|copy| !copy.ancestors().is_empty())
            .peekable();
        if heirs.peek().is_some() && confirmed.file.is_as_we_left() {
            // Помнить о них после этого некому: копия, где они названы, стала проектом.
            for copy in heirs.filter(|copy| !self.remove_ancestors(copy)) {
                let path = copy.path().display();
                say(format_args!("Older copies of {path} stay beside it"));
            }
        }
    }

    /// Проект сменили. Его файл отпускают сразу, даже если его ещё допишут: ждать его могут уже сейчас. Копии остаются человеку, а легла работа в
    /// сторону — из своих остаётся одна последняя.
    pub(super) fn leave(&self, former: &Place, aside: Option<&PutAside>) {
        if let Some(own) = &former.own {
            own.file.let_go();
        }
        let gone = aside.map(|aside| {
            let confirmed = Confirmed::in_copy(aside.work(), aside.copy(), Lifetime::Lasting);
            self.remove_spare(&former.copies, &confirmed)
        });
        // О той, что отложена, человеку ещё скажут: при следующем запуске.
        let mut done = gone.unwrap_or_default();
        done.extend(aside.map(|aside| aside.copy().clone()));
        let left = former.copies.iter();
        left.filter(|copy| !done.iter().any(|done| done.is_same(copy)))
            .for_each(KeptCopy::leave);
    }

    /// Человек расстаётся с проектом, не записав его. Копии с его работой остаются лежать.
    pub fn part_with_copies(&self) {
        let copies = std::mem::take(&mut whole(&self.0.place).copies);
        self.chore(move |_| copies.iter().for_each(KeptCopy::leave));
    }

    /// Программа закрывается: файл отпускают, и другое окно сможет в него писать.
    pub fn let_go(&self) {
        let held = self.held_files();
        self.chore(move |_| held.iter().for_each(|held| held.let_go()));
    }

    fn chores(&self) -> &Chores {
        &self.0.chores
    }
}

impl Place {
    /// Ничей ли это больше файл: ни дом проекта, ни место, куда его прямо сейчас пишут, ни копия, которую открыли заново.
    fn is_free_of(&self, copy: &KeptCopy) -> bool {
        let real = copy.file().real();
        let own = self.own.as_ref().map(|own| own.file.real());
        let mut homes = [own, self.claimed.as_deref()].into_iter().flatten();
        let is_other_there = |known: &KeptCopy| !known.is_same(copy) && known.file().real() == real;
        !homes.any(|home: &Path| home == real) && !self.copies.iter().any(is_other_there)
    }
}
