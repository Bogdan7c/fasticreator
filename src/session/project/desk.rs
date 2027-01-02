//! Стол, за которым ведут файл открытого проекта: сохранить, сохранить как, открыть, начать новый, закрыть.
//!
//! Решает стол, а не окно: есть ли что писать и куда, пора ли спросить о несохранённом, чего подождать и что делать с файлом, который изменили
//! снаружи. Окно показывает его вопросы и передаёт ответы ([`Person`]). О несохранённом судит [`judge`] — тот же, кто отвечает чужой программе.
//!
//! Правила, которые здесь держат:
//! - спрашивают, только когда без ответа работа пропала бы;
//! - пишет файл писарь ([`Scribe`]), и он же считает срок автосохранения: кадров окна для этого не нужно;
//! - проект меняется целиком: файл прочитан и проверен раньше, чем закрыт прежний;
//! - расстаются ровно с той работой, с которой человек согласился: вышла ещё одна правка — о ней спросят снова.
mod checking;
mod judge;
mod opening;
mod parting;
mod person;
mod told;
mod trouble;
mod writing;

use checking::Checking;
pub use judge::Unsaved;
pub(super) use judge::{InFile, Verdict, judge};
pub use opening::Opening;
pub use person::{Choice, Person};
pub use told::{FileChoice, PendingIntent, SaveEvent, UnsavedChoice};
pub use trouble::Urgency;

use super::{
    ChosenFile, Leaving, Left, Next, NotKept, ProjectHome, Scribe, Told, Wanted,
    has_nothing_to_lose,
};
use crate::{
    engine::answering::Answering,
    model::{project::Project, settings::ProjectSettings},
    project_file::ProjectWriter,
    saving::{Autosaving, SafetyCopies},
};
use kernel::{Host, NoEdits, Parting, reasons};
use media_engine::playback::Wake;
use opening::Reader;
pub use parting::Replacement;
use parting::{Question, Waiting};
use protocol::Refusal;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError, channel},
    },
};
use trouble::Stuck;

pub struct ProjectDesk {
    host: Host,
    home: ProjectHome,
    /// Путь файла, каким окно видело его в последний раз. Хозяин места — [`ProjectHome`], и меняют его там и чужие программы.
    location: Option<PathBuf>,
    /// Место, которое человек выбрал ещё не записанному проекту, каким окно видело его в последний раз. Хозяин у него тот же.
    chosen: Option<ChosenFile>,
    /// Пишет файл и считает срок автосохранения.
    scribe: Scribe,
    /// Что писарь рассказал с прошлого кадра.
    told: Receiver<Told>,
    /// Зовёт окно: есть что сказать.
    wake: Wake,
    /// Писаря больше нет: рассказывать о записи некому, и начинать новую нельзя.
    has_no_scribe: bool,
    /// Вопрос о несохранённых правках.
    question: Option<Question>,
    /// Вопрос о файле, в который не записать.
    stuck: Option<Stuck>,
    /// Файл с чужой версией, который откроют, когда своя ляжет копией в сторону.
    to_take: Option<PathBuf>,
    /// Что сделают, когда узнают, лежит ли работа в своём файле.
    checking: Option<Checking>,
    /// Действие, которое ждёт конца записи.
    after_write: Option<Waiting>,
    /// Проект, который откроют, когда несохранённое будет в безопасности. `None` — файл спросят у человека.
    to_open: Option<Wanted>,
    /// Читает проект, который открывают.
    reader: Reader,
    /// Разрешение закрыть окно: его забирает приложение.
    close_approved: bool,
    /// До какого места дошла работа, с которой человек согласился расстаться.
    parted_at: Option<Parting>,
    /// Закрыть окно согласились, не отказываясь от работы: копии её лежат, и о них спросит следующий запуск.
    leaves_its_copies: bool,
    /// Отложенная копия прежнего проекта: его уже сменили, и её сверяют в последний раз.
    parted_copy: Option<Receiver<Result<PathBuf, NotKept>>>,
    /// Диск под файлом проекта в прошлый раз не ответил. Ждать его снова без просьбы человека не станут.
    is_disk_silent: bool,
    /// Человек отказался сохранять правки, но с проектом ещё не расстались. Появилась новая — вопрос о ней уже второй.
    has_refused_to_save: bool,
}

impl ProjectDesk {
    /// `writer` пишет файл по просьбе человека и по сроку. `wake` зовут из чужих потоков, когда делу пора дальше: неподвижное окно само не посмотрит.
    pub fn new(
        host: &Host,
        home: &ProjectHome,
        writer: Arc<dyn ProjectWriter>,
        wake: Wake,
    ) -> std::io::Result<Self> {
        let (tell, told) = channel();
        let telling = Answering::new(tell, wake.clone());
        let tell = move |news| telling.answer(news);
        Ok(Self {
            scribe: Scribe::start(host.clone(), home.clone(), writer, tell)?,
            wake: wake.clone(),
            host: host.clone(),
            home: home.clone(),
            location: None,
            chosen: None,
            told,
            has_no_scribe: false,
            question: None,
            stuck: None,
            to_take: None,
            checking: None,
            after_write: None,
            to_open: None,
            reader: Reader::waking(wake),
            close_approved: false,
            parted_at: None,
            leaves_its_copies: false,
            parted_copy: None,
            is_disk_silent: false,
            has_refused_to_save: false,
        })
    }

