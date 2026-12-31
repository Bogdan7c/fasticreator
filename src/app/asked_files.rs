//! Файлы, которые человек ввозит или даёт прежней вещи: у каждого свой конец, и о каждом говорят отдельно.
//!
//! Читают их и правят документ службы ([`pages`](crate::session::services::media::pages)). Здесь — что сказать и что выбрать, когда файл лёг или не лёг.
use super::{
    EditorApp,
    asked_works::{AskedFor, Ending},
    file_requests::AskedIn,
};
use crate::{
    session::services::media::{
        FilesInput,
        pages::{drawings, tables},
    },
    ui::notices,
};
use kernel::reasons;
use protocol::{JobState, Refusal, RefusalCode, Value, VariantId};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Чем станут ввезённые файлы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Imported {
    Drawings,
    Tables,
}

impl Imported {
    const fn action(self) -> &'static str {
        match self {
            Self::Drawings => drawings::IMPORT,
            Self::Tables => tables::IMPORT,
        }
    }
}

/// Файлы одной просьбы.
#[derive(Debug)]
pub(super) struct AskedFiles {
    kind: Imported,
    asked: AskedIn,
    /// На месте каждого, о чьём конце уже сказано, — пусто.
    files: Vec<Option<PathBuf>>,
    /// Скольких концов уже дождались.
    over: usize,
}

impl AskedFiles {
    pub(super) const fn count(&self) -> usize {
        self.files.len()
    }

    /// Файлы, которые кончились с прошлого раза, когда их было меньше. О том, как дела у каждого, спрашивают, только если есть о чём.
    pub(super) fn newly_over(
        &mut self,
        over: usize,
        states: impl FnOnce(usize) -> Vec<JobState>,
    ) -> Vec<(PathBuf, JobState)> {
        if over <= self.over {
            return Vec::new();
        }
        self.over = over;
        let states = states(self.files.len());
        let ended = self.files.iter_mut().zip(states);
        let ended = ended.filter(|(_, state)| state.is_over());
        let ended = ended.filter_map(|(file, state)| Some((file.take()?, state)));
        ended.collect()
    }

    pub(super) const fn place(&self) -> (Imported, AskedIn) {
        (self.kind, self.asked)
    }
}

/// Другой файл для прежней вещи.
#[derive(Debug)]
pub(super) struct OtherFile {
    file: PathBuf,
    variant: VariantId,
}

fn written(file: &Path) -> String {
    file.to_string_lossy().into_owned()
}

impl EditorApp {
    /// Просит ввезти файлы одной просьбой, сколько бы их ни было.
    pub(super) fn ask_to_import(&mut self, kind: Imported, files: Vec<PathBuf>, asked: AskedIn) {
        if files.is_empty() {
            return;
        }
        let paths = files.iter().map(|file| written(file)).collect();
        let input = FilesInput::of(paths, asked.variant);
        let files = AskedFiles {
            kind,
            asked,
            files: files.into_iter().map(Some).collect(),
            over: 0,
        };
        self.ask_work(kind.action(), &input, AskedFor::Files(files));
    }

    /// Просит дать вещи открытой ветки другой файл. `input` собирает просьбу из пути и ветки.
    pub(super) fn ask_for_other_file<Input: Serialize>(
        &mut self,
        action: &str,
        file: &Path,
        input: impl FnOnce(String, VariantId) -> Input,
    ) {
        let variant = self.controller.variant();
        let what = AskedFor::OtherFile(OtherFile {
            file: file.to_owned(),
            variant,
        });
        self.ask_work(action, &input(written(file), variant), what);
    }

    /// Один из ввезённых файлов лёг или не лёг.
    pub(super) fn end_file(
        &mut self,
        (kind, asked): (Imported, AskedIn),
        file: &Path,
        ending: Ending,
    ) {
        let told = self.told_of_file(file, asked.variant, ending);
        let Some(told) = told.filter(|_| asked.variant == self.controller.variant()) else {
            return;
        };
        match kind {
            Imported::Drawings => self.show_new_drawing(file, asked.turn, &told),
            Imported::Tables => self.show_new_file_of_table(asked.turn, &told),
        }
    }

    /// Прежняя вещь взята из другого файла или так и осталась прежней. Чем она стала, расскажет тот, кто слушает готовое.
    pub(super) fn end_other_file(&mut self, order: &OtherFile, ending: Ending) {
        let _told = self.told_of_file(&order.file, order.variant, ending);
    }

    /// Рассказ о файле, который лёг в проект. `None` — не лёг, и человеку уже сказано почему. О файле, который просили для прежнего проекта, молчат: в новом до него
    /// никому нет дела.
    fn told_of_file(&mut self, file: &Path, variant: VariantId, ending: Ending) -> Option<Value> {
        if !ending.is_same_project {
            return None;
        }
        let refusal = match ending.state {
            JobState::Done { result } => {
                if variant != self.controller.variant() {
                    self.tell_landed_elsewhere(file, variant);
                }
                return result;
            }
            JobState::Failed { refusal } => refusal,
            JobState::Outdated => {
                // Пока файл читали, убрали ветку или саму вещь, для которой его просили.
                let mut variants = self.controller.variants().iter();
                let gone = Refusal::new(RefusalCode::NotFound);
                if variants.any(|own| own.id == variant) {
                    gone.because(reasons::MEDIA_NOT_WANTED)
                } else {
                    gone.because(reasons::VARIANT_NOT_FOUND)
                }
            }
            // Остановил сам человек.
            _ => return None,
        };
        self.state
            .notify(notices::not_imported_text(file, &refusal));
        None
    }
}
