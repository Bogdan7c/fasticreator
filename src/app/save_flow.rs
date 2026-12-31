//! Сохранение и открытие проекта: путь файла, фоновая запись, autosave и предупреждение о правках.
//!
//! Здесь живёт весь путь работы с файлом проекта, но не сам документ: документ принадлежит
//! `WindowController`, а этот модуль просит у него снимок и возвращает результат записи.
//!
//! Правила, которые держит этот модуль:
//! - путь проекта знает только он; панели о файлах ничего не решают;
//! - запись идёт в потоке писаря ([`Scribe`]): он же считает срок автосохранения, и кадров окна для этого не нужно;
//! - документ заменяется целиком: сначала файл читается и проверяется, и только потом
//!   приложение получает новый документ;
//! - New, Open и закрытие окна при несохранённых правках сначала спрашивают пользователя.

/// Исходники, файлов которых нет на месте.
mod lost;
/// Счёт номеров, который дописывают молча.
mod numbers;
/// Место файла, общее с чужими программами.
mod others;
/// Когда о несохранённом спрашивают, а когда его просто записывают.
mod parting;
/// Что делать, когда в свой файл не записать.
mod stuck;

use lost::LostFiles;
use numbers::Purpose;
pub(super) use parting::Replacement;
use parting::Waiting;
use stuck::Stuck;
pub(super) use stuck::Urgency;

// Импортируем путь файла проекта.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

// Импортируем владельца документа и состояние сохранности.
use super::window_controller::WindowController;
use crate::editor::SaveState;
// Импортируем идентификатор источника: библиотека покажет недоступные файлы.
use crate::model::ids::MediaId;
// Импортируем документ проекта: новый проект и прочитанный файл приходят целиком.
use crate::model::project::Project;
// Импортируем настройки проекта для нового документа.
use crate::model::settings::ProjectSettings;
// Импортируем чтение файла и причину отказа чтения.
use crate::project_file::{NotStored, ProjectWriter};
// События этого потока и просьбы, которые он откладывает: их объясняет интерфейс.
use crate::saving::{Autosaving, PendingIntent, SaveEvent, UnsavedChoice};
use crate::session::project::{
    ChosenFile, Destination, Ended, NotBegun, ProjectHome, Scribe, StoreError, Told,
};
use kernel::{Host, NoEdits, Parting};

// Импортируем выбор файла проекта.
use super::file_dialogs::{FileAnswer, FileDialogs, FilePurpose};
use super::picker::{FilePicker, suggested_file_name};

// Поток работы с файлом проекта: путь, запись, чтение и вопросы пользователю.
/// Вопрос о несохранённых правках.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Question {
    /// Что сделают после ответа.
    intent: PendingIntent,
    /// Версия всей работы, при которой вопрос показали впервые. `None` — ещё не рисовали.
    asked_at: Option<u64>,
}

impl Question {
    const fn about(intent: PendingIntent) -> Self {
        Self {
            intent,
            asked_at: None,
        }
    }
}

