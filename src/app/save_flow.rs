//! Файл проекта глазами окна: системные диалоги, предложенное имя и то, о чём стол хозяина спросил человека.
//!
//! Решает здесь не окно: что писать и куда, спросить ли о несохранённом и чего подождать, знает [`ProjectDesk`]. Окно показывает его вопросы и
//! передаёт ответы, а документ меняет владелец документа, `WindowController`.

/// Исходники, файлов которых нет на месте.
mod lost;

use super::{
    file_dialogs::{FileAnswer, FileDialogs, FilePurpose},
    picker::{FilePicker, suggested_file_name},
    window_controller::WindowController,
};
use crate::{
    editor::{AutosaveScope, SaveState},
    model::{ids::MediaId, project::Project},
    project_file::{FileTrouble, LostFile, ProjectWriter},
    saving::{Autosaving, SafetyCopies},
    session::project::{
        Choice, Destination, FileChoice, Leaving, Left, NextSave, NotBegun, Opening, PendingIntent,
        Person, ProjectDesk, ProjectHome, Replacement, SaveEvent, Saving, UnsavedChoice, Urgency,
        Wanted, Where,
    },
};
use kernel::{Host, View};
use lost::LostFiles;
use media_engine::playback::Wake;
use protocol::Refusal;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct SaveFlow {
    desk: ProjectDesk,
    /// Системные диалоги: ответ приходит в одном из следующих кадров.
    dialogs: FileDialogs,
    /// Файлы, выбранные не для проекта: их ждёт приложение.
    picked: Option<FileAnswer>,
    /// Источники открытого проекта, файлы которых недоступны.
    lost: LostFiles,
}

/// Человек за этим окном.
struct AtWindow<'a> {
    controller: &'a mut WindowController,
    dialogs: &'a mut FileDialogs,
    picked: &'a mut Option<FileAnswer>,
    /// Имя проекта: из него собирают предложенное имя файла.
    project_name: &'a str,
}

impl Person for AtWindow<'_> {
    fn look(&mut self) {
        self.controller.look();
    }

    fn view(&self) -> &View {
        self.controller.sight()
    }

    fn save_state(&self) -> SaveState {
        self.controller.save_state()
    }

    fn begin_save(&mut self, to: Destination) -> Result<Saving, NotBegun> {
        self.controller.begin_save(to)
    }

    fn save_next(&mut self, to: Where) -> NextSave {
        self.controller.save_next(to)
    }

    fn begin_autosave(&mut self, scope: AutosaveScope) -> Option<Saving> {
        self.controller.begin_autosave(scope)
    }

    fn ask_where_to_save(&mut self, near: Option<&Path>) {
        let name = suggested_file_name(self.project_name);
        // Диалог открывается рядом с нынешним файлом.
        let suggested = match near.and_then(Path::parent) {
            Some(folder) => folder.join(name),
            None => PathBuf::from(name),
        };
        self.dialogs.ask(FilePurpose::SaveProject { suggested });
    }

    fn ask_what_to_open(&mut self) {
        self.dialogs.ask(FilePurpose::OpenProject);
    }

    fn take_choice(&mut self) -> Option<Choice> {
        let mut answer = self.dialogs.take_answer()?;
        if let Some(place) = answer.place.take() {
            return Some(Choice::Place(place));
        }
        match answer.purpose {
            FilePurpose::SaveProject { .. } => Some(Choice::NoPlace),
            FilePurpose::OpenProject => {
                let file = answer.files.into_iter().next();
                Some(file.map_or(Choice::NoProject, Choice::Project))
            }
            _ => {
                *self.picked = Some(answer);
                None
            }
        }
    }

    fn is_choosing(&self) -> bool {
        self.dialogs.is_open()
    }
}

impl SaveFlow {
    /// `writer` пишет файл, `picker` спрашивает его у человека, `wake` будит окно, когда они ответили.
    pub fn new(
        host: &Host,
        home: &ProjectHome,
        writer: Arc<dyn ProjectWriter>,
        picker: Box<dyn FilePicker>,
        wake: Wake,
    ) -> std::io::Result<Self> {
        Ok(Self {
            desk: ProjectDesk::new(host, home, writer, wake.clone())?,
            dialogs: FileDialogs::new(picker, wake),
            picked: None,
            lost: LostFiles::default(),
        })
    }

