//! Уборка за проектом: лишние копии его работы и файлы, из которых он ушёл.
//!
//! Копия — последнее, что есть у человека. Убирает её только тот, кто подтвердил ту же работу в другом надёжном месте ([`Confirmed`]): записал её в
//! существующий файл или положил второй копией. Отказ, занятость, конец сеанса и «сохранять нечего» — не основание, а переписывать копию нельзя
//! никому: новая работа ложится рядом. Уборка идёт отдельным шагом, уже после подтверждения.
//!
//! Что в каком месте есть, решают отметки самой работы: убирает копию только та запись, в которую вошло всё до её места. Запись, начатая раньше, новой копии не касается, даже
//! если дописали её позже.
//!
//! Копии при этом не копятся: легла и сверена новая — прежняя своя уходит. А спасённую, с которой проект открыли, вторая копия не заменяет: убирает
//! её только запись в файл проекта. Открывали её запуск за запуском и каждый раз не сохраняли — первая же запись в файл убирает все такие копии, в какой бы папке они ни лежали.
//!
//! Основания проверяет тот, кто убирает, и последним: копия уже заперта и прочитана, ждать больше нечего. Проверили раньше — пока ждали, файл с той же работой могли и
//! подменить.
//!
//! Диск при этом бывает и зависшим. Поэтому окно само не убирает ничего: оно просит ([`ProjectHome::chore`]), а делает это другой поток.
use super::{
    KeptCopy, Lifetime, Offered, PLACE_ANSWERS_WITHIN, PutAside, Reached, SafePlaces,
    copies::TakenAway,
    home::{Place, ProjectHome, whole},
    in_time::within,
    places::Decided,
};
use crate::{
    project_file::{OwnFile, WorkMarks},
    terminal::say,
};
use kernel::{Moment, ProjectTurn};
use std::{
    path::Path,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Место, где лежит вся работа `work` проекта `turn`. Что она там и правда лежит, сверяют с диском ещё раз, прежде чем убирать.
#[derive(Debug, Clone)]
pub(super) struct Confirmed {
    turn: ProjectTurn,
    work: WorkMarks,
    place: Where,
}

/// Чем это место приходится проекту.
#[derive(Debug, Clone)]
enum Where {
    /// Его собственный файл: сюда работу просили записать, и копии отслужили все.
    OwnFile(Arc<OwnFile>),
    /// Ещё одна копия, которая проживёт столько. Прежнюю свою она заменяет, а спасённую — нет: какой человек её открыл, такой она и лежит,
    /// пока он не сохранит проект.
    Copy(KeptCopy, Lifetime),
}

/// Что делать с копией, раз её работа есть и в другом месте.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    Goes,
    Stays,
}

impl Confirmed {
    pub fn in_file(turn: ProjectTurn, work: WorkMarks, file: &Arc<OwnFile>) -> Self {
        Self {
            turn,
            work,
            place: Where::OwnFile(Arc::clone(file)),
        }
    }

    pub fn in_copy(turn: ProjectTurn, copy: &KeptCopy, lives: Lifetime) -> Self {
        Self {
            turn,
            work: copy.work().clone(),
            place: Where::Copy(copy.clone(), lives),
        }
    }

    fn file(&self) -> &Arc<OwnFile> {
        match &self.place {
            Where::OwnFile(file) => file,
            Where::Copy(copy, _) => copy.file(),
        }
    }

    /// Сверяет место с диском. Копии мало лежать: прежнюю она заменит, только если и предложат потом её.
    fn is_in_place(&self, places: &SafePlaces) -> bool {
        match &self.place {
            Where::OwnFile(file) => file.is_as_we_left(),
            Where::Copy(copy, _) => copy.is_in_place() && places.is_unanswered(copy.work()),
        }
    }

    /// Сколько это место проживёт. Спрашивает диск.
    fn lifetime(&self, places: &SafePlaces) -> Lifetime {
        match &self.place {
            Where::OwnFile(file) => places.lifetime_of(file.real()),
            Where::Copy(_, lives) => *lives,
        }
    }