pub struct SaveFlow {
    // Путь файла проекта, если он уже известен: каким окно видело его в последний раз. Хозяин места — `ProjectHome`, там его
    // меняют и чужие программы.
    location: Option<PathBuf>,
    /// Место, которое человек выбрал ещё не записанному проекту, каким окно видело его в последний раз. Хозяин у него тот же.
    chosen: Option<ChosenFile>,
    /// Место выбрали, пока шла другая запись: эта начнётся сразу после неё.
    late: Option<ChosenFile>,
    home: ProjectHome,
    /// Пишет файл и считает срок автосохранения.
    scribe: Scribe,
    /// Что писарь рассказал с прошлого кадра.
    told: Receiver<Told>,
    /// Системные диалоги: ответ приходит в одном из следующих кадров.
    dialogs: FileDialogs,
    /// Файлы, выбранные не для проекта: их ждёт приложение.
    picked: Option<FileAnswer>,
    // Вопрос о несохранённых правках, ожидающий ответа пользователя.
    question: Option<Question>,
    /// Вопрос о файле, в который не записать.
    stuck: Option<Stuck>,
    /// Файл с чужой версией, который откроют, когда своя ляжет копией в сторону.
    to_take: Option<PathBuf>,
    // Действие, которое ждёт окончания записи.
    after_write: Option<Waiting>,
    /// Проект, который откроют, когда несохранённое будет в безопасности. `None` — файл спросят у человека.
    to_open: Option<PathBuf>,
    // Разрешение закрыть окно: его забирает приложение.
    close_approved: bool,
    /// До какого места дошла работа, с которой человек согласился расстаться.
    parted_at: Option<Parting>,
    /// Человек отказался сохранять правки, но с проектом ещё не расстались. Появилась новая — вопрос о ней уже второй.
    has_refused_to_save: bool,
    // Источники открытого проекта, файлы которых недоступны.
    lost: LostFiles,
}

// Реализация потока работы с файлом проекта.
impl SaveFlow {
    /// `writer` пишет файл, `picker` спрашивает его у человека.
    pub fn new(
        host: &Host,
        home: &ProjectHome,
        writer: Box<dyn ProjectWriter>,
        picker: Box<dyn FilePicker>,
    ) -> std::io::Result<Self> {
        let (tell, told) = channel();
        // Окно закрылось — рассказывать некому.
        let tell = move |news| drop(tell.send(news));
        Ok(Self {
            location: None,
            chosen: None,
            late: None,
            home: home.clone(),
            scribe: Scribe::start(host.clone(), home.clone(), writer, tell)?,
            told,
            dialogs: FileDialogs::new(picker),
            picked: None,
            question: None,
            stuck: None,
            to_take: None,
            after_write: None,
            to_open: None,
            close_approved: false,
            parted_at: None,
            has_refused_to_save: false,
            lost: LostFiles::default(),
        })
    }

    // Отдаём путь файла проекта, если он известен.
    pub fn location(&self) -> Option<&Path> {
        // Путь нужен подсказке и подписи сохранения.
        let chosen = self.chosen.as_ref().map(ChosenFile::path);
        self.location.as_deref().or(chosen)
    }

    // Отдаём источники открытого проекта, файлы которых недоступны.
    //
    // Потребитель — библиотека: карточки этих источников показывают состояние `Offline`.
    // Проверка файловой системы живёт здесь, а не в панели, поэтому правило недоступности одно.
    pub fn unresolved_sources(&self) -> &[MediaId] {
        // Готовый список уходит панели через `LibraryInputs`.
        self.lost.shown()
    }

    /// На экране мог стать другой документ: ветка, правка, отмена. Файлов при этом не ищут.
    pub fn look_for_lost(&mut self, document: &Project) {
        self.lost.look(document);
    }

    /// По этому пути файл только что прочитали: он на месте.
    pub fn is_found(&mut self, path: &str) {
        self.lost.is_found(path);
    }

    /// Спрашивает файл. Ответ о материале, таблице цвета и видео отдаёт `take_picked`,
    /// файлы проекта поток записи разбирает сам.
    pub fn ask_for_file(&mut self, purpose: FilePurpose) {
        if self.dialogs.is_open() {
            return;
        }
        self.dialogs.ask(purpose);
        self.picked = self.dialogs.take_answer();
    }

    /// Файлы, выбранные для приложения.
    pub fn take_picked(&mut self) -> Option<FileAnswer> {
        self.picked.take()
    }

    pub fn dialog_open(&self) -> bool {
        self.dialogs.is_open()
    }

    /// Перестаёт ждать системный диалог: он завис или потерялся за окнами.
    pub fn give_up_on_dialog(&mut self) {
        self.dialogs.give_up();
    }

    /// Диалоги показывает настоящее окно: до его появления привязывать их не к чему.
    pub fn use_picker(&mut self, picker: Box<dyn FilePicker>) {
        self.dialogs = FileDialogs::new(picker);
    }

