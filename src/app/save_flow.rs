//! Сохранение и открытие проекта: путь файла, фоновая запись, autosave и предупреждение о правках.
//!
//! Здесь живёт весь путь работы с файлом проекта, но не сам документ: документ принадлежит
//! `EditorController`, а этот модуль просит у него снимок и возвращает результат записи.
//!
//! Правила, которые держит этот модуль:
//! - путь проекта знает только он; панели о файлах ничего не решают;
//! - запись идёт в фоне, а её результат применяется по метке записи, поэтому запоздалый ответ
//!   не отмечает сохранённым более свежий документ;
//! - документ заменяется целиком: сначала файл читается и проверяется, и только потом
//!   приложение получает новый документ;
//! - New, Open и закрытие окна при несохранённых правках сначала спрашивают пользователя.

// Импортируем путь файла проекта.
use std::path::{Path, PathBuf};
// Импортируем длительность интервала автоматического сохранения.
use std::time::Duration;

// Импортируем владельца документа и состояние сохранности.
use crate::editor::{EditorController, SaveState};
// Импортируем идентификатор источника: библиотека покажет недоступные файлы.
use crate::model::ids::MediaId;
// Импортируем документ проекта: новый проект и прочитанный файл приходят целиком.
use crate::model::project::Project;
// Импортируем настройки проекта для нового документа.
use crate::model::settings::ProjectSettings;
// Импортируем чтение файла и причину отказа чтения.
use crate::project_file::{LoadError, ProjectWriter, WriteError, load_document};

// Импортируем выбор файла проекта.
use super::file_dialogs::{FileAnswer, FileDialogs, FilePurpose};
use super::picker::{FilePicker, suggested_file_name};
// Импортируем фоновую запись и её отказы.
use super::save_worker::{SaveWorker, SubmitError, WriteJob, WriteOutcome};

// Интервал автоматического сохранения: раз в полминуты, пока есть несохранённые правки.
const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(30);

// Отложенное действие: New, Open или закрытие окна ждут ответа про несохранённые правки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingIntent {
    // Создать новый проект.
    NewProject,
    // Открыть проект из файла.
    OpenProject,
    // Закрыть окно приложения.
    CloseWindow,
}

// Ответ пользователя на вопрос о несохранённых изменениях.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChoice {
    // Сначала записать документ, потом выполнить действие.
    Save,
    // Выполнить действие, потеряв правки.
    Discard,
    // Отказаться от действия.
    Cancel,
}

// Почему началась запись: от этого зависит, показывать ли подтверждение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveReason {
    // Пользователь попросил сохранить.
    User,
    // Сработало автоматическое сохранение.
    Autosave,
}

// Что произошло при работе с файлом проекта.
// Тексты для пользователя живут в слое интерфейса: этот модуль слов не знает.
pub enum SaveEvent {
    // Документ записан в файл.
    Saved {
        // Путь файла проекта: из него выводится имя проекта в шапке окна.
        path: PathBuf,
        // Причина записи: автосохранение подтверждается словами только при отказе.
        reason: SaveReason,
    },
    // Запись файла не удалась: прежний файл проекта остался целым.
    WriteFailed {
        // Путь, по которому пытались записать файл.
        path: PathBuf,
        // Причина отказа.
        error: WriteError,
    },
    // Запись уже идёт: второй раз тот же документ не пишется.
    AlreadySaving,
    // Документ совпадает с файлом: писать нечего.
    NothingToSave,
    // Начать запись прямо сейчас нельзя.
    SaveUnavailable,
    // Проект прочитан из файла: приложение заменяет документ целиком.
    ProjectOpened {
        // Путь файла проекта.
        path: PathBuf,
        // Прочитанный документ: он уже проверен целиком.
        document: Box<Project>,
        // Время последней записи файла, если оно известно.
        written_at: Option<std::time::SystemTime>,
        // Источники, файлы которых недоступны: из документа они не выбрасываются.
        unresolved: Vec<MediaId>,
    },
    // Прочитать файл не удалось: документ приложения остался прежним.
    OpenFailed {
        // Путь, по которому читали файл.
        path: PathBuf,
        // Причина отказа.
        error: LoadError,
    },
    // Создан новый пустой проект: приложение заменяет документ целиком.
    ProjectCreated {
        // Новый документ с настройками по умолчанию.
        document: Box<Project>,
    },
}

