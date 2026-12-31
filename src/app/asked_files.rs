//! Файлы, которые человек ввозит или даёт прежней вещи: у каждого свой конец, и о каждом говорят отдельно.
//!
//! Читает их и правит документ служба `media.import`, а чем файл станет, решает она же. Здесь — карточки, пока файл не лёг, и что сказать и выбрать потом.
use super::{
    EditorApp,
    asked_works::{AskedFor, Ending},
    file_requests::AskedIn,
};
use crate::{
    library::{CardKey, ImportId, ImportJob},
    media::{MediaFailure, MediaPath},
    model::ids::{ClipId, MediaId},
    session::services::media::{
        import::{IMPORT, MediaImportInput, media_in},
        pages::{CHANGED, drawings::GRAPHIC},
    },
    ui::notices,
};
use kernel::reasons;
use protocol::{JobState, Refusal, RefusalCode, Value, VariantId};
use serde::Serialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// О стольких файлах просьбы спрашивают за кадр. Начинают их по порядку, а рук у службы меньше, поэтому дальше этих ни один не ушёл.
const LOOKED_AT_ONCE: usize = 16;

/// Файлы одной просьбы.
#[derive(Debug)]
pub(super) struct AskedFiles {
    asked: AskedIn,
    /// На месте каждого, о чьём конце уже сказано, — пусто.
    files: Vec<Option<PathBuf>>,
    /// От каких человек отказался раньше, чем просьба стала работами.
    unwanted: BTreeSet<usize>,
}

impl AskedFiles {
    /// Файлы, о которых ещё есть что узнать, от первого.
    pub(super) fn left(&self, is_over: bool) -> Vec<usize> {
        let left = self.files.iter().enumerate();
        let left = left.filter_map(|(at, file)| file.as_ref().map(|_| at));
        let most = if is_over { usize::MAX } else { LOOKED_AT_ONCE };
        left.take(most).collect()
    }