    /// Что ждёт эту копию, если место и правда на месте. Спрашивает диск.
    fn fate_of(&self, copy: &KeptCopy, places: &SafePlaces) -> Fate {
        let is_spare = copy.file().real() != self.file().real() && self.work.cover_all(copy.work());
        if !is_spare || matches!(self.place, Where::Copy(..)) && copy.is_rescued() {
            return Fate::Stays;
        }
        // То, что лежит на диске, не заменит то, что сотрёт перезагрузка, чем бы оно ни было: копией или самим файлом проекта.
        // А о чём диск не ответил, то не заменяет ничего.
        match (self.lifetime(places), places.lifetime_of(copy.path())) {
            (Lifetime::Lasting, _) | (Lifetime::UntilRestart, Lifetime::UntilRestart) => Fate::Goes,
            _ => Fate::Stays,
        }
    }

    /// Есть ли работа этой копии здесь до сих пор. Спрашивают, уже держа копию, поэтому дольше срока не ждут: зависший диск — это не «есть».
    pub fn still_replaces(&self, copy: &KeptCopy, places: &SafePlaces) -> bool {
        let (confirmed, copy, places) = (self.clone(), copy.clone(), places.clone());
        let asked = within(&|| PLACE_ANSWERS_WITHIN, move || {
            confirmed.fate_of(&copy, &places) == Fate::Goes && confirmed.is_in_place(&places)
        });
        asked.unwrap_or(false)
    }

    /// То же о работе `known`, копии которой у проекта нет: её оставил один из прошлых запусков или ещё не положили. До перезагрузки — это мало.
    pub fn still_holds(&self, known: &WorkMarks, places: &SafePlaces) -> bool {
        if !self.work.cover_all(known) {
            return false;
        }
        let (confirmed, places) = (self.clone(), places.clone());
        let asked = within(&|| PLACE_ANSWERS_WITHIN, move || {
            confirmed.lifetime(&places) == Lifetime::Lasting && confirmed.is_in_place(&places)
        });
        asked.unwrap_or(false)
    }
}

