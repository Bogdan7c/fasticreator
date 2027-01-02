//! Экспорт глазами окна: форма, просьба к ядру, список заказанного и слова о том, чем кончилось.
//!
//! Заказывает окно тем же действием `export.video`, что и чужая программа, а пишет и двигает очередь поток экспорта
//! ([`crate::engine::ports::exports`]). Кадр окна здесь только смотрит: свёрнутое видео не держит.
use super::{EditorApp, file_dialogs::FilePurpose};
use crate::widgets::deed;
use crate::{
    engine::ports::exports::{EXPORT, ExportInput, FileView, RETRY, RetryInput, why_not_started},
    export::{ExportJobId, ExportRequest, ExportValidationError},
    model::project::SequenceId,
    session::works::Ticket,
    ui::{
        export::{self as export_ui, Asker, ExportUiAction, OpenedFrom, Taken},
        left_library::LibraryAction,
        notices,
    },
};
use kernel::reasons;
use operations::wire::ids::Numbered as _;
use protocol::{JobState, Refusal, Value};
use std::path::PathBuf;

/// Просьба об экспорте, которую ещё составляют: файлы и папку проверяют на диске, и окно этого не ждёт.
pub(super) struct AskedExport {
    ticket: Ticket,
    what: What,
}

#[cfg(test)]
impl AskedExport {
    /// Просьба, которую ядро ещё проверяет.
    pub(super) fn still_checked() -> Self {
        Self {
            ticket: Ticket::of_tests(None),
            what: What::New,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    New,
    /// Прежнее видео из списка.
    Again(ExportJobId),
}

impl EditorApp {
    /// Открывает окно экспорта с настройками документа и выделенным отрезком.
    pub(super) fn open_export(&mut self) {
        self.keep_voice_take_now();
        // В файл уходит весь проект, а не содержимое составного клипа: длину и отрезок окно
        // должно показать его же.
        self.open_sequence(SequenceId::Root);
        let folder = self
            .save
            .location()
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_owned)
            .or_else(std::env::home_dir)
            .unwrap_or_default();
        self.export_ui.open(
            self.controller.document(),
            OpenedFrom {
                project: self.controller.project_turn(),
                variant: self.controller.variant(),
            },
            // Косая черта в названии проекта не должна превратиться в папку.
            &folder.join(self.state.project_name.trim().replace('/', "-")),
            self.selected_range(),
        );
    }

    /// То же окно для набора видео: по файлу на строку таблицы.
    pub(super) fn open_export_of(&mut self, files: Vec<export_ui::RowFile>) {
        self.open_export();
        self.export_ui.take_rows(files);
    }

    /// Каждый запрос — свой файл. Начинаются либо все, либо ни один.
    pub(super) fn start_export(&mut self, requests: Vec<ExportRequest>) {
        if self.asked_export.is_some() {
            return;
        }
        let document = self.controller.confirmed_document();
        let formats = document.formats();
        let mut frames = requests.iter().filter_map(|request| request.frame);
        if frames.any(|frame| formats.get(frame).is_none()) {
            // Формат удалили, пока окно открыто. Молча вывести вместо него основной кадр — сделать не то, что просили.
            self.export_ui.refuse_gone_frame(document);
            return;
        }
        // Заменить можно только то, что человек видел и на что согласился. Появится файл позже — его не тронут.
        let answer = self.export_ui.answer(Asker::Form);
        let agreed = |file: &std::path::Path| answer.agreed(file);
        let input = ExportInput::of(&requests, self.controller.variant(), agreed);
        if let Some(input) = input {
            self.ask_for_export(What::New, |app| app.controller.order(EXPORT, &input));
        }
    }

    pub(super) fn retry_export(&mut self, export: ExportJobId) {
        if self.asked_export.is_some() {
            return;
        }
        let answer = self.export_ui.answer(Asker::Row(export));
        let agreed = {
            let queue = self.exports.queue();
            let job = queue.jobs().iter().find(|job| job.id() == export);
            job.and_then(|job| answer.agreed(&job.snapshot().request().output))
        };
        let input = RetryInput::of(export, agreed);
        self.ask_for_export(What::Again(export), |app| {
            app.controller.order(RETRY, &input)
        });
    }

    /// Пока прежнюю просьбу ещё составляют, новой не берут: второе нажатие ничего не меняет, иначе тот же ролик заказали бы дважды.
    fn ask_for_export(&mut self, what: What, order: impl FnOnce(&Self) -> Ticket) {
        let ticket = order(self);
        self.asked_export = Some(AskedExport { ticket, what });
    }

    /// Останавливает видео по строке списка. Строка меняется сразу, а работа ядра уходит вместе с ней: ждущей своей очереди для этого не надо.
    fn cancel_export(&self, export: ExportJobId) {
        let job = self.engine_ports.export_job(export);
        #[cfg(test)]
        self.controller.note_stop();
        self.exports.queue().cancel(export);
        if let Some(job) = job {
            self.controller.cancel_job(job);
        }
    }

    /// Есть ли видео, которые ещё ждут, пишутся или только заказаны: серию проверяют на диске, и в списке её ещё нет.
    pub(super) fn has_exports(&self) -> bool {
        self.asked_export.is_some() || self.exports.queue().has_work()
    }

    /// Человек решил закрыть окно, не дожидаясь: ни одно видео его не переживёт. Заказ, который ещё проверяют, в список уже не ляжет.
    pub(super) fn cancel_every_export(&mut self) {
        if let Some(asked) = self.asked_export.take() {
            self.controller.stop_work(&asked.ticket);
        }
        let unfinished: Vec<ExportJobId> = {
            let queue = self.exports.queue();
            let jobs = queue
                .jobs()
                .iter()
                .filter(|job| job.phase().is_unfinished());
            jobs.map(|job| job.id()).collect()
        };
        for export in unfinished {
            self.cancel_export(export);
        }
    }

    /// Раз в кадр: приняли ли просьбу и что успело кончиться.
    pub(super) fn follow_exports(&mut self) {
        self.follow_asked_export();
        let news = self.exports.queue().take_news();
        let has_news = !news.is_empty();
        for (export, news) in news {
            self.exports_report.add(export, news);
        }
        if has_news {
            self.tell_exports();
        }
        let in_sight = self.export_ui.in_sight().to_vec();
        if !in_sight.is_empty() {
            self.exports_report.saw_the_list();
        }
        for export in in_sight {
            self.exports_report.saw(export);
            self.exports.queue().saw(export);
        }
        if !self.exports_report.waits_for_person() {
            // Дальше это обычное сообщение: оно погаснет само.
            self.state.exports_told = None;
        } else if self.state.last_notice.is_none() {
            // Строку закрыло другое сообщение, и оно погасло.
            self.tell_exports();
        }
    }

    /// Рассказывает обо всём, чего человек ещё не видел. Ждать его или погаснуть, решает сам итог.
    fn tell_exports(&mut self) {
        let Some(told) = self.exports_report.told() else {
            return;
        };
        match told.detail {
            Some(detail) => self.state.notify_with(told.line.clone(), detail),
            None => self.state.notify(told.line.clone()),
        }
        let waits = self.exports_report.waits_for_person();
        self.state.exports_told = waits.then_some(told.line);
    }

    fn follow_asked_export(&mut self) {
        let Some(AskedExport { ticket, what }) = &self.asked_export else {
            return;
        };
        let (what, state) = (*what, self.controller.work_state(ticket));
        // Принятая работа могла уже и кончиться: чем, скажет список.
        if ticket.is_placed() {
            self.asked_export = None;
            self.export_ui.accept();
            if what == What::New {
                self.state.notify("Export started.");
            }
            return;
        }
        if let JobState::Failed { refusal } = state {
            self.asked_export = None;
            self.explain_refused_export(&refusal, what);
        }
    }

    fn explain_refused_export(&mut self, refusal: &Refusal, what: What) {
        #[cfg(test)]
        {
            self.last_refusal = refusal.reason.as_deref().map(str::to_owned);
        }
        match (why_not_started(refusal), what) {
            (Some(error @ ExportValidationError::PlaceTaken), what) => {
                let places = taken_files(refusal);
                let asker = match what {
                    What::New => Asker::Form,
                    What::Again(export) => Asker::Row(export),
                };
                if places.is_empty() {
                    // Имя занимает не файл: заменять нечего.
                    self.export_ui.refuse(error);
                } else {
                    self.export_ui.ask_to_replace(asker, places);
                }
            }
            (Some(ExportValidationError::AlreadyExporting), What::New) => {
                self.export_ui.refuse_same_files(&named_files(refusal));
            }
            (Some(error), _) => self.export_ui.refuse(error),
            (None, _) => {
                let lost = match refusal.reason.as_deref() {
                    Some(reasons::EXPORT_LOST_FILES) => self.lost_names(refusal),
                    _ => Vec::new(),
                };
                let text = if lost.is_empty() {
                    self.controller.refusal_text(refusal)
                } else {
                    notices::missing_files_text(&lost)
                };
                self.export_ui.refuse_because(text);
            }
        }
    }

    /// Имена потерянных файлов: в отказе только номера.
    fn lost_names(&self, refusal: &Refusal) -> Vec<String> {
        let document = self.controller.stored_document();
        let mut names = Vec::new();
        for media in document.media_sources() {
            let own = media.id().name();
            let is_lost = texts_in(refusal, "media").any(|lost| lost == own);
            if is_lost && !names.iter().any(|own| own == media.name()) {
                names.push(media.name().to_owned());
            }
        }
        names
    }

    // Рисуем export modal после всех обычных панелей и исполняем собранные typed intents.
    pub(super) fn show_export_dialog(&mut self, ui: &mut egui::Ui) {
        // Разделяем владельцев: modal видит документ и очереди только на чтение, а draft меняет сам.
        let actions = {
            let Self {
                export_ui,
                config,
                controller,
                exports,
                imports,
                ..
            } = self;
            let view = export_ui::ExportUiView {
                project: controller.document(),
                exports: &exports.queue(),
                imports,
            };
            deed::in_panel(ui, ("export", None), |ui| {
                export_ui::show(ui, export_ui, config, view)
            })
        };
        self.apply_export_actions(actions);
    }

    // Исполняем действия modal: UI не получает mutable Project и не вызывает provider напрямую.
    pub(super) fn apply_export_actions(&mut self, actions: Vec<ExportUiAction>) {
        for action in actions {
            match action {
                ExportUiAction::Start(request) => self.start_export(request),
                ExportUiAction::ChooseFile { suggested } => {
                    self.ask_for_file(FilePurpose::ExportVideo { suggested });
                }
                ExportUiAction::ChooseFolder => self.ask_for_file(FilePurpose::ExportFolder),
                ExportUiAction::RetryExport(id) => self.retry_export(id),
                ExportUiAction::CancelExport(id) => self.cancel_export(id),
                // Import пользуется тем же task list, но его lifecycle остаётся владельцем ImportQueue.
                ExportUiAction::CancelImport(import) => {
                    self.apply_library_actions(vec![LibraryAction::CancelImport { import }]);
                }
                ExportUiAction::RetryImport(import) => {
                    self.apply_library_actions(vec![LibraryAction::RetryImport { import }]);
                }
            }
        }
    }
}

/// Занятые имена и то, что под ними лежит.
fn taken_files(refusal: &Refusal) -> Vec<Taken> {
    let lies = refusal.details.get("lies").cloned();
    let lies: Vec<FileView> = lies
        .and_then(|own| serde_json::from_value(own).ok())
        .unwrap_or_default();
    named_files(refusal).into_iter().zip(lies).collect()
}

/// Файлы, из-за которых отказали: так, как их назвало само окно.
fn named_files(refusal: &Refusal) -> Vec<PathBuf> {
    texts_in(refusal, "files").map(PathBuf::from).collect()
}

fn texts_in<'a>(refusal: &'a Refusal, detail: &str) -> impl Iterator<Item = &'a str> {
    let list = refusal.details.get(detail).and_then(Value::as_array);
    list.into_iter().flatten().filter_map(Value::as_str)
}