    /// Стол и человек перед ним.
    fn at_desk<'a>(
        &'a mut self,
        project_name: &'a str,
        controller: &'a mut WindowController,
    ) -> (&'a mut ProjectDesk, AtWindow<'a>) {
        let person = AtWindow {
            controller,
            dialogs: &mut self.dialogs,
            picked: &mut self.picked,
            project_name,
        };
        (&mut self.desk, person)
    }

    /// Где проект лежит или куда его собрались записать.
    pub fn location(&self) -> Option<&Path> {
        self.desk.location()
    }

    /// Источники открытого проекта, файлы которых недоступны: их карточки библиотека показывает как `Offline`.
    pub fn unresolved_sources(&self) -> &[MediaId] {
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

    /// Спрашивает файл не для проекта. Ответ отдаёт [`Self::take_picked`].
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
        self.dialogs.use_picker(picker);
    }

    /// О каком действии стол спрашивает человека. `None` — вопроса нет.
    pub fn question(&self) -> Option<PendingIntent> {
        self.desk.question()
    }

    /// Вопрос, который сейчас нарисуют при версии работы `work`, и ушла ли она вперёд с тех пор, как его показали впервые.
    pub(super) fn ask_at(&mut self, work: u64) -> Option<(PendingIntent, bool)> {
        self.desk.ask_at(work)
    }

    pub fn autosave_enabled(&self) -> bool {
        self.desk.autosave_enabled()
    }

    /// Выбор человека: сохранять ли самому и как часто.
    pub fn save_itself(&self, wanted: Autosaving) {
        self.desk.save_itself(wanted);
    }

    /// То же о страховочных копиях работы, которой нет в файле.
    pub fn keep_copies(&self, wanted: SafetyCopies) {
        self.desk.keep_copies(wanted);
    }

    #[cfg(test)]
    pub fn copy_is_due(&self) {
        self.desk.copy_is_due();
    }

    /// Больше ничего не пишет сам.
    pub fn stop_saving_itself(&self) {
        self.desk.stop_saving_itself();
    }

    /// Поток, который пишет файл, пропал, ничего не сказав.
    #[cfg(test)]
    pub fn scribe_vanishes(&self) {
        self.desk.scribe_vanishes();
    }

    #[cfg(test)]
    pub fn time_is_up(&self) {
        self.desk.time_is_up();
    }

    #[cfg(test)]
    pub fn is_writing(&self) -> bool {
        self.desk.is_writing()
    }

    /// Дело ещё не кончено, а ждёт оно не человека.
    #[cfg(test)]
    pub fn is_waiting(&self) -> bool {
        self.desk.is_waiting()
    }

    /// Есть ли куда сохранять самому: у нового проекта файла ещё нет.
    pub fn has_file(&self) -> bool {
        self.desk.has_file()
    }

    /// Просили ли закрыть окно: пишут перед этим, спрашивают или уже разрешили.
    pub fn is_closing(&self) -> bool {
        self.desk.is_closing()
    }

    pub fn is_close_approved(&self) -> bool {
        self.desk.is_close_approved()
    }

    pub fn take_close_approval(&mut self) -> bool {
        self.desk.take_close_approval()
    }

    pub fn request_save(
        &mut self,
        project_name: &str,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let (desk, mut person) = self.at_desk(project_name, controller);
        desk.save(&mut person, events);
    }

    pub fn request_save_as(
        &mut self,
        project_name: &str,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let (desk, mut person) = self.at_desk(project_name, controller);
        desk.save_as(&mut person, events);
    }

    /// Открывает проект, который человек выберет в диалоге.
    pub fn request_open(&mut self, controller: &mut WindowController, events: &mut Vec<SaveEvent>) {
        let (desk, mut person) = self.at_desk(NAMELESS, controller);
        desk.open(&mut person, events);
    }

    /// Открывает уже выбранный проект.
    pub fn request_open_file(
        &mut self,
        wanted: impl Into<Wanted>,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let (desk, mut person) = self.at_desk(NAMELESS, controller);
        desk.open_file(wanted.into(), &mut person, events);
    }

    pub fn request_new(&mut self, controller: &mut WindowController, events: &mut Vec<SaveEvent>) {
        let (desk, mut person) = self.at_desk(NAMELESS, controller);
        desk.start_new(&mut person, events);
    }

    pub fn request_close(
        &mut self,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let (desk, mut person) = self.at_desk(NAMELESS, controller);
        desk.close(&mut person, events);
    }

    pub fn answer_unsaved(
        &mut self,
        choice: UnsavedChoice,
        project_name: &str,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let (desk, mut person) = self.at_desk(project_name, controller);
        desk.answer_unsaved(choice, &mut person, events);
    }

    /// Двигает начатые дела с файлом и разбирает ответы диалогов. Зовут каждый кадр.
    pub fn pump(&mut self, controller: &mut WindowController, events: &mut Vec<SaveEvent>) {
        let (desk, mut person) = self.at_desk(NAMELESS, controller);
        desk.pump(&mut person, events);
    }

    /// Проект, с которого окно начинает: его назвали при запуске.
    pub fn open_at_start(
        &mut self,
        path: PathBuf,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let (desk, person) = self.at_desk(NAMELESS, controller);
        desk.read(path.into(), &person, events);
    }

    /// Какой проект сейчас открывают. `None` — никакой.
    pub fn opening(&self) -> Option<Opening<'_>> {
        self.desk.opening()
    }

    #[cfg(test)]
    pub const fn is_checking(&self) -> bool {
        self.desk.is_checking()
    }

    /// Человек передумал открывать.
    pub fn stop_opening(&mut self, events: &mut Vec<SaveEvent>) {
        self.desk.stop_opening(events);
    }

    /// Занято ли окно файлом: вопросом о нём, диалогом или открываемым проектом. Править в это время нечего.
    pub fn holds_the_window(&self) -> bool {
        self.question().is_some()
            || self.asks_now()
            || self.dialog_open()
            || self.opening().is_some()
    }

    /// Пока человек расстаётся с проектом, чужие программы его не правят. Зовут, когда события файла применены.
    pub fn follow_clients(&self) {
        self.desk.follow_clients(self.dialogs.is_open());
    }

    /// Что спросить о файле, в который не записать. `None` — всё в порядке.
    pub fn stuck(&self) -> Option<(FileTrouble, Urgency)> {
        self.desk.stuck()
    }

    /// Ждёт ли вопрос о файле ответа прямо сейчас.
    pub fn asks_now(&self) -> bool {
        self.desk.asks_now()
    }

    /// Отложенный вопрос показали: человек теперь занят им.
    pub fn is_asked(&mut self) {
        self.desk.is_asked();
    }

    pub fn answer_stuck(
        &mut self,
        choice: FileChoice,
        project_name: &str,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let (desk, mut person) = self.at_desk(project_name, controller);
        desk.answer_trouble(choice, &mut person, events);
    }

    /// Человек щёлкнул по состоянию файла в шапке.
    pub fn ask_about_file(&self) {
        self.desk.ask_about_file();
    }

    /// Закрывает окно, когда работа ляжет туда, куда сейчас укажет человек.
    pub fn close_after_saving_as(
        &mut self,
        project_name: &str,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let (desk, mut person) = self.at_desk(project_name, controller);
        desk.close_after_saving_as(&mut person, events);
    }

    /// Закрывает окно вместе с работой, которую сберечь негде: человек об этом знает.
    pub fn close_losing_all(&mut self, controller: &WindowController) {
        self.desk.close_losing(controller.known_work());
    }

    /// Закрывает окно, а работа остаётся лежать копией.
    pub fn close_leaving_copies(&mut self, controller: &WindowController) {
        self.desk.close_leaving_copies(controller.known_work());
    }

    /// Что стало с работой, с которой окно закрывают.
    pub fn left(&self) -> Left {
        self.desk.left()
    }

    /// Проект вот-вот сменят: об отложенной копии скажут, когда её сверят после этого.
    pub fn is_about_to_leave(&mut self, leaving: &mut Leaving) {
        self.desk.is_about_to_leave(leaving);
    }

    /// Проект не сменили.
    pub fn has_not_left(&mut self) {
        self.desk.has_not_left();
    }

    /// Появилась ли работа, о которой человек не знал, когда соглашался расстаться с проектом.
    pub fn has_new_work(&self) -> bool {
        self.desk.has_new_work()
    }

    /// Проект сменился. `lost` — источники, файлы которых недоступны.
    pub fn is_settled(&mut self, controller: &WindowController, lost: Vec<LostFile>) {
        self.desk.is_settled();
        self.dialogs.forget_the_place();
        self.lost = LostFiles::of(lost, controller.stored_document());
    }

    /// Проект не сменился. `false` — о причине надо сказать человеку, иначе дело ведут дальше без этого.
    pub fn is_refused(
        &mut self,
        wanted: Replacement,
        refusal: &Refusal,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) -> bool {
        let (desk, mut person) = self.at_desk(NAMELESS, controller);
        desk.is_refused(wanted, refusal, &mut person, events)
    }
}

/// Имя проекта там, где места для файла не спрашивают.
const NAMELESS: &str = "";
