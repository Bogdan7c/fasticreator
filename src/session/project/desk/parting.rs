//! Расставание с проектом: закрыть окно, открыть другой, начать новый. Спрашивают, только когда без ответа работа
//! пропала бы. Если проект и так сохраняется сам, вопрос был бы лишним.
use super::{
    super::Wanted, InFile, PendingIntent, Person, ProjectDesk, SaveEvent, Unsaved, UnsavedChoice,
    Verdict, has_nothing_to_lose, judge, writing::Purpose,
};
use crate::editor::SaveState;
use kernel::{NoEdits, Parting};

/// Вопрос о несохранённых правках.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Question {
    /// Что сделают после ответа.
    pub intent: PendingIntent,
    /// Версия всей работы, при которой вопрос показали впервые. `None` — ещё не показали.
    asked_at: Option<u64>,
}

impl Question {
    pub(super) const fn about(intent: PendingIntent) -> Self {
        Self {
            intent,
            asked_at: None,
        }
    }
}

/// Просьба, которая ждёт конца записи.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Waiting {
    pub intent: PendingIntent,
    pub leftover: Leftover,
}

/// Что делать с правками, которые не попали в эту запись.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Leftover {
    /// Записать и их: человек выбрал «Save».
    Write,
    /// Рассудить заново, как будто попросили только что. Ждали чужой записи или одного счёта номеров, и согласия записать документ в этом нет.
    JudgeAgain,
}

/// С чем согласился человек, когда расставался с проектом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Consents {
    /// Он прямо сказал «не сохранять».
    ToLoseIt,
    /// Ни с чем: вся работа уже в файле.
    NothingToLose,
}

/// Чем хотели заменить проект.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replacement {
    New,
    File(Wanted),
}

impl Waiting {
    pub(super) const fn writing(intent: PendingIntent) -> Self {
        Self {
            intent,
            leftover: Leftover::Write,
        }
    }

    pub(super) const fn judging(intent: PendingIntent) -> Self {
        Self {
            intent,
            leftover: Leftover::JudgeAgain,
        }
    }
}

impl ProjectDesk {
    /// О каком действии спрашивают. `None` — вопроса нет.
    pub fn question(&self) -> Option<PendingIntent> {
        self.question.map(|question| question.intent)
    }

    /// Вопрос, который сейчас покажут при версии работы `work`, и ушла ли она вперёд с тех пор, как его показали впервые.
    pub fn ask_at(&mut self, work: u64) -> Option<(PendingIntent, bool)> {
        let question = self.question.as_mut()?;
        let asked_at = *question.asked_at.get_or_insert(work);
        Some((question.intent, asked_at != work))
    }

    pub fn answer_unsaved(
        &mut self,
        choice: UnsavedChoice,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        // Ответ относится только к заданному вопросу.
        let Some(Question { intent, .. }) = self.question.take() else {
            return;
        };
        self.has_refused_to_save = choice == UnsavedChoice::Discard;
        match choice {
            UnsavedChoice::Cancel => {}
            UnsavedChoice::Discard => {
                self.carry_out((intent, Consents::ToLoseIt), person, events);
            }
            UnsavedChoice::Save => {
                // Человек просит сам: диск мог с тех пор и проснуться.
                self.is_disk_silent = false;
                self.after_write = Some(Waiting::writing(intent));
                // Запись уже идёт: дождутся её, а потом сделают то, о чём просили.
                if person.view().is_writing {
                    return;
                }
                // Отказ выбрать место вернёт этот вопрос.
                if !self.has_file() {
                    self.ask_where_to_save(person, events);
                    return;
                }
                if !self.start_write(person, events, Purpose::User) {
                    self.return_to_question();
                }
            }
        }
    }

    /// Пока человек расстаётся с проектом, чужие программы его не правят: каждая их правка требовала бы ещё одной записи, и до конца дело
    /// могло бы не дойти. Остался вопрос или выбор файла — их принимают снова: ответа можно ждать часами. Кроме второго вопроса
    /// подряд: сохранять человек уже отказался, а чужие правки возвращали бы этот вопрос без конца.
    ///
    /// Зовут, когда события файла применены: замена проекта, которая их ждала, уже случилась. `is_choosing` — открыт ли выбор файла.
    pub fn follow_clients(&self, is_choosing: bool) {
        let waits_for_disk = self.after_write.is_some() && !is_choosing
            || self.reader.is_reading()
            || self.checked_to_leave().is_some();
        let is_asked_again = self.question.is_some() && self.has_refused_to_save;
        if waits_for_disk || is_asked_again || self.close_approved {
            self.host.refuse_edits(NoEdits::Parting);
        } else {
            self.host.accept_edits(NoEdits::Parting);
        }
    }

    /// Расстаётся с проектом, а несохранённое сначала бережёт.
    pub(super) fn request(
        &mut self,
        intent: PendingIntent,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        // Человек уже хочет другого: то, что открывали до этого или собирались открыть, больше не нужно.
        self.to_take = None;
        self.checking = None;
        self.stop_opening(events);
        self.host.refuse_edits(NoEdits::Parting);
        // Чужая правка могла выйти после прошлого взгляда окна: решать по нему — значит потерять её молча.
        person.look();
        let allowed = self.allowed_without_asking();
        let in_file = InFile::from(person.save_state());
        match judge(in_file, person.view().work, allowed) {
            Verdict::NothingToLose | Verdict::Agreed => {
                self.check_before_leaving(intent, person, events);
            }
            // Спрашивать рано: возможно, терять уже нечего.
            Verdict::Wait => {
                self.after_write = Some(Waiting::judging(intent));
            }
            // Записывает само автосохранение, и согласие здесь — оно: выключат его, пока пишут, — о новом спросят.
            Verdict::SaveFirst if self.start_write(person, events, Purpose::Autosave) => {
                self.after_write = Some(Waiting::judging(intent));
            }
            // Отложить копией человек просит сам: для этого есть вопрос о файле.
            Verdict::SaveFirst | Verdict::SetAside | Verdict::Ask => {
                self.question = Some(Question::about(intent));
                self.follow_clients(person.is_choosing());
            }
        }
    }