/// Экспорт в проверках окна: пишет его управляемый исполнитель, а всё остальное — настоящее, вместе с потоком экспорта.
#[cfg(test)]
impl EditorApp {
    /// Готовит окно к экспорту: файлы монтажа на месте, и заказы есть кому нести. Потерянный файл остановил бы заказ раньше исполнителя, а у
    /// набора проверки файлов нет вовсе.
    pub(super) fn gets_ready_to_export(&mut self) {
        use crate::{
            editor::DocumentOrigin, engine::ports::exports::OwnerReads,
            project_file::unresolved_sources, test_support::DirectEdits as _,
        };
        let mut document = self.controller.confirmed_document().clone();
        let lost = unresolved_sources(&document);
        if !lost.is_empty() {
            for media in lost {
                let present = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
                document.relink_media_source(media, present).unwrap();
            }
            self.replace_document(document, DocumentOrigin::New);
        }
        let host = self.controller.host().clone();
        let owner = OwnerReads::TheList;
        self.engine_ports.carry_exports(&host, owner).unwrap();
    }

    /// Ждёт, пока на просьбу ответят, а сказанное исполнителем дойдёт до списка. Кадров окно за это время не рисует: экспорту они не нужны.
    pub(super) fn waits_for_exports(&self) {
        use std::time::{Duration, Instant};
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.exports_are_quiet() {
            assert!(Instant::now() < deadline, "экспорт не отвечает");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn exports_are_quiet(&self) -> bool {
        use crate::export::ExportPhase;
        let is_answered = self.asked_export.as_ref().is_none_or(|own| {
            own.ticket.is_placed() || self.controller.work_state(&own.ticket).is_over()
        });
        // Слова исполнителя разбирают под этим же замком: услышано — значит, и записано.
        let queue = self.exports.queue();
        let is_written = |phase: &ExportPhase| {
            matches!(phase, ExportPhase::Running { .. } | ExportPhase::Cancelling)
        };
        let is_going = queue.jobs().iter().any(|job| is_written(job.phase()));
        is_answered && self.fake_exports.is_heard() && (is_going || !queue.has_work())
    }
}