// Автоматическое сохранение: включено ли оно и когда срабатывало последний раз.
#[derive(Debug, Clone, Copy)]
struct Autosave {
    // Включено ли автоматическое сохранение.
    enabled: bool,
    // Время последнего срабатывания в секундах часов интерфейса.
    last_run: Option<f64>,
}

// Реализация автоматического сохранения.
impl Autosave {
    // Пора ли сохранять документ.
    fn due(&self, now: f64) -> bool {
        // Выключенное сохранение не срабатывает никогда.
        if !self.enabled {
            return false;
        }
        // Первое срабатывание отсчитывается от момента включения.
        match self.last_run {
            // Ждём полный интервал после прошлой записи.
            Some(last) => now - last >= AUTOSAVE_INTERVAL.as_secs_f64(),
            // Счётчик ещё не начинался: сохраняем сразу.
            None => true,
        }
    }
}

// Поток работы с файлом проекта: путь, запись, чтение и вопросы пользователю.
pub struct SaveFlow {
    // Путь файла проекта, если он уже известен.
    location: Option<PathBuf>,
    // Фоновая запись файла.
    worker: SaveWorker,
    /// Системные диалоги: ответ приходит в одном из следующих кадров.
    dialogs: FileDialogs,
    /// Файлы, выбранные не для проекта: их ждёт приложение.
    picked: Option<FileAnswer>,
    // Автоматическое сохранение.
    autosave: Autosave,
    // Вопрос о несохранённых правках, ожидающий ответа пользователя.
    question: Option<PendingIntent>,
    // Действие, которое ждёт окончания записи.
    after_write: Option<PendingIntent>,
    // Причина идущей записи: подтверждение словами зависит от неё.
    write_reason: Option<SaveReason>,
    // Разрешение закрыть окно: его забирает приложение.
    close_approved: bool,
    // Источники открытого проекта, файлы которых недоступны.
    unresolved: Vec<MediaId>,
}

// Реализация потока работы с файлом проекта.
impl SaveFlow {
    // Собираем поток: исполнитель записи и выбор файла приходят снаружи.
    pub fn new(writer: Box<dyn ProjectWriter>, picker: Box<dyn FilePicker>) -> Self {
        // Собираем поток без пути и без вопросов: файла ещё нет.
        Self {
            // Файла проекта ещё нет.
            location: None,
            // Фоновая запись запускается сразу: поток живёт вместе с приложением.
            worker: SaveWorker::start(writer),
            dialogs: FileDialogs::new(picker),
            picked: None,
            // Автосохранение выключено по умолчанию.
            autosave: Autosave {
                // Автосохранение включается пользователем.
                enabled: false,
                // Счётчик интервала ещё не начат.
                last_run: None,
            },
            // Вопросов к пользователю нет.
            question: None,
            // Отложенных действий нет.
            after_write: None,
            // Записи сейчас нет.
            write_reason: None,
            // Закрывать окно пока нельзя.
            close_approved: false,
            // Открытого проекта нет: недоступных источников тоже.
            unresolved: Vec::new(),
        }
    }

    // Отдаём путь файла проекта, если он известен.
    pub fn location(&self) -> Option<&Path> {
        // Путь нужен подсказке и подписи сохранения.
        self.location.as_deref()
    }

    // Отдаём источники открытого проекта, файлы которых недоступны.
    //
    // Потребитель — библиотека: карточки этих источников показывают состояние `Offline`.
    // Проверка файловой системы живёт здесь, а не в панели, поэтому правило недоступности одно.
    pub fn unresolved_sources(&self) -> &[MediaId] {
        // Готовый список уходит панели через `LibraryInputs`.
        &self.unresolved
    }