    // Вопрос о несохранённых правках, ожидающий ответа: его показывает окно.
    pub fn question(&self) -> Option<PendingIntent> {
        // Пока вопрос не снят, окно показывает подтверждение.
        self.question.map(|question| question.intent)
    }

    /// Вопрос, который сейчас нарисуют при версии работы `work`, и ушла ли она вперёд с тех пор, как его показали впервые.
    pub(super) fn ask_at(&mut self, work: u64) -> Option<(PendingIntent, bool)> {
        let question = self.question.as_mut()?;
        let asked_at = *question.asked_at.get_or_insert(work);
        Some((question.intent, asked_at != work))
    }

    // Включено ли автоматическое сохранение.
    pub fn autosave_enabled(&self) -> bool {
        // Пункт меню показывает текущее состояние.
        self.home.autosaving().is_on
    }

    /// Выбор человека: сохранять ли самому и как часто.
    pub fn save_itself(&self, wanted: Autosaving) {
        self.scribe.save_itself(wanted);
    }

    /// Больше ничего не пишет сам.
    pub fn stop_saving_itself(&self) {
        let wanted = self.home.autosaving();
        self.scribe.save_itself(Autosaving {
            is_on: false,
            ..wanted
        });
    }

    /// Срок автосохранения вышел: ждать настоящего проверкам некогда.
    #[cfg(test)]
    pub fn time_is_up(&self) {
        self.scribe.time_is_up();
    }

    /// Пишут ли сейчас что-нибудь и рассказано ли, чем это кончилось.
    pub fn is_writing(&self) -> bool {
        self.scribe.is_busy()
    }

    /// Нужен ли окну следующий кадр: просьба ждёт конца записи.
    pub fn is_waiting(&self) -> bool {
        self.after_write.is_some() || self.late.is_some() || self.is_writing()
    }

    /// Есть ли куда сохранять самому: у нового проекта файла ещё нет.
    pub fn has_file(&self) -> bool {
        self.location().is_some()
    }

    // Забираем разрешение закрыть окно.
    pub fn take_close_approval(&mut self) -> bool {
        // Разрешение выдаётся один раз: дальше его решает приложение.
        std::mem::take(&mut self.close_approved)
    }

    // Сохраняем проект: путь известен или его нужно выбрать.
    pub fn request_save(
        &mut self,
        // Имя проекта: из него собирается имя файла.
        project_name: &str,
        // Владелец документа.
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Запись уже идёт: второй раз писать тот же документ не нужно.
        if controller.save_in_progress() {
            events.push(SaveEvent::AlreadySaving);
            return;
        }
        // Документ совпадает с файлом: писать нечего.
        if controller.save_state() == SaveState::Saved && !controller.has_unkept_view() {
            // Человеку записывать нечего, а счёт номеров в файле мог и отстать.
            if self.has_file() && controller.has_unkept_numbers() {
                self.start_write(controller, events, Purpose::Counter);
            }
            events.push(SaveEvent::NothingToSave);
            return;
        }
        // Путь известен: пишем сразу.
        if self.has_file() {
            self.start_write(controller, events, Purpose::User);
            return;
        }
        // Путь неизвестен: спрашиваем имя файла.
        self.request_save_as(project_name, controller, events);
    }

    // Сохраняем проект под выбранным именем файла.
    pub fn request_save_as(
        &mut self,
        // Имя проекта: из него собирается имя файла.
        project_name: &str,
        // Владелец документа.
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Запись уже идёт: смена имени не начинается поверх неё.
        if controller.save_in_progress() {
            events.push(SaveEvent::AlreadySaving);
            return;
        }
        // Документ запишется, когда человек выберет файл.
        self.ask_where_to_save(project_name, controller, events);
    }

