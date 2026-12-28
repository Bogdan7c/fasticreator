//! Открытие проекта из `Open recent`.
//!
//! Открывается проект той же дорогой, что File → Open, с тем же вопросом о несохранённом. Разница
//! одна: когда эта дорога доходит до диалога выбора файла, ответ уже известен.

use super::picker::{DrawingChoice, FilePicker};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Проект, выбранный в меню и ещё не отданный диалогу. Диалог отвечает из своего потока.
#[derive(Clone, Default)]
struct Chosen(Arc<Mutex<Option<PathBuf>>>);

impl Chosen {
    fn set(&self, path: Option<PathBuf>) {
        // Отравленный замок хранит целое значение: писать в него по-прежнему можно.
        *self.0.lock().unwrap_or_else(|broken| broken.into_inner()) = path;
    }

    fn take(&self) -> Option<PathBuf> {
        self.0
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
            .take()
    }
}

#[derive(Default)]
pub(super) struct RecentDesk {
    chosen: Chosen,
}

impl RecentDesk {
    /// Диалог выбора файла, который знает про выбранное в меню. Им оборачивают каждый диалог окна.
    pub(super) fn picker(&self, inner: Box<dyn FilePicker>) -> Box<dyn FilePicker> {
        Box::new(AnsweringPicker {
            inner,
            chosen: self.chosen.clone(),
        })
    }

    /// Следующий вопрос «какой проект открыть» получит этот файл.
    pub(super) fn choose(&self, path: PathBuf) {
        self.chosen.set(Some(path));
    }

    /// Выбор отменён: человек открывает или создаёт другое.
    pub(super) fn forget_choice(&self) {
        self.chosen.set(None);
    }
}

struct AnsweringPicker {
    inner: Box<dyn FilePicker>,
    chosen: Chosen,
}

impl FilePicker for AnsweringPicker {
    fn waits_for_human(&self) -> bool {
        self.inner.waits_for_human()
    }

    fn pick_project_to_open(&self) -> Option<PathBuf> {
        self.chosen
            .take()
            .or_else(|| self.inner.pick_project_to_open())
    }

    fn pick_project_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        self.inner.pick_project_to_save(suggested)
    }

    fn pick_media_files(&self) -> Vec<PathBuf> {
        self.inner.pick_media_files()
    }

    fn pick_lut_file(&self) -> Option<PathBuf> {
        self.inner.pick_lut_file()
    }

    fn pick_font_file(&self) -> Option<PathBuf> {
        self.inner.pick_font_file()
    }

    fn pick_video_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        self.inner.pick_video_to_save(suggested)
    }

    fn pick_subtitles_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        self.inner.pick_subtitles_to_save(suggested)
    }

    fn pick_report_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        self.inner.pick_report_to_save(suggested)
    }

    fn pick_drawings(&self, choice: DrawingChoice) -> Vec<PathBuf> {
        self.inner.pick_drawings(choice)
    }

    fn pick_table_file(&self) -> Option<PathBuf> {
        self.inner.pick_table_file()
    }

    fn pick_folder(&self) -> Option<PathBuf> {
        self.inner.pick_folder()
    }
}