    // Снимаем offline mark после выбора replacement системным диалогом.
    // Проверка доступности окружения принадлежит потоку файла, а библиотека получает единый список.
    pub fn mark_source_relinked(&mut self, media: MediaId) {
        self.unresolved.retain(|candidate| *candidate != media);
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
        self.question
    }

    // Включено ли автоматическое сохранение.
    pub fn autosave_enabled(&self) -> bool {
        // Пункт меню показывает текущее состояние.
        self.autosave.enabled
    }

    // Переключаем автоматическое сохранение.
    pub fn toggle_autosave(&mut self, now: f64) {
        // Меняем состояние переключателя.
        self.autosave.enabled = !self.autosave.enabled;
        // После включения ждём полный интервал: сохранять сразу после щелчка не нужно.
        self.autosave.last_run = Some(now);
    }

    /// Начальный выбор приходит из настроек рабочего пространства.
    pub fn with_autosave(mut self, enabled: bool) -> Self {
        self.autosave.enabled = enabled;
        self
    }

    /// Через сколько автосохранению понадобится кадр. Окно без ввода не рисуется, и без этой
    /// просьбы правки человека, отошедшего от компьютера, остались бы только в памяти.
    pub fn autosave_wakes_in(&self, now: f64, controller: &EditorController) -> Option<Duration> {
        if !self.autosave.enabled || !self.autosave_has_work(controller) {
            return None;
        }
        let passed = self.autosave.last_run.map_or(f64::MAX, |last| now - last);
        let left = (AUTOSAVE_INTERVAL.as_secs_f64() - passed).max(0.0);
        Some(Duration::from_secs_f64(left))
    }

    /// Есть ли что записать и можно ли писать прямо сейчас. Неудачную запись автосохранение
    /// повторяет, иначе работа так и осталась бы в памяти.
    fn autosave_has_work(&self, controller: &EditorController) -> bool {
        let changed = matches!(
            controller.save_state(),
            SaveState::Dirty | SaveState::SaveFailed
        );
        // Открытый диалог файла занят человеком: фоновая запись заняла бы его место.
        changed && self.has_file() && !self.dialogs.is_open() && !controller.save_in_progress()
    }