    /// Открывает проект, который человек выберет в диалоге.
    pub fn request_open(&mut self, controller: &mut WindowController, events: &mut Vec<SaveEvent>) {
        self.to_open = None;
        self.request(PendingIntent::OpenProject, controller, events);
    }

    /// Открывает уже выбранный проект: из списка недавних или из диалога, который успел ответить.
    pub fn request_open_file(
        &mut self,
        path: PathBuf,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        self.to_open = Some(path);
        self.request(PendingIntent::OpenProject, controller, events);
    }

    // Создаём новый проект.
    pub fn request_new(
        &mut self,
        // Владелец документа.
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        self.request(PendingIntent::NewProject, controller, events);
    }

    // Закрываем окно.
    pub fn request_close(
        &mut self,
        // Владелец документа.
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Повторный OS close не создаёт второй вопрос во время Save-before-close:
        // иначе Cancel второго вопроса оставил бы скрытое after_write=Close.
        let waiting = self.after_write.map(|waiting| waiting.intent);
        if waiting == Some(PendingIntent::CloseWindow) {
            return;
        }
        self.request(PendingIntent::CloseWindow, controller, events);
    }

    // Отвечаем на вопрос о несохранённых изменениях.
    pub fn answer_unsaved(
        &mut self,
        // Выбор пользователя.
        choice: UnsavedChoice,
        // Имя проекта: из него собирается имя файла при сохранении.
        project_name: &str,
        // Владелец документа.
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Ответ относится только к заданному вопросу.
        let Some(Question { intent, .. }) = self.question.take() else {
            return;
        };
        self.has_refused_to_save = choice == UnsavedChoice::Discard;
        // Разбираем выбор пользователя.
        match choice {
            // Отказ: действие отменяется, документ остаётся как был.
            UnsavedChoice::Cancel => {}
            // Потеря правок: сразу выполняем отложенное действие.
            UnsavedChoice::Discard => self.run_intent(intent, controller, events),
            // Сначала запись, потом действие.
            UnsavedChoice::Save => {
                // Запись уже идёт: дожидаемся её результата и продолжаем действие.
                if controller.save_in_progress() {
                    self.after_write = Some(Waiting::writing(intent));
                    return;
                }
                // Действие выполнится после успешной записи.
                self.after_write = Some(Waiting::writing(intent));
                // Путь неизвестен: сначала спрашиваем файл. Отказ вернёт этот вопрос.
                if !self.has_file() {
                    self.ask_where_to_save(project_name, controller, events);
                    return;
                }
                // Пишем документ; отказ начать запись возвращает вопрос.
                if !self.start_write(controller, events, Purpose::User) {
                    // Запись не началась: спрашиваем снова.
                    self.after_write = None;
                    self.question = Some(Question::about(intent));
                }
            }
        }
    }

    /// Разбирает, что случилось с файлом с прошлого кадра.
    pub fn pump(&mut self, controller: &mut WindowController, events: &mut Vec<SaveEvent>) {
        // Спрашивают раньше, чем читают: у свободного писаря рассказано уже всё.
        let is_writing = self.is_writing();
        while let Ok(told) = self.told.try_recv() {
            controller.look();
            self.chosen = self.home.chosen();
            match told {
                Told::Ended(ended) => self.follow_ended(ended, controller, events),
                Told::Stuck(trouble, reason) => self.is_stuck(trouble, reason),
                Told::PutAside { parting, copy } => {
                    self.follow_put_aside(parting, copy, controller, events);
                }
            }
        }
        if !is_writing {
            self.follow_home(controller, events);
            self.write_late(controller, events);
            self.follow_waiting(controller, events);
        }
        self.drop_settled_question(controller, events);
        self.follow_stuck(controller, events);
        self.follow_dialog(controller, events);
    }