    /// Что человек разрешил делать с несохранённым наперёд: включил автосохранение — записывать, если писать есть куда и можно.
    fn allowed_without_asking(&self) -> Unsaved {
        let keeps_itself = self.autosave_enabled()
            && self.has_file()
            && self.home.trouble().is_none()
            && !self.is_disk_silent;
        match keeps_itself {
            true => Unsaved::Save,
            false => Unsaved::Refuse,
        }
    }

    /// Делает то, что ждало ответа или записи: терять больше нечего или с этим согласились.
    pub(super) fn carry_out(
        &mut self,
        (intent, consents): (PendingIntent, Consents),
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        self.leaves_its_copies = false;
        self.parted_at = Some(match consents {
            // Соглашаются с тем, что видели, а не с тем, что вышло мгновение назад.
            Consents::ToLoseIt => person.known_work(),
            // Отказом сохранять это не считается: выйдет ещё одна правка — о ней спросят.
            Consents::NothingToLose => Parting::losing_nothing(person.view().project),
        });
        match intent {
            PendingIntent::NewProject => self.create_new(person, events),
            PendingIntent::OpenProject => self.pick_and_open(person, events),
            PendingIntent::CloseWindow => self.close_approved = true,
        }
    }

    /// Запись, которой ждала просьба, кончилась — чья бы она ни была: окна, самого автосохранения или чужой программы.
    pub(super) fn follow_waiting(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        let Some(waiting) = self.after_write else {
            return;
        };
        let is_writing = person.view().is_writing || person.view().is_counting;
        if is_writing && self.has_no_scribe {
            // Конца этой записи не дождётся уже никто.
            self.return_to_question();
            return;
        }
        if is_writing || person.is_choosing() {
            return;
        }
        // Чего нет в файле, кроме недотянутого рукой: его не записать, сколько ни пиши.
        let has_work = !has_nothing_to_lose(self.host.file_state());
        match person.save_state() {
            SaveState::Saving => {}
            SaveState::Saved | SaveState::NeverSaved => {
                self.after_write = None;
                self.request(waiting.intent, person, events);
            }
            SaveState::Dirty if waiting.leftover == Leftover::JudgeAgain => {
                self.after_write = None;
                self.request(waiting.intent, person, events);
            }
            // Документ успел измениться: без ещё одной записи пропали бы правки, сделанные во время этой.
            SaveState::Dirty if has_work => {
                if !self.start_write(person, events, Purpose::User) {
                    self.return_to_question();
                }
            }
            SaveState::Dirty | SaveState::SaveFailed => self.return_to_question(),
        }
    }

    /// Действие ждало записи, а она не состоялась: вопрос о правках возвращается.
    pub(super) fn return_to_question(&mut self) {
        if let Some(waiting) = self.after_write.take() {
            self.question = Some(Question::about(waiting.intent));
        }
    }

    /// Пока вопрос висел, проект записали: автосохранение или чужая программа. Спрашивать больше не о чем.
    pub(super) fn drop_settled_question(
        &mut self,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        if InFile::from(person.save_state()) != InFile::Whole {
            return;
        }
        if let Some(intent) = self.question.take().map(|question| question.intent) {
            self.request(intent, person, events);
        }
    }

    /// Закрывает окно, когда работа ляжет туда, куда сейчас укажет человек.
    pub fn close_after_saving_as(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        self.after_write = Some(Waiting::writing(PendingIntent::CloseWindow));
        self.ask_where_to_save(person, events);
    }

    /// Закрывает окно вместе с работой, которую сберечь негде. `known` — работа, о которой человек знает.
    pub const fn close_losing(&mut self, known: Parting) {
        self.parted_at = Some(known);
        self.leaves_its_copies = false;
        self.close_approved = true;
    }

    /// Закрывает окно, оставляя работу копиям: в свой файл ей не попасть, но и отказываться от неё человек не стал.
    pub const fn close_leaving_copies(&mut self, known: Parting) {
        self.parted_at = Some(known);
        self.leaves_its_copies = true;
        self.close_approved = true;
    }

    /// Появилась ли работа, о которой человек не знал, когда соглашался расстаться с проектом. Его самого держит вопрос или
    /// диалог, а чужая программа в это время правит.
    pub fn has_new_work(&self) -> bool {
        // Спрашивают ядро, а не последний взгляд окна: правка могла выйти мгновение назад.
        !has_nothing_to_lose(self.host.file_state())
            && self.parted_at != Some(self.host.parting_with_all())
    }

    /// С чем человек согласился расстаться: с той работой, о которой его спросили, но не со следующей правкой и не с другим проектом.
    pub(super) fn agreed(&self, person: &dyn Person) -> Parting {
        let shown = person.view().project;
        self.parted_at
            .unwrap_or_else(|| Parting::losing_nothing(shown))
    }
}