    /// Есть ли куда сохранять самому: у нового проекта файла ещё нет.
    pub fn has_file(&self) -> bool {
        self.location.is_some()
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
        controller: &mut EditorController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Запись уже идёт: второй раз писать тот же документ не нужно.
        if controller.save_in_progress() {
            events.push(SaveEvent::AlreadySaving);
            return;
        }
        // Документ совпадает с файлом: писать нечего.
        if controller.save_state() == SaveState::Saved {
            events.push(SaveEvent::NothingToSave);
            return;
        }
        // Путь известен: пишем сразу.
        if self.location.is_some() {
            self.start_write(controller, events, SaveReason::User);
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
        controller: &mut EditorController,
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

    // Открываем проект из файла.
    pub fn request_open(
        &mut self,
        // Владелец документа.
        controller: &mut EditorController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Несохранённые правки сначала требуют ответа пользователя.
        if Self::needs_warning(controller.save_state()) {
            self.question = Some(PendingIntent::OpenProject);
            return;
        }
        // Спрашиваем путь и читаем файл.
        self.pick_and_open(controller, events);
    }

    // Создаём новый проект.
    pub fn request_new(
        &mut self,
        // Владелец документа.
        controller: &mut EditorController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Несохранённые правки сначала требуют ответа пользователя.
        if Self::needs_warning(controller.save_state()) {
            self.question = Some(PendingIntent::NewProject);
            return;
        }
        // Создаём пустой проект.
        self.create_new(events);
    }

    // Закрываем окно.
    pub fn request_close(
        &mut self,
        // Владелец документа.
        controller: &mut EditorController,
    ) {
        // Повторный OS close не создаёт второй вопрос во время Save-before-close:
        // иначе Cancel второго вопроса оставил бы скрытое after_write=Close.
        if self.after_write == Some(PendingIntent::CloseWindow) {
            return;
        }
        // Несохранённые правки сначала требуют ответа пользователя.
        if Self::needs_warning(controller.save_state()) {
            self.question = Some(PendingIntent::CloseWindow);
            return;
        }
        // Терять нечего: приложение закроет окно по этому разрешению.
        self.close_approved = true;
    }

    // Отвечаем на вопрос о несохранённых изменениях.
    pub fn answer_unsaved(
        &mut self,
        // Выбор пользователя.
        choice: UnsavedChoice,
        // Имя проекта: из него собирается имя файла при сохранении.
        project_name: &str,
        // Владелец документа.
        controller: &mut EditorController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Ответ относится только к заданному вопросу.
        let Some(intent) = self.question.take() else {
            return;
        };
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
                    self.after_write = Some(intent);
                    return;
                }
                // Действие выполнится после успешной записи.
                self.after_write = Some(intent);
                // Путь неизвестен: сначала спрашиваем файл. Отказ вернёт этот вопрос.
                if self.location.is_none() {
                    self.ask_where_to_save(project_name, controller, events);
                    return;
                }
                // Пишем документ; отказ начать запись возвращает вопрос.
                if !self.start_write(controller, events, SaveReason::User) {
                    // Запись не началась: спрашиваем снова.
                    self.after_write = None;
                    self.question = Some(intent);
                }
            }
        }
    }

    // Автоматическое сохранение: если оно включено, документ действительно записывается.
    pub fn tick_autosave(
        &mut self,
        // Время кадра в секундах: по нему отсчитывается интервал.
        now: f64,
        // Владелец документа.
        controller: &mut EditorController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        if !self.autosave_has_work(controller) {
            return;
        }
        // Интервал ещё не истёк.
        if !self.autosave.due(now) {
            return;
        }
        // Отмечаем срабатывание и пишем документ.
        self.autosave.last_run = Some(now);
        // Запись помечается автоматической: подтверждение словами ей не нужно.
        self.start_write(controller, events, SaveReason::Autosave);
    }

    // Забираем ответы фоновой записи.
    pub fn pump(
        &mut self,
        // Владелец документа.
        controller: &mut EditorController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Ответов немного: забираем все, что успели прийти.
        while let Some(outcome) = self.worker.poll() {
            // Применяем ответ к владельцу документа.
            self.apply_outcome(outcome, controller, events);
        }
        self.follow_dialog(controller, events);
    }

    // Применяем ответ фоновой записи.
    fn apply_outcome(
        &mut self,
        // Ответ исполнителя записи.
        outcome: WriteOutcome,
        // Владелец документа.
        controller: &mut EditorController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Причина записи относится к ответу именно этой записи.
        let reason = self.write_reason.take().unwrap_or(SaveReason::User);
        // Разбираем исход записи.
        match outcome {
            // Файл записан.
            WriteOutcome::Written {
                // Метка записи.
                ticket,
                // Путь файла проекта.
                path,
                // Время успешной записи.
                written_at,
            } => {
                // Владелец документа принимает результат только своей записи.
                if !controller.complete_save(ticket, written_at) {
                    // Ответ устарел: документ уже принадлежит другому проекту.
                    return;
                }
                // Путь проекта теперь известен.
                self.location = Some(path.clone());
                // Сообщаем интерфейсу об успешной записи.
                events.push(SaveEvent::Saved { path, reason });
                // Продолжаем отложенное действие, если оно ждало записи.
                self.continue_after_write(controller, events);
            }
            // Запись не удалась.
            WriteOutcome::Failed {
                // Метка записи.
                ticket,
                // Путь, по которому писали файл.
                path,
                // Причина отказа.
                error,
            } => {
                // Владелец документа принимает результат только своей записи.
                if !controller.fail_save(ticket) {
                    // Ответ устарел: документ уже принадлежит другому проекту.
                    return;
                }
                // Сообщаем интерфейсу причину отказа.
                events.push(SaveEvent::WriteFailed { path, error });
                // Вопрос о несохранённых правках возвращается: документ записан не был.
                if let Some(intent) = self.after_write.take() {
                    // Пользователь снова увидит подтверждение.
                    self.question = Some(intent);
                }
            }
        }
    }

    // Продолжаем отложенное действие после успешной записи.
    fn continue_after_write(
        &mut self,
        // Владелец документа.
        controller: &mut EditorController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Ждём ли мы окончания записи ради отложенного действия.
        let Some(intent) = self.after_write else {
            return;
        };
        // Документ успел измениться: записываем ещё раз,
        // иначе пользователь потерял бы правки, сделанные во время записи.
        if matches!(controller.save_state(), SaveState::Dirty) {
            // Новая запись идёт по тому же пути.
            self.start_write(controller, events, SaveReason::User);
            return;
        }
        // Файл содержит текущий документ: выполняем отложенное действие.
        self.after_write = None;
        // New, Open или закрытие окна.
        self.run_intent(intent, controller, events);
    }

    // Выполняем отложенное действие.
    fn run_intent(
        &mut self,
        // Действие, которое ждало ответа пользователя или записи.
        intent: PendingIntent,
        // Владелец документа нужен только запросу открытия.
        controller: &mut EditorController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Разбираем отложенное действие.
        match intent {
            // Новый проект создаётся сразу: терять больше нечего.
            PendingIntent::NewProject => self.create_new(events),
            // Открытие продолжается выбором файла.
            PendingIntent::OpenProject => self.pick_and_open(controller, events),
            // Закрытие окна разрешается приложению.
            PendingIntent::CloseWindow => self.close_approved = true,
        }
    }

    // Начинаем запись документа по известному пути.
    // Возвращаем признак того, что запись действительно началась.
    fn start_write(
        &mut self,
        // Владелец документа.
        controller: &mut EditorController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
        // Причина записи.
        reason: SaveReason,
    ) -> bool {
        // Путь проекта обязан быть известен: иначе сначала спрашивают имя файла.
        let Some(path) = self.location.clone() else {
            // Записывать некуда: интерфейс сообщит об этом словами.
            events.push(SaveEvent::SaveUnavailable);
            return false;
        };
        self.start_write_to(path, controller, events, reason)
    }

    /// Пишет документ в этот файл. Сорвавшийся Save As не уводит проект с прежнего места:
    /// файл станет своим после удачной записи. У ещё не записанного проекта прежнего места
    /// нет, поэтому повтор пойдёт в уже выбранный файл без нового вопроса.
    fn start_write_to(
        &mut self,
        path: PathBuf,
        controller: &mut EditorController,
        events: &mut Vec<SaveEvent>,
        reason: SaveReason,
    ) -> bool {
        if self.location.is_none() {
            self.location = Some(path.clone());
        }
        // Владелец документа даёт снимок: он же станет эталоном сохранности.
        let begin = match reason {
            SaveReason::User => controller.begin_save(),
            SaveReason::Autosave => controller.begin_autosave(),
        };
        let Some(begin) = begin else {
            // Человеку отвечаем, что запись уже идёт. Автосохранению писать пока нечего: рука ещё
            // держит вещь, и следующая попытка будет через обычный срок.
            if reason == SaveReason::User {
                events.push(SaveEvent::AlreadySaving);
            }
            return false;
        };
        // Отдаём задание фоновой записи.
        let submitted = self.worker.submit(WriteJob {
            // Метка записи: ответ вернётся с ней же.
            ticket: begin.ticket,
            // Путь файла проекта.
            path,
            // Снимок документа: его записывает исполнитель.
            document: begin.snapshot,
        });
        // Разбираем исход отправки задания.
        match submitted {
            // Задание принято: запись идёт.
            Ok(()) => {
                // Запоминаем причину записи для подтверждения.
                self.write_reason = Some(reason);
                // Запись началась.
                true
            }
            // Очередь занята или поток закрыт: запись не началась.
            Err(SubmitError::Busy | SubmitError::Closed) => {
                // Снимаем начатую запись владельца, чтобы документ не остался «в записи» навсегда.
                controller.fail_save(begin.ticket);
                // Интерфейс сообщит, что записать прямо сейчас нельзя.
                events.push(SaveEvent::SaveUnavailable);
                // Запись не началась.
                false
            }
        }
    }

    /// Спрашивает, куда записать проект. Диалог открывается рядом с нынешним файлом.
    fn ask_where_to_save(
        &mut self,
        project_name: &str,
        controller: &mut EditorController,
        events: &mut Vec<SaveEvent>,
    ) {
        let name = suggested_file_name(project_name);
        let suggested = match self.location.as_deref().and_then(Path::parent) {
            Some(folder) => folder.join(name),
            None => PathBuf::from(name),
        };
        self.dialogs.ask(FilePurpose::SaveProject { suggested });
        self.follow_dialog(controller, events);
    }

    /// Разбирает ответ диалога, если он уже есть.
    fn follow_dialog(&mut self, controller: &mut EditorController, events: &mut Vec<SaveEvent>) {
        let Some(answer) = self.dialogs.take_answer() else {
            return;
        };
        let file = answer.files.first().cloned();
        match (&answer.purpose, file) {
            (FilePurpose::OpenProject, Some(path)) => self.open_file(path, events),
            (FilePurpose::OpenProject, None) => {}
            (FilePurpose::SaveProject { .. }, Some(path)) => {
                if !self.start_write_to(path, controller, events, SaveReason::User) {
                    self.return_to_question();
                }
            }
            // Отказ выбрать файл не равен согласию потерять правки.
            (FilePurpose::SaveProject { .. }, None) => self.return_to_question(),
            _ => self.picked = Some(answer),
        }
    }

    /// Действие ждало записи, а она не состоялась: вопрос о правках возвращается.
    fn return_to_question(&mut self) {
        if let Some(intent) = self.after_write.take() {
            self.question = Some(intent);
        }
    }

    fn pick_and_open(&mut self, controller: &mut EditorController, events: &mut Vec<SaveEvent>) {
        self.dialogs.ask(FilePurpose::OpenProject);
        self.follow_dialog(controller, events);
    }

    /// Читает проект по известному пути: из диалога или из командной строки.
    pub fn open_file(&mut self, path: std::path::PathBuf, events: &mut Vec<SaveEvent>) {
        // Читаем и проверяем файл целиком: документ меняется только при полном успехе.
        match load_document(&path) {
            // Файл прочитан: приложение заменит документ целиком.
            Ok(loaded) => {
                // Путь проекта теперь известен.
                self.location = Some(path.clone());
                // Запоминаем недоступные источники: библиотека покажет их состояние.
                self.unresolved = loaded.unresolved_sources.clone();
                // Сообщаем приложению о прочитанном документе.
                events.push(SaveEvent::ProjectOpened {
                    // Путь файла проекта.
                    path,
                    // Прочитанный документ.
                    document: Box::new(loaded.document),
                    // Время последней записи файла.
                    written_at: loaded.written_at,
                    // Источники без доступного файла.
                    unresolved: loaded.unresolved_sources,
                });
            }
            // Файл не прочитался: документ приложения остаётся прежним.
            Err(error) => events.push(SaveEvent::OpenFailed { path, error }),
        }
    }

    // Создаём новый пустой проект.
    fn create_new(
        &mut self,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Новый проект не связан с прежним файлом.
        self.location = None;
        // Недоступных источников у нового проекта нет.
        self.unresolved.clear();
        // Собираем документ с настройками по умолчанию: дорожек и клипов в нём нет.
        let document = Project::new(ProjectSettings::default());
        // Сообщаем приложению о новом документе.
        events.push(SaveEvent::ProjectCreated {
            // Новый документ.
            document: Box::new(document),
        });
    }

    // Нужно ли предупреждать о несохранённых изменениях.
    fn needs_warning(
        // Состояние сохранности документа.
        state: SaveState,
    ) -> bool {
        // Предупреждаем о правках, идущей записи и неудачной записи:
        // во всех этих случаях файл не содержит то, что видит пользователь.
        matches!(
            state,
            SaveState::Dirty | SaveState::Saving | SaveState::SaveFailed
        )
    }
}