    /// Запись кончилась, и ядро об этом уже знает.
    fn follow_ended(
        &mut self,
        ended: Ended,
        controller: &WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let Ended {
            path,
            reason,
            is_counter,
            stored,
        } = ended;
        let why = match stored {
            // О счёте номеров человек не просил и не слышит. А проект за это время могли сменить: его файл — уже не наш.
            Ok(()) if is_counter || controller.home().path().as_ref() != Some(&path) => return,
            Ok(()) => {
                self.location = Some(path.clone());
                events.push(SaveEvent::Saved { path, reason });
                return;
            }
            // Проекта, который писали, больше нет.
            Err(StoreError::Superseded) => return,
            Err(StoreError::NotStored(why)) => why,
        };
        if is_counter {
            eprintln!("Счёт номеров в {} не записан: {why:?}", path.display());
            return;
        }
        let trouble = why.trouble();
        match (trouble, why) {
            (Some(trouble), _) => self.is_stuck_at(path, trouble, reason),
            (None, NotStored::File(error)) => events.push(SaveEvent::WriteFailed { path, error }),
            (
                None,
                NotStored::Counter(_) | NotStored::OpenElsewhere | NotStored::LockUnreadable,
            ) => {}
        }
    }

    // Выполняем отложенное действие.
    fn run_intent(
        &mut self,
        // Действие, которое ждало ответа пользователя или записи.
        intent: PendingIntent,
        // Владелец документа нужен только запросу открытия.
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Соглашаются с тем, что видели, а не с тем, что вышло мгновение назад.
        self.parted_at = Some(controller.known_work());
        // Разбираем отложенное действие.
        match intent {
            // Новый проект создаётся сразу: терять больше нечего.
            PendingIntent::NewProject => self.create_new(controller, events),
            // Открытие продолжается выбором файла.
            PendingIntent::OpenProject => self.pick_and_open(controller, events),
            // Закрытие окна разрешается приложению.
            PendingIntent::CloseWindow => self.close_approved = true,
        }
    }

    /// Начинает запись туда, где проект живёт. `false` — не началась, и почему, сказано событием.
    fn start_write(
        &mut self,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
        purpose: Purpose,
    ) -> bool {
        self.follow_home(controller, events);
        if self.location.is_some() {
            return self.start_write_to(Destination::OwnFile, controller, events, purpose);
        }
        // Путь проекта обязан быть известен: иначе сначала спрашивают имя файла.
        let Some(chosen) = self.chosen.clone() else {
            // Записывать некуда: интерфейс сообщит об этом словами.
            events.push(SaveEvent::SaveUnavailable);
            return false;
        };
        self.start_write_to(chosen.destination(), controller, events, purpose)
    }

    /// Пишет документ сюда. Сорвавшийся Save As не уводит проект с прежнего места: файл станет своим после удачной записи.
    fn start_write_to(
        &mut self,
        to: Destination<'_>,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
        purpose: Purpose,
    ) -> bool {
        if self.after_write.is_some() {
            // Расставание продолжается: в эту запись попадёт всё, что чужие успели.
            controller.host().refuse_edits(NoEdits::Parting);
        }
        let begun = match (purpose.autosave_scope(), to) {
            (Some(scope), Destination::OwnFile) => controller.begin_autosave(scope),
            // Файла ещё нет, и счёту отставать не от чего.
            _ if purpose == Purpose::Counter => None,
            _ => match controller.begin_save(to) {
                Ok(saving) => Some(saving),
                Err(NotBegun::Busy) if purpose == Purpose::User => {
                    events.push(SaveEvent::AlreadySaving);
                    None
                }
                Err(NotBegun::Busy | NotBegun::NoFile | NotBegun::Replaced) => None,
            },
        };
        let is_begun = begun.is_some();
        if let Some(saving) = begun {
            self.scribe.write(saving, purpose.reason());
        }
        is_begun
    }

