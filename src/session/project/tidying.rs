//! Уборка за проектом: лишние копии его работы и файлы, из которых он ушёл.
//!
//! Решает, лишняя ли копия, не уборка, а доказательство ([`proof`](super::proof)): вся её работа лежит в файле или в другой копии, и место это проживёт не меньше. Отказ сохранять решает тоже,
//! но это слово человека, и говорится оно отдельно ([`Left::Declined`]). Сменить проект, закрыть окно, «сохранять нечего», занятость — не основание, а переписывать копию нельзя никому: новая
//! работа ложится рядом.
//!
//! Что в каком месте есть, решают отметки самой работы: убирает копию только та запись, в которую вошло всё до её места. Запись, начатая раньше, новой копии не касается, даже если дописали её
//! позже.
//!
//! Копии при этом не копятся: легла и сверена новая — прежняя своя уходит. А спасённую, с которой проект открыли, вторая копия не заменяет: убирает
//! её только запись в файл проекта. Открывали её запуск за запуском и каждый раз не сохраняли — первая же запись в файл убирает все такие копии, в какой бы папке они ни лежали.
//!
//! Основания проверяет тот, кто убирает, и последним: копия уже заперта и прочитана, ждать больше нечего. Проверили раньше — пока ждали, файл с той же работой могли и
//! подменить.
//!
//! Диск при этом бывает и зависшим. Поэтому окно само не убирает ничего: оно просит ([`ProjectHome::chore`]), а делает это другой поток.
use super::{
    KeptCopy, Left, Lifetime, Offered, Reached,
    aside::AfterParting,
    copies::TakenAway,
    home::{Place, ProjectHome, whole},
    in_time::within,
    proof::Claim,
};
use crate::{
    project_file::{OwnFile, WorkMarks},
    terminal::say,
};
use kernel::{Moment, ProjectTurn, WorkVersion};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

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
            within(&|| self.places_answer_within(), move || work(&home));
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
        let claim = {
            let place = whole(&self.0.place);
            let is_it = place.turn == reached.turn;
            is_it.then(|| place.in_own_file(reached.work)).flatten()
        };
        if let Some(claim) = claim {
            self.tidy(&claim);
        }
    }

    /// То же, а лежит она в копии `kept`: из своих остаётся одна эта.
    pub fn is_safe_in_copy(&self, turn: ProjectTurn, kept: &KeptCopy) {
        self.tidy(&Claim::in_copy(turn, kept));
    }

    /// Убирает копии открытого проекта, всё из которых есть и в названном месте. Копии другого не трогают: пока один берегли, открыть
    /// могли и другой, и сбережённое — не о нём.
    pub(super) fn tidy(&self, claim: &Claim) {
        self.voices_are_saved_in(claim);
        let copies = {
            let place = whole(&self.0.place);
            if place.turn != claim.turn() {
                return;
            }
            place.copies.clone()
        };
        // Убирает уже другой — не ждут: лишняя копия уйдёт со следующей записью. А убирать вдвоём нельзя: каждый успел бы увидеть чужую новую копию на
        // месте и убрать её.
        let Ok(_alone) = self.0.tidying.try_lock() else {
            return;
        };
        let gone = self.remove_spare(&copies, claim);
        // Диска к этому мигу уже не касаются.
        let mut place = whole(&self.0.place);
        if place.turn == claim.turn() {
            let is_needed = |copy: &KeptCopy| !gone.iter().any(|gone| gone.is_same(copy));
            place.copies.retain(is_needed);
        }
    }

    /// Убирает лишние и отдаёт те, о которых помнить больше незачем. Диск не отдал — помнить надо: уберут со следующей записью.
    fn remove_spare(&self, copies: &[KeptCopy], claim: &Claim) -> Vec<KeptCopy> {
        let spare = copies.iter().filter(|copy| claim.may_replace(copy));
        let spare: Vec<_> = spare.collect();
        #[cfg(test)]
        for copy in &spare {
            self.safe_places().comes_to_tidy(copy.path());
        }
        let gone = spare.into_iter().filter(|copy| self.remove(copy, claim));
        gone.cloned().collect()
    }

    /// Очередь у файла одна и у того, кто его пишет, и у того, кто убирает. Что он — всё ещё копия, а не дом проекта, смотрят, уже заняв её: начали писать в него проект
    /// раньше — это видно, начнут позже — подождут, пока его уберут, и заведут заново.
    fn remove(&self, copy: &KeptCopy, claim: &Claim) -> bool {
        let Some(_turn) = self.0.queue.try_take(copy.file().real()) else {
            return false;
        };
        let is_free = whole(&self.0.place).is_free_of(copy);
        is_free && self.take_away(copy, claim)
    }

    /// Убирает копию, если доказано, что вся её работа лежит в названном месте. Папку закрыли, и не убрать — копия остаётся, и записок об этом не пишут: следующий запуск заглянет в то же место сам, и
    /// пока работа там, о копии промолчит. `false` — помнить о ней ещё надо.
    pub(super) fn take_away(&self, copy: &KeptCopy, claim: &Claim) -> bool {
        let places = self.safe_places();
        match copy.remove(&|| claim.replaces(copy, &places)) {
            TakenAway::Gone => true,
            TakenAway::StillNeeded | TakenAway::NotYet => false,
        }
    }

    /// Работа легла в свой файл. Копии прошлых запусков, от которых она пошла, больше не нужны ни одна, в какой бы папке они ни лежали: и те, что убрать не успели, потому что
    /// программу убили. Чужое на их месте, изменённое и открытое в другом окне остаётся.
    ///
    /// Прибирают один раз, после первой записи. И ещё раз после каждой записи в новое место: о нём оставляли записку, и без копий она никому не нужна.
    pub(super) fn clear_line(&self, claim: &Claim, file: &OwnFile, landed: Landed) {
        let places = self.safe_places();
        // Файл в памяти копий не заменит, и случай прибрать этим не тратят.
        if places.lifetime_of(file.real()) != Lifetime::Lasting {
            return;
        }
        {
            let mut place = whole(&self.0.place);
            // Проект уже сменили, а файл его записан: второго случая прибрать за ним не будет.
            let has_line = place.turn != claim.turn() || place.has_line_to_clear();
            if !has_line && landed == Landed::AtHome {
                return;
            }
        }
        let (claim, known) = (claim.clone(), places.clone());
        // Место отвечает когда угодно, и файл сверяют у каждой копии заново.
        let is_spare = move |work: &WorkMarks| claim.holds(work, &known);
        let patience = places.answer_within();
        places.clears(&self.places_visited(), patience, is_spare);
    }

    /// С проектом расстались: открыли другой или закрывают окно. Файл отпускают сразу, даже если его ещё допишут: ждать его могут уже сейчас.
    ///
    /// Копии при этом лежат, где лежали. Отказались от работы — больше о них не спросят, и соседнее окно, которое откроют в этот миг, тоже. Отложили её или записали — уходят те, что после этого
    /// доказанно лишние, а об остальных спросит следующий запуск.
    ///
    /// Отложенную копию здесь сверяют ещё раз: только после этого о ней и рассказывают.
    pub(super) fn parts_with(&self, former: &Former, left: Left, then: AfterParting) {
        if let Some(own) = &former.own {
            own.let_go();
        }
        match left {
            Left::Aside(aside) => match self.still_keeps(aside) {
                Ok(aside) => {
                    let claim = Claim::in_copy(former.turn, aside.copy());
                    self.remove_spare(&former.copies, &claim);
                    aside.copy().let_go();
                    then.tells(&Ok(aside.copy().path().to_owned()));
                }
                Err(why) => then.tells(&Err(why)),
            },
            Left::Declined if former.copies.is_empty() => {}
            Left::Declined => self.safe_places().are_declined(&former.line),
            Left::Kept => {
                if let Some(claim) = &former.in_file {
                    self.remove_spare(&former.copies, claim);
                    self.settles_voices(claim, &former.voices);
                }
            }
        }
        former.copies.iter().for_each(KeptCopy::let_go);
    }

    /// Человек закрывает окно. Проект при этом остаётся на месте, но копий у него больше нет: о тех, что лягут с опозданием, судят уже как о чужих.
    pub fn is_closed(&self, in_file: Option<WorkVersion>, left: Left) {
        let former = {
            let mut place = whole(&self.0.place);
            place.is_parted_with = true;
            let in_file = in_file.and_then(|work| place.in_own_file(work));
            let copies = std::mem::take(&mut place.copies);
            Former {
                // Запись, которую начали перед закрытием, ещё может идти: файл отпустят в самом конце.
                own: None,
                ..place.parted(copies, in_file)
            }
        };
        self.remembers_refusal(former.turn, &left);
        self.chore(move |home| home.parts_with(&former, left, AfterParting::nobody()));
    }

    /// Отказ помнят до конца программы: копия прежнего проекта может лечь и через час, и решение о ней уже есть.
    pub(super) fn remembers_refusal(&self, turn: ProjectTurn, left: &Left) {
        if matches!(left, Left::Declined) {
            whole(&self.0.declined).insert(turn);
        }
    }

    /// Человек о найденной копии знает: ему её показали.
    pub fn is_told_about(&self, found: &Offered) {
        self.safe_places().are_shown(&found.work);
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

/// Куда легла запись.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Landed {
    /// Туда, где проект и жил.
    AtHome,
    /// В файл, который ему только что назвали.
    InNewPlace,
}

