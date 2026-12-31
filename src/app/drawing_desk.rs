//! Графика из файлов SVG: ввоз, обновление вслед за файлом и рассказ о том, что взять не вышло.
//!
//! Читает файлы и следит за ними отдельный поток ([`DrawingWatch`]); документ меняется здесь обычными
//! командами, поэтому и ввоз, и обновление отменяются.
use super::{
    EditorApp,
    file_dialogs::FilePurpose,
    file_requests::{AskedIn, UseOf},
};
use crate::{
    drawings::{DrawingWatch, ReadDrawing, fonts_with, start_watch},
    editor::{CompoundEdit, DocumentChange, EditorCommand},
    file_watch::{FileNews, FileWatch, Wanted},
    library::{CardKey, DEFAULT_TEXT_DURATION, LibraryTab, ShelvedDrawing},
    model::{ids::CompoundId, project::Project},
    state::{client_view::Seat, last_choice::ChoiceTurn},
    ui::notices,
};
use anyhow::Context as _;
use kernel::reasons;
use media_engine::playback::Wake;
use protocol::{Refusal, RefusalCode, VariantId};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct DrawingDesk {
    /// `None` — поток не запустили.
    watch: Option<DrawingWatch<AskedIn<CompoundId>>>,
    /// Почему файл сейчас не читается. Видно в инспекторе.
    problems: HashMap<PathBuf, String>,
}

impl DrawingDesk {
    /// Номера графики у каждого проекта свои: выбор файла для прежней к новому не относится.
    pub(super) fn forget_project(&mut self) {
        if let Some(watch) = &mut self.watch {
            watch.forget_project();
        }
    }
}

impl EditorApp {
    pub(super) fn start_drawings(&mut self, wake: Wake) -> anyhow::Result<()> {
        let every = self.config.background.drawing_check_interval;
        let folder = self.shelves.home().fonts_folder().map(Path::to_owned);
        let watch = start_watch(every, fonts_with(folder), wake)
            .context("Не удалось запустить чтение рисунков")?;
        self.drawings.watch = Some(watch);
        Ok(())
    }

    /// Просит прочитать рисунки. Каждый станет графикой в библиотеке.
    pub(super) fn import_drawings(&mut self, files: Vec<PathBuf>, use_of: UseOf) {
        for file in files {
            self.read_drawing(file, self.asked_here(None, use_of));
        }
    }

    /// Графика `compound` берётся теперь из файла `file`.
    pub(super) fn relink_drawing(&mut self, compound: CompoundId, file: &Path) {
        let asked = self.asked_here(Some(compound), UseOf::Library);
        self.read_drawing(file.to_owned(), asked);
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

    fn read_drawing(&mut self, file: PathBuf, asked: AskedIn<CompoundId>) {
        let watch = self.drawings.watch.as_ref();
        if !watch.is_some_and(|watch| watch.import(file, asked)) {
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

    fn take_drawing_news(&mut self, news: FileNews<ReadDrawing, AskedIn<CompoundId>>) {
        let FileNews {
            path,
            wanted,
            content,
        } = news;
        let drawing = match content {
            Ok(drawing) => drawing,
            Err(problem) if wanted == Wanted::Watched => {
                self.drawings.problems.insert(path, problem);
                return;
            }
            Err(problem) => {
                return self
                    .state
                    .notify(notices::unreadable_drawing(&path, &problem));
            }
        };
        self.drawings.problems.remove(&path);
        let Wanted::Import(AskedIn {
            variant,
            turn,
            thing,
        }) = wanted
        else {
            return self.update_drawings(&path, &drawing);
        };
        // Прочитанное ложится в ту ветку, где о нём просили, даже если открыта уже другая.
        let is_done = match thing {
            Some(compound) => self.update_drawing(variant, compound, &drawing),
            None => self.add_drawing(variant, turn, &drawing),
        };
        if is_done && variant != self.controller.variant() {
            self.tell_landed_elsewhere(&path, variant);
        }
    }

    fn add_drawing(
        &mut self,
        variant: VariantId,
        turn: Option<ChoiceTurn>,
        read: &ReadDrawing,
    ) -> bool {
        let seat = self.seat_in(variant);
        let Some(document) = self.document_asked(seat) else {
            return false;
        };
        let settings = self.workspace.settings().drawings;
        let frame = document.settings().frame_size();
        let mut drawing = read.fitted(frame, settings.share());
        drawing.file.is_followed = settings.follows_file;
        let name = drawing.name.clone();
        let add = CompoundEdit::AddDrawing {
            drawing: Box::new(drawing),
            length: DEFAULT_TEXT_DURATION,
        };
        let Some(done) = self.carry_out_at(seat, EditorCommand::Compound(add)) else {
            return false;
        };
        if variant != self.controller.variant() {
            return true;
        }
        // Выбрали с тех пор другое — готовый рисунок выбора не отнимает и вкладки под ним не меняет.
        if turn == Some(self.state.choice_turn())
            && let DocumentChange::DrawingAdded { compound } = *done.change()
        {
            self.state.choose_card(CardKey::Compound(compound));
            self.state.library.tab = LibraryTab::Graphics;
        }
        self.state.notify(notices::drawing_added(
            &name,
            &read.skipped(),
            read.replaced_fonts(),
        ));
        true
    }

    /// Файл изменился: меняются все графики, которые за ним идут.
    fn update_drawings(&mut self, path: &Path, read: &ReadDrawing) {
        let document = self.controller.document();
        let stale = document.drawings().filter(|(_, file)| {
            file.is_followed && Path::new(&file.path) == path && file.print != read.print()
        });
        let stale: Vec<_> = stale.map(|(compound, _)| compound.id()).collect();
        for compound in stale {
            self.update_drawing(self.controller.variant(), compound, read);
        }
    }

    /// Документ ветки, о которой просили. Пока файл читали, её могли убрать: тогда об этом сказано.
    fn document_asked(&mut self, seat: Seat) -> Option<Arc<Project>> {
        let document = self.controller.read_from(seat).ok();
        if document.is_none() {
            let gone = Refusal::new(RefusalCode::NotFound).because(reasons::VARIANT_NOT_FOUND);
            self.state.notify(notices::core_refusal_text(&gone));
        }
        document
    }

    /// `false` — графику или саму ветку успели убрать.
    fn update_drawing(
        &mut self,
        variant: VariantId,
        compound: CompoundId,
        read: &ReadDrawing,
    ) -> bool {
        let seat = self.seat_in(variant);
        let Some(document) = self.document_asked(seat) else {
            return false;
        };
        let known = document.compound(compound).and_then(|known| known.file());
        let Some(before) = known else {
            return false;
        };
        let update = CompoundEdit::UpdateDrawing {
            compound,
            drawing: Box::new(read.instead_of(before)),
        };
        let done = self.carry_out_at(seat, EditorCommand::Compound(update));
        let change = done.as_ref().map(|done| done.change());
        if let Some(DocumentChange::DrawingUpdated { update, .. }) = change {
            let file = Path::new(read.path()).file_name();
            let name = file.map(|name| name.to_string_lossy().into_owned());
            let text = notices::drawing_updated(&name.unwrap_or_default(), update);
            self.state.notify(text);
        }
        done.is_some()
    }
}