    /// Человек выбрал место. Идёт другая запись — эта начнётся сразу за ней: выбирать второй раз его не просят.
    fn write_to_chosen(
        &mut self,
        chosen: ChosenFile,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        controller.look();
        if controller.save_in_progress() {
            self.late = Some(chosen);
            return;
        }
        if self.location.is_none() {
            // Прежнего места у проекта нет, поэтому и повтор пойдёт сюда, без нового вопроса.
            self.home.choose(chosen.clone());
            self.chosen = Some(chosen.clone());
        }
        let to = chosen.destination();
        if !self.start_write_to(to, controller, events, Purpose::User) {
            self.return_to_question();
        }
    }

    fn write_late(&mut self, controller: &mut WindowController, events: &mut Vec<SaveEvent>) {
        if !controller.save_in_progress()
            && let Some(chosen) = self.late.take()
        {
            self.write_to_chosen(chosen, controller, events);
        }
    }

    /// Спрашивает, куда записать проект. Диалог открывается рядом с нынешним файлом.
    fn ask_where_to_save(
        &mut self,
        project_name: &str,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let name = suggested_file_name(project_name);
        // Спасённой работе предлагают то самое место, где она жила.
        let known = self.home.lives_at();
        let suggested = match known.as_deref().and_then(Path::parent) {
            Some(folder) => folder.join(name),
            None => PathBuf::from(name),
        };
        self.dialogs.ask(FilePurpose::SaveProject { suggested });
        self.follow_dialog(controller, events);
    }

    /// Разбирает ответ диалога, если он уже есть.
    fn follow_dialog(&mut self, controller: &mut WindowController, events: &mut Vec<SaveEvent>) {
        let Some(answer) = self.dialogs.take_answer() else {
            return;
        };
        if let Some(chosen) = answer.place {
            return self.write_to_chosen(chosen, controller, events);
        }
        let file = answer.files.first().cloned();
        if answer.purpose == FilePurpose::OpenProject && file.is_some() {
            controller.host().refuse_edits(NoEdits::Parting);
        }
        match (&answer.purpose, file) {
            (FilePurpose::OpenProject, Some(path)) if self.has_new_work(controller) => {
                self.request_open_file(path, controller, events);
            }
            (FilePurpose::OpenProject, Some(path)) => self.open_file(path, controller, events),
            (FilePurpose::OpenProject, None) => self.has_refused_to_save = false,
            // Отказ выбрать файл не равен согласию потерять правки.
            (FilePurpose::SaveProject { .. }, _) => self.return_to_question(),
            _ => self.picked = Some(answer),
        }
    }

    /// Действие ждало записи, а она не состоялась: вопрос о правках возвращается.
    fn return_to_question(&mut self) {
        if let Some(waiting) = self.after_write.take() {
            self.question = Some(Question::about(waiting.intent));
        }
    }

    fn pick_and_open(&mut self, controller: &mut WindowController, events: &mut Vec<SaveEvent>) {
        if let Some(path) = self.to_open.take() {
            self.open_file(path, controller, events);
            return;
        }
        // Файл человек выбирает сколько угодно.
        controller.host().accept_edits(NoEdits::Parting);
        self.dialogs.ask(FilePurpose::OpenProject);
        self.follow_dialog(controller, events);
    }

    /// Читает проект по известному пути: из диалога или из командной строки.
    pub fn open_file(
        &mut self,
        path: PathBuf,
        controller: &WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        // Читаем и проверяем файл целиком: документ меняется только при полном успехе.
        match self.home.read(path.clone()) {
            Ok(file) => events.push(self.opened(file, self.agreed(controller))),
            // Файл не прочитался: документ приложения остаётся прежним.
            Err(error) => {
                self.has_refused_to_save = false;
                events.push(SaveEvent::OpenFailed { path, error });
            }
        }
    }

    // Создаём новый пустой проект.
    fn create_new(
        &mut self,
        controller: &WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Собираем документ с настройками по умолчанию: дорожек и клипов в нём нет.
        let document = Project::new(ProjectSettings::default());
        events.push(SaveEvent::ProjectCreated {
            document: Box::new(document),
            parting: self.agreed(controller),
        });
    }
}
