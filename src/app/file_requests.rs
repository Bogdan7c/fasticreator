//! Файлы, которые выбирает человек: материал, замена потерянного источника, таблица цвета
//! и место для готового видео. Диалог отвечает не сразу, поэтому просьба и ответ разделены.
use super::asked_files::AskedFile;
use super::file_dialogs::FilePurpose;
use super::{EditorApp, split_media_paths};
use crate::drawings::is_drawing;
use crate::engine::ports::exports::FileView;
use crate::library::CardKey;
use crate::model::project::Place;
use crate::state::{client_view::Seat, last_choice::ChoiceTurn};
use crate::ui::variants::{MAIN, name_of};
use crate::ui::{confirm, notices};
use protocol::VariantId;
use sheets::{is_table, is_workbook};
use std::path::{Path, PathBuf};
use template_file::is_template;

const DROP_HINT_INSET: f32 = 10.0;
const DROP_HINT_RADIUS: f32 = 8.0;

/// Где просили прочитать файл. Пока его читают, могут открыть другую ветку: прочитанное достаётся той, где о нём просили.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AskedIn {
    pub(super) variant: VariantId,
    /// На каком ходу выбора просили. `None` — прочитанное нужно другой вещи, и выбранным оно не станет.
    pub(super) turn: Option<ChoiceTurn>,
}

/// Куда человек ввозит файл.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UseOf {
    /// В библиотеку: дальше Delete о нём.
    Library,
    /// Внутрь другой вещи: картинка частиц, картинка строки таблицы. Выбрана по-прежнему она.
    AnotherThing,
}

impl EditorApp {
    /// Просьба из открытой ветки.
    pub(super) fn asked_here(&self, use_of: UseOf) -> AskedIn {
        AskedIn {
            variant: self.controller.variant(),
            turn: (use_of == UseOf::Library).then(|| self.state.choice_turn()),
        }
    }

    /// Откуда править проект ветки. Таблицы и рисунки у неё одни на все монтажи, поэтому в неоткрытой годится главный.
    pub(super) fn seat_in(&self, variant: VariantId) -> Seat {
        let here = self.controller.seat();
        if here.variant == variant {
            return here;
        }
        Seat {
            variant,
            place: Place::MAIN,
        }
    }

    /// Прочитанное легло в ветку, которой на экране нет: без слов человек решил бы, что файл пропал.
    pub(super) fn tell_landed_elsewhere(&mut self, file: &Path, variant: VariantId) {
        let mut variants = self.controller.variants().iter();
        let own = variants.find(|own| own.id == variant);
        let name = own.map_or(MAIN, name_of);
        self.state.notify(notices::landed_in_variant(file, name));
    }

    pub(super) fn ask_for_file(&mut self, purpose: FilePurpose) {
        self.save.ask_for_file(purpose);
        self.follow_picked_files();
    }

    /// Разбирает готовый ответ диалога. Закрытый диалог ничего не меняет.
    pub(super) fn follow_picked_files(&mut self) {
        let Some(answer) = self.save.take_picked() else {
            return;
        };
        let Some(first) = answer.files.first() else {
            return;
        };
        match answer.purpose {
            FilePurpose::ImportMedia => self.import_files(&answer.files),
            FilePurpose::ImportDrawing => self.import_files(&answer.files),
            FilePurpose::RelinkDrawing(compound) => self.relink_drawing(compound, first),
            FilePurpose::RelinkTable(table) => self.relink_table(table, first),
            FilePurpose::RelinkMedia(media) => self.request_relink(media, first),
            FilePurpose::Lut(destination) => {
                self.add_lut(destination, first.clone());
            }
            FilePurpose::Font(target) => self.import_font(target, first),
            FilePurpose::ExportVideo { .. } => self.take_export_file(first, answer.video_lies),
            FilePurpose::ExportFolder => self.export_ui.set_folder(first),
            FilePurpose::RowPicture { cell } => self.locate_row_picture(cell, first.clone()),
            FilePurpose::ParticlePicture(_) if is_drawing(first) => {
                // Рисунок становится графикой, а графику частицы берут с таймлайна.
                self.bring_files(&answer.files, UseOf::AnotherThing);
                self.state.notify(notices::DRAWING_FOR_PARTICLES);
            }
            FilePurpose::ParticlePicture(clip) => self.import_particle_picture(clip, first),
            FilePurpose::ExportEffect { id, files } => self.export_effect(id, files, first),
            FilePurpose::CacheFolder => {
                if let Some(corner) = answer.cache_corner {
                    self.choose_cache_folder(corner);
                }
            }
            FilePurpose::ExportSubtitles { .. } => self.save_subtitles(first, answer.lies),
            FilePurpose::DiagnosticsFolder => self.choose_diagnostics_folder(first),
            FilePurpose::DoorFolder(connector) => self.open_folder_to(&connector, first),
            FilePurpose::SaveReport { .. } => self.save_diagnostics_report(first),
            // Файлы проекта разбирает сам поток записи.
            FilePurpose::OpenProject | FilePurpose::SaveProject { .. } => {}
        }
    }