/// Проект, с которым расстались: всё, что о нём ещё надо доделать.
pub(super) struct Former {
    pub turn: ProjectTurn,
    pub own: Option<Arc<OwnFile>>,
    pub copies: Vec<KeptCopy>,
    /// Вся работа этого открытия и всё, от чего она пошла.
    pub line: WorkMarks,
    /// Его файл, если к этому мигу вся работа лежала в нём.
    pub in_file: Option<Claim>,
    /// Его записи голоса: о них ещё помнит следующий запуск.
    pub voices: BTreeSet<PathBuf>,
}

impl Place {
    /// «Вся работа до этого места лежит в своём файле». `None` — файла у проекта нет.
    pub(super) fn in_own_file(&self, work: WorkVersion) -> Option<Claim> {
        let own = self.own.as_ref()?;
        let work = self.lineage.up_to(Moment {
            work,
            choices: self.choices_in_file,
        });
        Some(Claim::in_file(self.turn, work, &own.file))
    }

    pub(super) fn parted(&self, copies: Vec<KeptCopy>, in_file: Option<Claim>) -> Former {
        Former {
            turn: self.turn,
            own: self.own.as_ref().map(|own| own.file.clone()),
            copies,
            line: self.lineage.whole(),
            in_file,
            voices: self.all_voices(),
        }
    }

    /// Ничей ли это больше файл: ни дом проекта, ни место, куда его прямо сейчас пишут, ни копия, которую открыли заново.
    fn is_free_of(&self, copy: &KeptCopy) -> bool {
        let real = copy.file().real();
        let own = self.own.as_ref().map(|own| own.file.real());
        let mut homes = [own, self.claimed.as_deref()].into_iter().flatten();
        let is_other_there = |known: &KeptCopy| !known.is_same(copy) && known.file().real() == real;
        !homes.any(|home: &Path| home == real) && !self.copies.iter().any(is_other_there)
    }
}