    /// Где проект лежит или куда его собрались записать.
    pub fn location(&self) -> Option<&Path> {
        let chosen = self.chosen.as_ref().map(ChosenFile::path);
        self.location.as_deref().or(chosen)
    }

    /// Есть ли куда сохранять самому: у нового проекта файла ещё нет.
    pub fn has_file(&self) -> bool {
        self.location().is_some()
    }

    pub fn autosave_enabled(&self) -> bool {
        self.home.autosaving().is_on
    }

    /// Выбор человека: сохранять ли самому и как часто.
    pub fn save_itself(&self, wanted: Autosaving) {
        self.scribe.save_itself(wanted);
    }

    /// Выбор человека: класть ли страховочные копии работы, которой нет в файле, и как часто.
    pub fn keep_copies(&self, wanted: SafetyCopies) {
        self.scribe.keep_copies(wanted);
    }

    /// Больше ничего не пишет сам.
    pub fn stop_saving_itself(&self) {
        let wanted = self.home.autosaving();
        self.scribe.save_itself(Autosaving {
            is_on: false,
            ..wanted
        });
        self.scribe.keep_copies(SafetyCopies::OFF);
    }

    /// Вышел срок страховочной копии.
    #[cfg(test)]
    pub fn copy_is_due(&self) {
        self.scribe.copy_is_due();
    }

    /// Писаря не стало, хотя его об этом не просили.
    #[cfg(test)]
    pub fn scribe_vanishes(&self) {
        self.scribe.vanishes();
    }

    /// Срок автосохранения вышел: ждать настоящего проверкам некогда.
    #[cfg(test)]
    pub fn time_is_up(&self) {
        self.scribe.time_is_up();
    }

    /// Пишут ли сейчас что-нибудь и рассказано ли, чем это кончилось.
    pub fn is_writing(&self) -> bool {
        !self.has_no_scribe && self.scribe.is_busy()
    }

    /// Смотрят ли ещё в файл, прежде чем ответить человеку.
    #[cfg(test)]
    pub const fn is_checking(&self) -> bool {
        self.checking.is_some()
    }

    /// Дело ещё не кончено, а ждёт оно не человека.
    #[cfg(test)]
    pub fn is_waiting(&self) -> bool {
        self.after_write.is_some()
            || self.checking.is_some()
            || self.is_writing()
            || self.reader.is_reading()
            || self.parted_copy.is_some()
    }

    /// Открывает проект, который человек выберет в диалоге.
    pub fn open(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        self.to_open = None;
        self.request(PendingIntent::OpenProject, person, events);
    }

    /// Открывает уже выбранный проект: из списка недавних, оставшуюся копию или файл из диалога, который успел ответить.
    pub fn open_file(
        &mut self,
        wanted: Wanted,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        self.to_open = Some(wanted);
        self.request(PendingIntent::OpenProject, person, events);
    }

    pub fn start_new(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        self.request(PendingIntent::NewProject, person, events);
    }

    pub fn close(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        // Просьба повторилась, пока пишут перед закрытием: второй вопрос оставил бы после отказа скрытое дело.
        let waiting = self.after_write.map(|waiting| waiting.intent);
        if [waiting, self.checked_to_leave()].contains(&Some(PendingIntent::CloseWindow)) {
            return;
        }
        self.request(PendingIntent::CloseWindow, person, events);
    }

    /// Просили ли закрыть окно: ждут записи, ответа человека или того, кто заберёт разрешение.
    pub fn is_closing(&self) -> bool {
        let asked = self.question.map(|own| own.intent);
        let waiting = self.after_write.map(|own| own.intent);
        let stuck = self.stuck.as_ref().and_then(|own| own.intent);
        let checked = self.checked_to_leave();
        self.close_approved
            || [asked, waiting, stuck, checked].contains(&Some(PendingIntent::CloseWindow))
    }

    /// Разрешено ли уже закрыть окно, а разрешение ещё не забрали.
    pub fn is_close_approved(&self) -> bool {
        self.close_approved
    }

    /// Разрешение закрыть окно. Выдаётся один раз.
    pub fn take_close_approval(&mut self) -> bool {
        std::mem::take(&mut self.close_approved)
    }

    /// Что стало с работой, с которой окно закрывают.
    pub fn left(&self) -> Left {
        let parting = self.parted_at;
        let parting = parting.filter(|_| !self.leaves_its_copies);
        parting.map_or(Left::Kept, |parting| Leaving::from(parting).left)
    }

