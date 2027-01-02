//! Чёрный ящик глазами программы: берёт настройки у `workspace`, исполняет просьбы страницы и сообщает об
//! отчётах. Самим рекордером владеет [`crate::black_box`].

use super::{EditorApp, file_dialogs::FilePurpose};
use crate::{
    black_box::{BlackBox, CaptureWish, FragmentId, ReportDraft, ReportNews, Settings},
    state::settings_window::SettingsPage,
    ui::settings::diagnostics::{DiagnosticsAction, DiagnosticsView, ReportView, words},
    workspace::{BlackBoxSettings, WorkspaceStore, usual_diagnostics_folder},
};
use std::{
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Папка журнала внутри выбранной человеком. Не настройка: папку выбирают целиком, а имя внутри неё только отделяет
/// файлы журнала от чужих.
const CHOSEN_FOLDER: &str = "fasticreator-diagnostics";
/// Имя, которое диалог предлагает отчёту: его меняет человек.
const REPORT_NAME: &str = "Fasticreator report";

/// Заводит журнал всей программы по настройкам из файла. Зовут раньше движка и видеокарты: всё, что
/// случится при их запуске, уже записано. Непринятый файл настроек даёт значения по умолчанию — о нём скажет
/// окно, когда прочитает файл само.
pub(crate) fn start_black_box(workspace_path: Option<&Path>) -> BlackBox {
    BlackBox::start(black_box_settings(workspace_path))
}

/// Настройки из файла для тех, у кого окна нет или ещё нет.
pub(crate) fn black_box_settings(workspace_path: Option<&Path>) -> Settings {
    let store = workspace_path.map_or_else(WorkspaceStore::from_system, |path| {
        WorkspaceStore::at(path.to_owned())
    });
    recorder_settings(&store.load().contents.settings.black_box)
}

/// Настройки рекордера по настройкам окна.
pub(super) fn recorder_settings(settings: &BlackBoxSettings) -> Settings {
    settings.recorder(usual_diagnostics_folder())
}

/// Отчёт, которым занят человек. Он один: пока выбирают состав второго, первый некому досмотреть.
#[derive(Debug, Default)]
pub(super) enum ReportDesk {
    #[default]
    Empty,
    /// Состав собирают в фоне.
    Preparing(FragmentId),
    /// Человек ставит и снимает галочки.
    Choosing(Box<ReportDraft>),
    Saving(FragmentId),
}

impl ReportDesk {
    fn view(&self) -> ReportView {
        match self {
            Self::Empty => ReportView::None,
            Self::Preparing(incident) => ReportView::Preparing(*incident),
            Self::Choosing(draft) => ReportView::Choosing(Box::new((&**draft).into())),
            Self::Saving(incident) => ReportView::Saving(*incident),
        }
    }
}

impl EditorApp {
    /// Забирает готовое у чёрного ящика: итог записи отчёта виден и после закрытия настроек.
    pub(super) fn follow_black_box(&mut self, context: &egui::Context) {
        // Диалог ответил вне кадра настроек: его папка идёт общим входом здесь.
        if let Some(folder) = self.picked_diagnostics_folder.take() {
            self.change_settings(|own| own.black_box.disk.folder = Some(folder));
        }
        if let Some(news) = self.black_box.poll() {
            self.hear_about_report(news);
        }
        self.state.is_recording_deeply = self.black_box.is_recording_deeply();
        if self.black_box.is_busy_with_report() {
            context.request_repaint_after(self.config.background.diagnostics_interval);
        }
    }

    fn hear_about_report(&mut self, news: ReportNews) {
        self.report = match news {
            // Пока отчёт собирали, от него могли отказаться.
            ReportNews::Prepared(draft) => match self.report {
                ReportDesk::Preparing(incident) if incident == draft.incident() => {
                    ReportDesk::Choosing(draft)
                }
                _ => ReportDesk::Empty,
            },
            ReportNews::Saved(path) => {
                self.state.notify(words::report_saved(&path));
                ReportDesk::Empty
            }
            ReportNews::Refused(refusal, draft) => {
                self.state.notify(words::report_refusal(&refusal));
                draft.map_or(ReportDesk::Empty, ReportDesk::Choosing)
            }
        };
    }

    /// Всё, что показывает страница. Рассказы разбираются в фоне: здесь только то, что уже готово.
    pub(super) fn diagnostics_view(&mut self, context: &egui::Context) -> DiagnosticsView {
        // Страница показывает, как идёт запись прямо сейчас.
        context.request_repaint_after(self.config.background.diagnostics_interval);
        let status = self.black_box.status();
        let incidents = status
            .as_ref()
            .map(|status| self.black_box.incidents(status))
            .unwrap_or_default();
        DiagnosticsView {
            broken: self.black_box.broken().cloned(),
            status,
            incidents,
            opened: self.black_box.opened().cloned(),
            captures: self.black_box.captures().status(),
            report: self.report.view(),
            waits_for_restart: self.black_box.waits_for_restart(),
            was_corrected: !self.black_box.corrections().is_empty(),
            folder: recorder_settings(&self.workspace.settings().black_box)
                .disk
                .folder,
        }
    }

    pub(super) fn apply_diagnostics(&mut self, action: DiagnosticsAction) {
        match action {
            DiagnosticsAction::KeepLast => {
                let length = self.workspace.settings().black_box.keep_last();
                if let Err(refusal) = self.black_box.keep_last(length) {
                    self.state.notify(words::pin_refusal(refusal));
                }
            }
            DiagnosticsAction::Forget(id) => self.black_box.forget(id),
            DiagnosticsAction::ForgetEarlier(name) => self.black_box.forget_kept_before(&name),
            DiagnosticsAction::Open(id) => self.black_box.open_incident(id),
            DiagnosticsAction::Close => self.black_box.close_incident(),
            DiagnosticsAction::CaptureNow => self.capture_now(),
            DiagnosticsAction::ClearDisk => {
                let notice = words::clearing(self.black_box.clear_disk());
                self.state.notify(notice);
            }
            DiagnosticsAction::PrepareReport(id) => self.prepare_report(id),
            DiagnosticsAction::ChoosePiece(item, choice) => {
                if let ReportDesk::Choosing(draft) = &mut self.report {
                    draft.choose(item, choice);
                }
            }
            DiagnosticsAction::ChooseReportPlace => self.ask_where_to_save_report(),
            DiagnosticsAction::DropReport => self.report = ReportDesk::Empty,
            DiagnosticsAction::ChooseFolder => self.ask_for_file(FilePurpose::DiagnosticsFolder),
            DiagnosticsAction::ShowFolder(folder) => {
                let refusal = |_: &Path, error: &io::Error| words::folder_not_opened(error);
                self.show_folder_telling(&folder, refusal, Box::new(|| {}));
            }
        }
    }

    /// Страница, где глубокую запись убавляют: туда ведёт знак внизу окна.
    pub(super) fn open_diagnostics(&mut self) {
        self.state.settings.page = SettingsPage::Diagnostics;
        self.open_settings();
    }

    /// Снимает кадр изнутри по просьбе человека. Захват от этого не остаётся включённым.
    fn capture_now(&mut self) {
        let captures = self.black_box.captures();
        let asked = captures.ask(&CaptureWish::default());
        #[cfg(test)]
        super::reached::note_about("diagnostics.capture", [], super::reached::End::of(&asked));
        if let Err(refusal) = asked {
            self.state.notify(words::pin_refusal(refusal));
        }
    }

    /// Собирает состав отчёта. Рассказ в нём — теми же словами, что и строка страницы.
    fn prepare_report(&mut self, id: FragmentId) {
        let status = self.black_box.status();
        let incidents = status.map(|status| self.black_box.incidents(&status));
        let incident = incidents
            .into_iter()
            .flatten()
            .find(|incident| incident.id == id);
        // Происшествия уже нет — не будет и отчёта, об этом скажет ответ.
        let story = incident.map(|incident| words::report_story(&incident, SystemTime::now()));
        self.black_box.prepare_report(id, story.unwrap_or_default());
        self.report = ReportDesk::Preparing(id);
    }

    /// Место названо, состав выбран: отчёт пишут ровно таким.
    pub(super) fn save_diagnostics_report(&mut self, target: &Path) {
        self.report = match std::mem::take(&mut self.report) {
            ReportDesk::Choosing(draft) => {
                #[cfg(test)]
                super::reached::note("diagnostics.save_report");
                let incident = draft.incident();
                self.black_box.save_report(draft, target.to_owned());
                ReportDesk::Saving(incident)
            }
            other => other,
        };
    }

    pub(super) fn choose_diagnostics_folder(&mut self, chosen: &Path) {
        let is_ours = chosen.file_name().is_some_and(|name| name == CHOSEN_FOLDER);
        let folder = if is_ours {
            chosen.to_owned()
        } else {
            chosen.join(CHOSEN_FOLDER)
        };
        self.picked_diagnostics_folder = Some(folder);
    }

    fn ask_where_to_save_report(&mut self) {
        let beside_project = self.save.location().and_then(Path::parent);
        let name = PathBuf::from(REPORT_NAME);
        let suggested = beside_project.map_or(name.clone(), |folder| folder.join(name));
        self.ask_for_file(FilePurpose::SaveReport { suggested });
    }
}