/// Дела, для которых нужен диск, а ждать их не надо никому.
#[derive(Default)]
pub(super) struct Chores {
    /// Просит окно: ему диска ждать нельзя, и делает их другой поток. У службы и у чужой просьбы поток свой: они ждут, но не дольше срока.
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
        let home = self.clone();
        if !self.chores().are_aside.load(Ordering::Acquire) {
            within(&|| PLACE_ANSWERS_WITHIN, move || work(&home));
            return;
        }
        *whole(&self.chores().unfinished) += 1;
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
                let work = place.lineage.up_to(Moment {
                    work: reached.work,
                    choices: place.choices_in_file,
                });
                Confirmed::in_file(reached.turn, work, &own.file)
            })
        };
        if let Some(confirmed) = confirmed {
            self.tidy(&confirmed);
        }
    }

    /// То же, а лежит она в копии `kept`, которая проживёт столько: из своих остаётся одна эта.
    pub fn is_safe_in_copy(&self, turn: ProjectTurn, kept: &KeptCopy, lives: Lifetime) {
        self.tidy(&Confirmed::in_copy(turn, kept, lives));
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
        // Убирает уже другой — не ждут: лишняя копия уйдёт со следующей записью. А убирать вдвоём нельзя: каждый успел бы увидеть чужую новую копию на
        // месте и убрать её.
        let Ok(_alone) = self.0.tidying.try_lock() else {
            return;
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
        #[cfg(test)]
        spare
            .iter()
            .for_each(|(copy, _)| places.comes_to_tidy(copy.path()));
        let gone = spare
            .into_iter()
            .filter(|(copy, _)| self.remove(copy, confirmed));
        gone.map(|(copy, _)| copy.clone()).collect()
    }

    /// Очередь у файла одна и у того, кто его пишет, и у того, кто убирает. Что он — всё ещё копия, а не дом проекта, смотрят, уже заняв её: начали писать в него проект
    /// раньше — это видно, начнут позже — подождут, пока его уберут, и заведут заново.
    fn remove(&self, copy: &KeptCopy, confirmed: &Confirmed) -> bool {
        let Some(_turn) = self.0.queue.try_take(copy.file().real()) else {
            return false;
        };
        let is_free = whole(&self.0.place).is_free_of(copy);
        is_free && self.take_away(copy, confirmed)
    }

    /// Всё, что есть в этой копии, лежит и в другом месте: её убирают. Папку закрыли — копию из неё не убрать, и запоминают, что спрашивать о ней незачем: иначе человек отказался
    /// бы от новой работы, а ему предложили бы старую. Вышел срок — её уберёт один из следующих запусков.
    /// `false` — помнить о ней ещё надо.
    pub(super) fn take_away(&self, copy: &KeptCopy, confirmed: &Confirmed) -> bool {
        let places = self.safe_places();
        let is_spare = || confirmed.still_replaces(copy, &places);
        match copy.remove(&is_spare) {
            TakenAway::Gone => true,
            TakenAway::StillNeeded => false,
            TakenAway::NotYet => {
                // «Не спрашивать» прячет копию не хуже уборки, и основания нужны те же.
                if !places.is_answered(copy.work()) && is_spare() {
                    places.remembers(copy.work(), Decided::Settled);
                }
                false
            }
        }
    }

    /// Работа легла в свой файл. Копии прошлых запусков, от которых она пошла, больше не нужны ни одна, в какой бы папке они ни лежали: и те, что убрать не успели, потому что
    /// программу убили. Чужое на их месте, изменённое и открытое в другом окне остаётся.
    pub(super) fn clear_line(&self, confirmed: &Confirmed) {
        let places = self.safe_places();
        // Файл в памяти копий не заменит, и случай прибрать этим не тратят.
        if confirmed.lifetime(&places) != Lifetime::Lasting {
            return;
        }
        {
            let mut place = whole(&self.0.place);
            // Проект уже сменили, а файл его записан: второго случая прибрать за ним не будет.
            if place.turn == confirmed.turn && !place.has_line_to_clear() {
                return;
            }
        }
        let (confirmed, known) = (confirmed.clone(), places.clone());
        // Место отвечает когда угодно, и файл сверяют у каждой копии заново.
        let is_spare = move |work: &WorkMarks| confirmed.still_holds(work, &known);
        places.clears(&self.places_visited(), PLACE_ANSWERS_WITHIN, is_spare);
    }

    /// Проект сменили. Его файл отпускают сразу, даже если его ещё допишут: ждать его могут уже сейчас. Копии остаются лежать.
    ///
    /// Легла работа в сторону — о ней человеку ещё скажут при следующем запуске, а из своих остаётся она одна. Не легла — человек от неё отказался: от всей, вместе со старшими
    /// копиями.
    pub(super) fn leave(&self, former: &Place, aside: Option<&PutAside>) {
        if let Some(own) = &former.own {
            own.file.let_go();
        }
        match aside {
            Some(aside) => {
                let turn = aside.work().turn;
                let confirmed = Confirmed::in_copy(turn, aside.copy(), Lifetime::Lasting);
                self.remove_spare(&former.copies, &confirmed);
                aside.copy().let_go();
                former.copies.iter().for_each(KeptCopy::let_go);
            }
            None => self.leave_copies(&former.copies, &former.lineage.whole()),
        }
    }

    /// Человек расстаётся с проектом, не записав его. Копии с его работой остаются лежать, пока не выйдет их срок.
    pub fn part_with_copies(&self) {
        let (copies, work) = {
            let mut place = whole(&self.0.place);
            place.is_parted_with = true;
            (std::mem::take(&mut place.copies), place.lineage.whole())
        };
        self.chore(move |home| home.leave_copies(&copies, &work));
    }

    /// Запоминают ответ раньше, чем отпускают копии: соседнее окно, которое откроют в этот миг, о них уже не спросит.
    fn leave_copies(&self, copies: &[KeptCopy], work: &WorkMarks) {
        if copies.is_empty() {
            return;
        }
        self.safe_places().remembers(work, Decided::Settled);
        copies.iter().for_each(KeptCopy::let_go);
    }

    /// Человек о найденной копии знает: ему её показали.
    pub fn is_told_about(&self, found: &Offered) {
        self.safe_places().remembers(&found.work, Decided::Shown);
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
