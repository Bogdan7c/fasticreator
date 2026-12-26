//! Графика из файлов SVG: ввоз, обновление вслед за файлом и рассказ о том, что взять не вышло.
//!
//! Читает файлы и следит за ними отдельный поток ([`DrawingWatch`]); документ меняется здесь обычными
//! командами, поэтому и ввоз, и обновление отменяются.
use super::{EditorApp, file_dialogs::FilePurpose};
use crate::{
    drawings::{DrawingWatch, ReadDrawing, fonts_with, start_watch},
    editor::{CompoundEdit, DocumentChange, EditorCommand},
    file_watch::{FileNews, FileWatch, Wanted},
    library::{CardKey, DEFAULT_TEXT_DURATION, LibraryTab, ShelvedDrawing},
    model::ids::CompoundId,
    ui::notices,
};
use anyhow::Context as _;
use media_engine::playback::Wake;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct DrawingDesk {
    /// `None` — поток не запустили.
    watch: Option<DrawingWatch>,
    /// Почему файл сейчас не читается. Видно в инспекторе.
    problems: HashMap<PathBuf, String>,
    /// Графики, которым выбирают другой файл.
    relinking: Vec<(PathBuf, CompoundId)>,
}

impl DrawingDesk {
    /// Номера графики у каждого проекта свои: выбор файла для прежней к новому не относится.
    pub(super) fn forget_project(&mut self) {
        self.relinking.clear();
    }
}

impl EditorApp {
    pub(super) fn start_drawings(&mut self, wake: Wake) -> anyhow::Result<()> {
        let every = self.config.background.drawing_check_interval;
        let folder = self.fonts.folder().map(Path::to_owned);
        let watch = start_watch(every, fonts_with(folder), wake)
            .context("Не удалось запустить чтение рисунков")?;
        self.drawings.watch = Some(watch);
        Ok(())
    }

    /// Просит прочитать рисунки. Каждый станет графикой в библиотеке.
    pub(super) fn import_drawings(&mut self, files: Vec<PathBuf>) {
        for file in files {
            self.read_drawing(file);
        }
    }

    /// Графика `compound` берётся теперь из файла `file`.
    pub(super) fn relink_drawing(&mut self, compound: CompoundId, file: &Path) {
        self.drawings.relinking.push((file.to_owned(), compound));
        self.read_drawing(file.to_owned());
    }

    /// Спрашивает, из какого файла теперь брать выделенную графику.
    pub(super) fn choose_drawing_file(&mut self) {
        let document = self.controller.document();
        let mut selected = self.state.selection().clips().iter();
        let compound = selected.find_map(|clip| document.clip(*clip)?.compound());
        if let Some(compound) = compound {
            self.ask_for_file(FilePurpose::RelinkDrawing(compound));
        }
    }

    fn read_drawing(&mut self, file: PathBuf) {
        let watch = self.drawings.watch.as_ref();
        if !watch.is_some_and(|watch| watch.import(file)) {
            self.state.notify(notices::NO_DRAWINGS);
        }
    }

    /// Следит за файлами проекта и применяет то, что прочитано.
    pub(super) fn follow_drawings(&mut self) {
        let document = self.controller.document();
        let followed = document.drawings().filter(|(_, file)| file.is_followed);
        let followed = followed
            .map(|(_, file)| PathBuf::from(&file.path))
            .collect();
        if let Some(watch) = &mut self.drawings.watch {
            watch.watch(followed);
        }
        // Пока клип тянут, документ меняет рука: файл подождёт.
        if self.controller.gesture_active() {
            return;
        }
        while let Some(news) = self.drawings.watch.as_ref().and_then(FileWatch::news) {
            self.take_drawing_news(news);
        }
        let document = self.controller.document();
        let shelved = document.drawings().map(|(compound, file)| ShelvedDrawing {
            compound: compound.id(),
            name: compound.name().to_owned(),
            print: file.print,
        });
        self.state.library.drawings = shelved.collect();
        self.state
            .drawing_problems
            .clone_from(&self.drawings.problems);
    }

    fn take_drawing_news(&mut self, news: FileNews<ReadDrawing>) {
        let FileNews {
            path,
            wanted,
            content: drawing,
        } = news;
        let drawing = match drawing {
            Ok(drawing) => drawing,
            Err(problem) => {
                if wanted == Wanted::Import {
                    self.drawings.relinking.retain(|(file, _)| *file != path);
                    let text = notices::unreadable_drawing(&path, &problem);
                    self.state.notify(text);
                } else {
                    self.drawings.problems.insert(path, problem);
                }
                return;
            }
        };
        self.drawings.problems.remove(&path);
        let relinked = self.drawings.relinking.iter();
        let relinked = relinked.clone().position(|(file, _)| *file == path);
        match (wanted, relinked) {
            (Wanted::Watched, _) => self.update_drawings(&path, &drawing),
            (Wanted::Import, Some(index)) => {
                let (_, compound) = self.drawings.relinking.remove(index);
                self.update_drawing(compound, &drawing);
            }
            (Wanted::Import, None) => self.add_drawing(&drawing),
        }
    }

    fn add_drawing(&mut self, read: &ReadDrawing) {
        let settings = self.workspace.settings().drawings;
        let frame = self.controller.document().settings().frame_size();
        let mut drawing = read.fitted(frame, settings.share());
        drawing.file.is_followed = settings.follows_file;
        let name = drawing.name.clone();
        let add = CompoundEdit::AddDrawing {
            drawing: Box::new(drawing),
            length: DEFAULT_TEXT_DURATION,
        };
        match self.controller.apply(EditorCommand::Compound(add)) {
            Ok(outcome) => {
                if let DocumentChange::DrawingAdded { compound } = *outcome.change() {
                    self.state.library.select_card(CardKey::Compound(compound));
                }
                self.follow_change(outcome.change());
                self.state.library.tab = LibraryTab::Graphics;
                self.state.notify(notices::drawing_added(
                    &name,
                    &read.skipped(),
                    read.replaced_fonts(),
                ));
            }
            Err(error) => self.state.notify(notices::command_error_text(&error)),
        }
    }

    /// Файл изменился: меняются все графики, которые за ним идут.
    fn update_drawings(&mut self, path: &Path, read: &ReadDrawing) {
        let document = self.controller.document();
        let stale = document.drawings().filter(|(_, file)| {
            file.is_followed && Path::new(&file.path) == path && file.print != read.print()
        });
        let stale: Vec<_> = stale.map(|(compound, _)| compound.id()).collect();
        for compound in stale {
            self.update_drawing(compound, read);
        }
    }

    fn update_drawing(&mut self, compound: CompoundId, read: &ReadDrawing) {
        let document = self.controller.document();
        let known = document.compound(compound).and_then(|known| known.file());
        // Графику успели убрать.
        let Some(before) = known else {
            return;
        };
        let update = CompoundEdit::UpdateDrawing {
            compound,
            drawing: Box::new(read.instead_of(before)),
        };
        match self.controller.apply(EditorCommand::Compound(update)) {
            Ok(outcome) => {
                self.follow_change(outcome.change());
                if let DocumentChange::DrawingUpdated { update, .. } = outcome.change() {
                    let file = Path::new(read.path()).file_name();
                    let name = file.map(|name| name.to_string_lossy().into_owned());
                    let text = notices::drawing_updated(&name.unwrap_or_default(), update);
                    self.state.notify(text);
                }
            }
            Err(error) => self.state.notify(notices::command_error_text(&error)),
        }
    }
}