    /// Двигает начатые дела. Зовут каждый кадр.
    pub fn pump(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        // Спрашивают раньше, чем читают: у свободного писаря рассказано уже всё.
        let is_writing = self.is_writing();
        loop {
            let told = match self.told.try_recv() {
                Ok(told) => told,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.lose_the_scribe(events);
                    break;
                }
            };
            person.look();
            self.chosen = self.home.chosen();
            match told {
                Told::Ended(ended) => self.follow_ended(ended, events),
                Told::Stuck(spot, trouble, reason) => self.is_stuck(spot, trouble, reason),
                Told::PutAside(aside) => self.follow_put_aside(aside, events),
                Told::NotSafe(why) => events.push(SaveEvent::NoSafetyCopy { why }),
                // Строка в шапке уйдёт сама: окно для этого и разбудили.
                Told::SafeAgain => {}
                Told::AllInFile(path) => events.push(SaveEvent::saved_for_person(path)),
                Told::NotNext(why) => self.has_not_begun(why, person, events),
                Told::DiskIsSilent(silent) => self.is_silent(silent, events),
                Told::FileChecked(there) => self.follow_checked(there, person, events),
                // Спросят его о том же, что и всегда, в начале следующего обхода: для этого и разбудили.
                Told::IsFree => {}
            }
        }
        if !is_writing {
            self.follow_home(events);
            self.follow_waiting(person, events);
        }
        self.drop_settled_question(person, events);
        self.follow_stuck(person, events);
        self.follow_choice(person, events);
        self.follow_reading(events);
        self.follow_parted_copy(events);
        if self.after_write.is_some() {
            // Замолчит диск — держать человека вечно он не вправе.
            self.scribe.is_waited_for();
        }
    }

    /// Чужая программа записала проект в другой файл: дальше он живёт там, и человеку об этом говорят.
    fn follow_home(&mut self, events: &mut Vec<SaveEvent>) {
        let path = self.home.path();
        if path == self.location {
            return;
        }
        self.location.clone_from(&path);
        events.extend(path.map(SaveEvent::saved_for_person));
    }

    /// Разбирает, какой файл человек выбрал, если он уже ответил.
    fn follow_choice(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        match person.take_choice() {
            None => {}
            Some(Choice::Place(chosen)) => self.write_to_chosen(chosen, person),
            // Отказ выбрать файл не равен согласию потерять правки.
            Some(Choice::NoPlace) => self.return_to_question(),
            Some(Choice::Project(path)) => {
                self.host.refuse_edits(NoEdits::Parting);
                let wanted = Wanted::from(path);
                if self.has_new_work() {
                    self.open_file(wanted, person, events);
                } else {
                    self.read(wanted, person, events);
                }
            }
            Some(Choice::NoProject) => self.has_refused_to_save = false,
        }
    }

    fn pick_and_open(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        if let Some(wanted) = self.to_open.take() {
            self.read(wanted, person, events);
            return;
        }
        // Файл человек выбирает сколько угодно.
        self.host.accept_edits(NoEdits::Parting);
        person.ask_what_to_open();
        self.follow_choice(person, events);
    }

    fn create_new(&self, person: &dyn Person, events: &mut Vec<SaveEvent>) {
        events.push(SaveEvent::ProjectCreated {
            document: Box::new(blank()),
            leaving: self.agreed(person).into(),
        });
    }

    /// Проект сменился: место нового известно, а всё, что относилось к прежнему, забыто.
    pub fn is_settled(&mut self) {
        self.location = self.home.path();
        self.reader.is_not_needed(&self.home);
        self.chosen = None;
        self.stuck = None;
        self.to_take = None;
        self.checking = None;
        self.parted_at = None;
        self.leaves_its_copies = false;
        self.is_disk_silent = false;
        self.has_refused_to_save = false;
    }

    /// Проект не сменился. В нём появилась работа, о которой человек не знал, — её берегут, как любую другую, а выбранный файл помнят: искать его в
    /// диалоге второй раз незачем. `false` — дело не в этом, и отказ надо показать.
    pub fn is_refused(
        &mut self,
        wanted: Replacement,
        refusal: &Refusal,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) -> bool {
        let was_not_asked = matches!(
            refusal.reason.as_deref(),
            Some(reasons::PROJECT_UNSAVED | reasons::PROJECT_REPLACED)
        );
        if was_not_asked {
            match wanted {
                Replacement::New => self.start_new(person, events),
                Replacement::File(wanted) => self.open_file(wanted, person, events),
            }
        }
        was_not_asked
    }
}

/// Проект, с которого начинают новый.
pub(super) fn blank() -> Project {
    Project::new(ProjectSettings::default())
}

/// Проект, на который пора сменить нынешний. Сменится ли он, решит ядро: пока его читали, могла выйти правка.
pub fn coming(next: Next, leaving: impl Into<Leaving>) -> SaveEvent {
    let leaving = leaving.into();
    match next {
        Next::File(file) => SaveEvent::ProjectOpened { file, leaving },
        Next::New(document) => SaveEvent::ProjectCreated { document, leaving },
    }
}
