//! Сохранение и открытие проекта: путь файла, фоновая запись, autosave и предупреждение о правках.
//!
//! Здесь живёт весь путь работы с файлом проекта, но не сам документ: документ принадлежит
//! `WindowController`, а этот модуль просит у него снимок и возвращает результат записи.
//!
//! Правила, которые держит этот модуль:
//! - путь проекта знает только он; панели о файлах ничего не решают;
//! - запись идёт в фоне, а её результат применяется по метке записи, поэтому запоздалый ответ
//!   не отмечает сохранённым более свежий документ;
//! - документ заменяется целиком: сначала файл читается и проверяется, и только потом
//!   приложение получает новый документ;
//! - New, Open и закрытие окна при несохранённых правках сначала спрашивают пользователя.

/// Счёт номеров, который дописывают молча.
mod numbers;
/// Место файла, общее с чужими программами.
mod others;
/// Когда о несохранённом спрашивают, а когда его просто записывают.
mod parting;

use numbers::Purpose;
pub(super) use parting::Replacement;
use parting::{Leftover, Waiting};

// Импортируем путь файла проекта.
use std::path::{Path, PathBuf};
// Импортируем длительность интервала автоматического сохранения.
use std::time::Duration;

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
use crate::project_file::ProjectWriter;
// События этого потока и просьбы, которые он откладывает: их объясняет интерфейс.
use crate::saving::{Autosaving, PendingIntent, SaveEvent, SaveReason, UnsavedChoice};
use crate::session::project::{Destination, ProjectFile, StoreError};

// Импортируем выбор файла проекта.
use super::file_dialogs::{FileAnswer, FileDialogs, FilePurpose};
use super::picker::{FilePicker, suggested_file_name};
// Импортируем фоновую запись и её отказы.
use super::save_worker::{NotTaken, SaveWorker, WriteOutcome};

// Автоматическое сохранение: включено ли оно и когда срабатывало последний раз.
#[derive(Debug, Clone, Copy)]
struct Autosave {
    wanted: Autosaving,
    // Время последнего срабатывания в секундах часов интерфейса.
    last_run: Option<f64>,
}

// Реализация автоматического сохранения.
impl Autosave {
    // Пора ли сохранять документ.
    fn due(&self, now: f64) -> bool {
        // Выключенное сохранение не срабатывает никогда.
        if !self.wanted.is_on {
            return false;
        }
        // Первое срабатывание отсчитывается от момента включения.
        match self.last_run {
            // Ждём полный интервал после прошлой записи.
            Some(last) => now - last >= self.wanted.every.as_secs_f64(),
            // Счётчик ещё не начинался: сохраняем сразу.
            None => true,
        }
    }
}