    fn place_of(&self, file: &Path) -> Option<usize> {
        let mut files = self.files.iter();
        files.position(|own| own.as_deref() == Some(file))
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

/// Чем неудача выглядит на карточке.
fn failure_of(refusal: &Refusal) -> MediaFailure {
    match refusal.reason.as_deref() {
        Some(reasons::MEDIA_FILE_MISSING) => MediaFailure::SourceMissing,
        Some(
            reasons::MEDIA_FILE_UNREADABLE
            | reasons::MEDIA_FILE_CHANGED
            | reasons::MEDIA_FILE_CLOSED
            | reasons::MEDIA_NOT_A_FILE,
        ) => MediaFailure::DecodeFailed,
        // Не взялись или не справились: сам файл тут ни при чём.
        _ => MediaFailure::ProviderUnavailable,
    }
}

/// Файла нет или он испорчен: об этом говорит и сама карточка. Остальное ей не вместить.
fn is_about_content(refusal: &Refusal) -> bool {
    matches!(
        refusal.reason.as_deref(),
        Some(reasons::MEDIA_FILE_MISSING | reasons::MEDIA_FILE_UNREADABLE)
    )
}

impl EditorApp {
    /// Просит ввезти файлы одной просьбой, сколько бы их ни было. `particles` — клип частиц, которому картинка нужна сразу.
    pub(super) fn ask_to_import(
        &mut self,
        files: Vec<PathBuf>,
        particles: Option<ClipId>,
        asked: AskedIn,
    ) {
        if files.is_empty() {
            return;
        }
        let paths = files.iter().map(|file| written(file)).collect();
        let input = MediaImportInput::of(paths, particles, asked.variant);
        let files = AskedFiles {
            asked,
            files: files.into_iter().map(Some).collect(),
            unwanted: BTreeSet::new(),
        };
        self.ask_work(IMPORT, &input, AskedFor::Files(files));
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

    /// Заводит карточки и просит прочитать файлы. Отдаёт карточку последнего.
    pub(super) fn enqueue_imports(&mut self, paths: &[MediaPath]) -> Option<ImportId> {
        let added = self.add_import_cards(paths);
        let files = added.iter().filter_map(|id| self.imports.get(*id));
        let files = files.map(|job| PathBuf::from(job.path().as_str()));
        let files = files.collect();
        self.ask_to_import(
            files,
            None,
            self.asked_here(super::file_requests::UseOf::AnotherThing),
        );
        added.last().copied()
    }

    /// Карточки для файлов, которых в проекте и среди читаемых ещё нет. Об остальных сказано словами.
    fn add_import_cards(&mut self, paths: &[MediaPath]) -> Vec<ImportId> {
        let mut added = Vec::new();
        let sources = self.controller.document().media_sources().iter();
        let known: BTreeSet<&str> = sources.filter_map(|own| own.asset_path()).collect();
        let is_known = |path: &MediaPath| known.contains(path.as_str());
        self.imports.enqueue(paths.iter(), is_known, &mut added);
        if !added.is_empty() {
            self.state
                .notify(notices::import_queued_notice(added.len()));
        } else if !paths.is_empty() {
            self.state.notify(notices::IMPORT_ALREADY_KNOWN);
        }
        added
    }

    /// Человек выбрал файл, который станет картинкой частиц клипа.
    pub(super) fn import_particle_picture(&mut self, clip: ClipId, file: &Path) {
        let asked = self.asked_here(super::file_requests::UseOf::AnotherThing);
        let path = MediaPath::new(&written(file));
        if let Ok(path) = path {
            let sources = self.controller.document().media_sources();
            let is_known = sources
                .iter()
                .any(|own| own.asset_path() == Some(path.as_str()));
            if !is_known {
                self.add_import_cards(&[path]);
            }
        }
        self.ask_to_import(vec![file.to_owned()], Some(clip), asked);
    }

    /// Снова просит о файле, который не прочитался.
    pub(super) fn retry_import(&mut self, import: ImportId) {
        match self.imports.retry(import) {
            Some(path) => {
                let asked = self.asked_here(super::file_requests::UseOf::AnotherThing);
                self.ask_to_import(vec![PathBuf::from(path.as_str())], None, asked);
            }
            None => self.state.notify(notices::IMPORT_RETRY_UNAVAILABLE),
        }
    }

    /// Человек передумал о файле. Карточка уйдёт, когда работа о нём и правда кончится, а отказавшая — сразу.
    pub(super) fn cancel_import(&mut self, import: ImportId) {
        let Some(job) = self.imports.get(import) else {
            return;
        };
        let file = PathBuf::from(job.path().as_str());
        let mut is_asked = false;
        for asked in &mut self.asked_works {
            if let AskedFor::Files(files) = &mut asked.what
                && let Some(at) = files.place_of(&file)
            {
                is_asked = true;
                files.unwanted.insert(at);
            }
        }
        if is_asked {
            self.state.notify(notices::IMPORT_CANCEL_REQUESTED);
            self.stop_unwanted_files();
        } else {
            self.imports.remove(import);
            self.resync_library_selection();
        }
    }

    /// Останавливает работы о файлах, от которых отказались. Просьба, которую ещё составляют, работами не стала: её спросят в следующий кадр.
    pub(super) fn stop_unwanted_files(&mut self) {
        for asked in &mut self.asked_works {
            if let AskedFor::Files(files) = &mut asked.what {
                let stopped = |at: &usize| self.controller.stop_nth_work(&asked.work, *at);
                files.unwanted.retain(|at| !stopped(at));
            }
        }
    }

    /// Один из файлов просьбы читают, или он уже лёг или не лёг.
    pub(super) fn follow_file(&mut self, files: &mut AskedFiles, at: usize, ending: Ending) {
        let Some(file) = files.files[at].take_if(|_| ending.state.is_over()) else {
            let is_read = matches!(
                ending.state,
                JobState::Running { .. } | JobState::Publishing { .. }
            );
            let card = files.files[at].as_deref().filter(|_| is_read);
            if let Some(card) = card.and_then(|file| self.card_of(file)) {
                self.imports.mark_probing(card);
            }
            return;
        };
        if !ending.is_same_project {
            // Карточек прежнего проекта уже нет, и говорить о нём некому.
            return;
        }
        match self.card_of(&file) {
            Some(card) => self.end_card(card, &file, files.asked.variant, ending),
            None => self.end_page(&file, files.asked, ending),
        }
    }

    /// Карточка файла, который ещё читают.
    fn card_of(&self, file: &Path) -> Option<ImportId> {
        let job = self.imports.of_file(file.to_str()?)?;
        job.failure().is_none().then(|| job.id())
    }

    fn end_card(&mut self, card: ImportId, file: &Path, variant: VariantId, ending: Ending) {
        let told = match ending.state {
            JobState::Failed { refusal } => {
                let failure = failure_of(&refusal);
                self.imports.mark_failed(card, failure);
                let words = if is_about_content(&refusal) {
                    let name = self.imports.get(card).map(ImportJob::name);
                    notices::import_failure_notice(name.unwrap_or_default(), failure)
                } else {
                    notices::not_imported_text(file, &refusal)
                };
                self.state.notify(words);
                return;
            }
            JobState::Done { ref result } => result.clone().unwrap_or_default(),
            _ => Value::Null,
        };
        self.imports.remove(card);
        if let Some(media) = media_in(&told) {
            self.remember_real_path(file, media, variant);
            if variant == self.controller.variant() {
                // Выбрана была карточка файла — теперь выбран её материал: удалить или перетащить его можно без лишнего клика.
                let source = CardKey::Source(media);
                self.state.card_became(CardKey::Import(card), source);
            }
            let is_new = told[CHANGED] == true;
            if !is_new {
                self.state.notify(notices::IMPORT_ALREADY_KNOWN);
            } else if self.imports.jobs().is_empty() {
                // Непрочитанные файлы остаются карточками: их причину не затирают.
                self.state.notify(notices::IMPORT_FINISHED);
            }
        }
        self.resync_library_selection();
        let _told = self.told_of_file(file, variant, ending);
    }

    /// Рисунок или таблица: карточек у них не бывает.
    fn end_page(&mut self, file: &Path, asked: AskedIn, ending: Ending) {
        let told = self.told_of_file(file, asked.variant, ending);
        let Some(told) = told.filter(|_| asked.variant == self.controller.variant()) else {
            return;
        };
        if told.get(GRAPHIC).is_some() {
            self.show_new_drawing(file, asked.turn, &told);
        } else {
            self.show_new_file_of_table(asked.turn, &told);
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

    /// Служба кладёт файл под настоящим путём, а человек мог назвать его через ссылку: строки таблицы узнают картинку по обоим.
    fn remember_real_path(&mut self, file: &Path, media: MediaId, variant: VariantId) {
        if variant != self.controller.variant() {
            return;
        }
        let source = self.controller.document().media_source(media);
        let real = source.and_then(|own| own.asset_path());
        if let Some(real) = real.filter(|real| Path::new(real) != file) {
            self.real_paths.insert(file.to_owned(), PathBuf::from(real));
        }
    }
}