    /// Системное окно спрашивает о замене, только если файл уже есть. Имя было свободным — соглашаться было не на что: появится
    /// там чужой файл до нажатия Export, о нём спросят отдельно.
    fn take_export_file(&mut self, file: &Path, lies: Option<FileView>) {
        self.export_ui.set_output(file);
        if let Some(lies) = lies {
            self.export_ui.agree_to_replace(file, lies);
        }
    }

    /// Ставит файлы в очередь импорта. Диалог и перетаскивание приходят сюда одним путём.
    /// Объяснение непригодных путей идёт последним: иначе его затёрла бы заметка об очереди.
    pub(super) fn import_files(&mut self, files: &[PathBuf]) {
        self.bring_files(files, UseOf::Library);
    }

    pub(super) fn bring_files(&mut self, files: &[PathBuf], use_of: UseOf) {
        let (templates, files): (Vec<_>, Vec<_>) =
            files.iter().cloned().partition(|file| is_template(file));
        self.import_templates(templates);
        // Совет о книге дают сразу: читать её незачем.
        let (books, files): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|file| is_workbook(file));
        // Рисунок становится графикой, а таблица — таблицей: карточек, которые ждут материала, у них не бывает.
        let (pages, files): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|file| is_drawing(file) || is_table(file));
        let pages = pages.into_iter().map(AskedFile::without_card).collect();
        self.ask_to_import(pages, None, self.asked_here(use_of));
        let paths = files
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let (paths, rejected) = split_media_paths(paths);
        if !paths.is_empty()
            && let Some(newest) = self.enqueue_imports(&paths)
            && use_of == UseOf::Library
        {
            // Ввоз начал человек: дальше Delete — о новом файле, а не о том, что выбрали до него.
            self.state.choose_card(CardKey::Import(newest));
        }
        self.report_rejected_paths(rejected);
        for book in books {
            self.state.notify(notices::workbook(&book));
        }
    }

    /// Подсказка поверх окна, пока над ним держат файлы: видно, что их примут и куда.
    pub(super) fn show_drop_hint(&self, ui: &egui::Ui) {
        if ui.input(|input| input.raw.hovered_files.is_empty()) {
            return;
        }
        let theme = &self.config.theme;
        let area = ui.ctx().content_rect();
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("file_drop_hint"));
        let painter = ui.ctx().layer_painter(layer);
        painter.rect_filled(area, 0.0, theme.backdrop);
        painter.rect_stroke(
            area.shrink(DROP_HINT_INSET),
            DROP_HINT_RADIUS,
            egui::Stroke::new(2.0, theme.accent),
            egui::StrokeKind::Inside,
        );
        painter.text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            notices::DROP_HINT,
            egui::FontId::proportional(20.0),
            theme.text_primary,
        );
    }

    /// Пока открыт системный диалог, окно затемнено: правки под ним не начать, но картинка
    /// и звук идут дальше. Кнопка спасает от диалога, который завис или потерялся.
    pub(super) fn show_dialog_wait(&mut self, ui: &mut egui::Ui) {
        if !self.save.dialog_open() {
            return;
        }
        if confirm::show_file_dialog_wait(ui, &self.config) {
            self.save.give_up_on_dialog();
        }
        ui.ctx()
            .request_repaint_after(self.config.background.poll_interval);
    }

    /// Пока читают открываемый проект, править нечего. Обычно это мгновение, и говорят о нём, только когда оно затянулось: иначе окно
    /// мигало бы вопросом при каждом открытии.
    pub(super) fn show_opening(&mut self, ui: &mut egui::Ui) {
        let Some(opening) = self.save.opening() else {
            return;
        };
        if opening.since.elapsed() < self.config.layout.works.appears_after {
            confirm::hold_input(ui);
            return;
        }
        let name = opening.path.file_name().unwrap_or(opening.path.as_os_str());
        let name = name.to_string_lossy().into_owned();
        if confirm::show_opening(ui, &self.config, &name) {
            self.save.stop_opening(&mut self.save_events);
        }
    }
}