// Поток работы с файлом проекта: путь, запись, чтение и вопросы пользователю.
pub struct SaveFlow {
    // Путь файла проекта, если он уже известен: каким окно видело его в последний раз. Хозяин места — `ProjectHome`, там его
    // меняют и чужие программы.
    location: Option<PathBuf>,
    /// Файл, который человек выбрал ещё не записанному проекту. Первая запись могла и не удаться: повтор пойдёт сюда же.
    chosen: Option<PathBuf>,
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
    after_write: Option<Waiting>,
    /// Проект, который откроют, когда несохранённое будет в безопасности. `None` — файл спросят у человека.
    to_open: Option<PathBuf>,
    // Причина идущей записи: подтверждение словами зависит от неё.
    write_reason: Option<SaveReason>,
    // Разрешение закрыть окно: его забирает приложение.
    close_approved: bool,
    /// Версия, с которой человек согласился расстаться.
    parted_at: Option<protocol::Revision>,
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
            chosen: None,
            // Фоновая запись запускается сразу: поток живёт вместе с приложением.
            worker: SaveWorker::start(writer),
            dialogs: FileDialogs::new(picker),
            picked: None,
            // Автосохранение выключено по умолчанию.
            autosave: Autosave {
                // Включает его человек, а срок приходит из настроек вместе с этим выбором.
                wanted: Autosaving {
                    is_on: false,
                    every: Duration::MAX,
                },
                // Счётчик интервала ещё не начат.
                last_run: None,
            },
            // Вопросов к пользователю нет.
            question: None,
            // Отложенных действий нет.
            after_write: None,
            to_open: None,
            // Записи сейчас нет.
            write_reason: None,
            // Закрывать окно пока нельзя.
            close_approved: false,
            parted_at: None,
            // Открытого проекта нет: недоступных источников тоже.
            unresolved: Vec::new(),
        }
    }

    // Отдаём путь файла проекта, если он известен.
    pub fn location(&self) -> Option<&Path> {
        // Путь нужен подсказке и подписи сохранения.
        self.location.as_deref().or(self.chosen.as_deref())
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
        self.autosave.wanted.is_on
    }

    /// Выбор человека: сохранять ли самому и как часто.
    pub fn set_autosaving(&mut self, wanted: Autosaving, now: f64) {
        // После включения ждём полный срок: сохранять сразу после щелчка не нужно.
        if wanted.is_on && !self.autosave.wanted.is_on {
            self.autosave.last_run = Some(now);
        }
        self.autosave.wanted = wanted;
    }

    /// Начальный выбор приходит из настроек рабочего пространства.
    pub fn with_autosaving(mut self, wanted: Autosaving) -> Self {
        self.autosave.wanted = wanted;
        self
    }

    /// Через сколько автосохранению понадобится кадр. Окно без ввода не рисуется, и без этой
    /// просьбы правки человека, отошедшего от компьютера, остались бы только в памяти.
    pub fn autosave_wakes_in(&self, now: f64, controller: &WindowController) -> Option<Duration> {
        if !self.autosave.wanted.is_on || !self.autosave_has_work(controller) {
            return None;
        }
        let passed = self.autosave.last_run.map_or(f64::MAX, |last| now - last);
        let left = (self.autosave.wanted.every.as_secs_f64() - passed).max(0.0);
        Some(Duration::from_secs_f64(left))
    }

    /// Есть ли что записать и можно ли писать прямо сейчас. Неудачную запись автосохранение
    /// повторяет, иначе работа так и осталась бы в памяти.
    fn autosave_has_work(&self, controller: &WindowController) -> bool {
        let changed = matches!(
            controller.save_state(),
            SaveState::Dirty | SaveState::SaveFailed
        ) || controller.has_unkept_view()
            || controller.has_unkept_numbers() && !controller.is_counting();
        // Открытый диалог файла занят человеком: фоновая запись заняла бы его место.
        changed && self.has_file() && !self.dialogs.is_open() && !controller.save_in_progress()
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
        controller: &mut WindowController,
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
        self.start_write(controller, events, Purpose::Autosave);
    }

    // Забираем ответы фоновой записи.
    pub fn pump(
        &mut self,
        // Владелец документа.
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        self.follow_home(controller, events);
        // Ответов немного: забираем все, что успели прийти.
        while let Some(outcome) = self.worker.poll() {
            // Применяем ответ к владельцу документа.
            self.apply_outcome(outcome, controller, events);
        }
        self.drop_settled_question(controller, events);
        self.follow_dialog(controller, events);
    }

    // Применяем ответ фоновой записи.
    fn apply_outcome(
        &mut self,
        // Ответ исполнителя записи.
        outcome: WriteOutcome,
        // Владелец документа.
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        let WriteOutcome { saving, stored } = outcome;
        // Владелец документа принимает результат только своей записи.
        if !controller.finish_save(&saving, &stored) {
            // Ответ устарел: документ уже принадлежит другому проекту.
            return;
        }
        let path = saving.path().to_owned();
        match stored {
            Ok(_) if saving.is_counter() => self.continue_after_counter(controller, events),
            Ok(_) => {
                // Причина записи относится к ответу именно этой записи.
                let reason = self.write_reason.take().unwrap_or(SaveReason::User);
                // Путь проекта теперь известен.
                self.location = Some(path.clone());
                self.chosen = None;
                // Сообщаем интерфейсу об успешной записи.
                events.push(SaveEvent::Saved { path, reason });
                // Продолжаем отложенное действие, если оно ждало записи.
                self.continue_after_write(controller, events);
            }
            Err(StoreError::Counter(reason)) => {
                eprintln!("Счёт номеров в {} не записан: {reason:?}", path.display());
                self.continue_after_counter(controller, events);
            }
            Err(StoreError::File(error)) => {
                self.write_reason = None;
                // Сообщаем интерфейсу причину отказа.
                events.push(SaveEvent::WriteFailed { path, error });
                // Вопрос о несохранённых правках возвращается: документ записан не был.
                self.return_to_question();
            }
            // Файл занял другой проект — значит, и наш уже не открыт: такой ответ отброшен выше.
            Err(StoreError::Superseded) => self.write_reason = None,
        }
    }

    // Продолжаем отложенное действие после успешной записи.
    fn continue_after_write(
        &mut self,
        // Владелец документа.
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Ждём ли мы окончания записи ради отложенного действия.
        let Some(Waiting { intent, leftover }) = self.after_write else {
            return;
        };
        // Документ успел измениться: записываем ещё раз,
        // иначе пользователь потерял бы правки, сделанные во время записи.
        if matches!(controller.save_state(), SaveState::Dirty) {
            if leftover == Leftover::Ask {
                self.return_to_question();
                return;
            }
            // Новая запись идёт по тому же пути.
            self.start_write(controller, events, Purpose::User);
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
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
    ) {
        // Соглашаются с тем, что видели, а не с тем, что вышло мгновение назад.
        self.parted_at = Some(controller.known_version());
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
        controller: &mut WindowController,
        // События для интерфейса.
        events: &mut Vec<SaveEvent>,
        // Причина записи.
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
        self.start_write_to(Destination::File(&chosen), controller, events, purpose)
    }

    /// Пишет документ сюда. Сорвавшийся Save As не уводит проект с прежнего места: файл станет своим после удачной записи.
    /// У ещё не записанного проекта прежнего места нет, поэтому повтор пойдёт в уже выбранный файл без нового вопроса.
    fn start_write_to(
        &mut self,
        to: Destination<'_>,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
        purpose: Purpose,
    ) -> bool {
        if let (None, Destination::File(path)) = (&self.location, to) {
            self.chosen = Some(path.to_owned());
        }
        // Владелец документа даёт снимок вместе с местом: он же станет эталоном сохранности.
        let begun = match (purpose, purpose.autosave_scope(), to) {
            (_, Some(scope), Destination::OwnFile) => controller.begin_autosave(scope),
            // Файла ещё нет, и счёту отставать не от чего.
            (Purpose::Counter, _, Destination::File(_)) => None,
            _ => controller.begin_save(to).ok(),
        };
        let Some(saving) = begun else {
            // Человеку отвечаем, что запись уже идёт. Автосохранению писать пока нечего: рука ещё
            // держит вещь, и следующая попытка будет через обычный срок.
            if purpose == Purpose::User {
                events.push(SaveEvent::AlreadySaving);
            }
            return false;
        };
        let is_counter = saving.is_counter();
        // Отдаём задание фоновой записи.
        match self.worker.submit(saving) {
            // Задание принято: запись идёт.
            Ok(()) => {
                if !is_counter {
                    // Запоминаем причину записи для подтверждения.
                    self.write_reason = Some(purpose.reason());
                }
                true
            }
            // Очередь занята или поток закрыт: запись не началась.
            Err(NotTaken(saving)) => {
                // Снимаем начатую запись владельца, чтобы документ не остался «в записи» навсегда.
                controller.finish_save(&saving, &Err(StoreError::Superseded));
                if !is_counter {
                    // Интерфейс сообщит, что записать прямо сейчас нельзя.
                    events.push(SaveEvent::SaveUnavailable);
                }
                false
            }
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
        let suggested = match self.location().and_then(Path::parent) {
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
        let file = answer.files.first().cloned();
        match (&answer.purpose, file) {
            (FilePurpose::OpenProject, Some(path)) if self.has_new_work(controller) => {
                self.request_open_file(path, controller, events);
            }
            (FilePurpose::OpenProject, Some(path)) => self.open_file(path, events),
            (FilePurpose::OpenProject, None) => {}
            (FilePurpose::SaveProject { .. }, Some(path)) => {
                let to = Destination::File(&path);
                if !self.start_write_to(to, controller, events, Purpose::User) {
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
        if let Some(waiting) = self.after_write.take() {
            self.question = Some(waiting.intent);
        }
    }

    fn pick_and_open(&mut self, controller: &mut WindowController, events: &mut Vec<SaveEvent>) {
        if let Some(path) = self.to_open.take() {
            self.open_file(path, events);
            return;
        }
        self.dialogs.ask(FilePurpose::OpenProject);
        self.follow_dialog(controller, events);
    }

    /// Читает проект по известному пути: из диалога или из командной строки.
    pub fn open_file(&mut self, path: std::path::PathBuf, events: &mut Vec<SaveEvent>) {
        // Читаем и проверяем файл целиком: документ меняется только при полном успехе.
        match ProjectFile::read(path.clone()) {
            Ok(file) => events.push(self.opened(file, self.agreed_to_lose())),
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
        // Собираем документ с настройками по умолчанию: дорожек и клипов в нём нет.
        let document = Project::new(ProjectSettings::default());
        events.push(SaveEvent::ProjectCreated {
            document: Box::new(document),
            may_lose: self.agreed_to_lose(),
        });
    }
}
