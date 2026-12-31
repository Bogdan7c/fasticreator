//! Графика из файлов SVG глазами окна: что просят у служб `drawing.import` и `drawing.refresh` и что говорят, когда они кончили.
//!
//! Читают файлы, следят за ними и правят документ сами службы: [`pages`](crate::session::services::media::pages).
use super::{
    EditorApp, asked_files::Imported, file_dialogs::FilePurpose, file_requests::UseOf,
    window_controller::DoneWork,
};
use crate::{
    drawings::skipped_named,
    library::{CardKey, LibraryTab, ShelvedDrawing},
    model::{drawing::DrawingUpdate, ids::CompoundId},
    session::services::media::pages::{
        CHANGED,
        drawings::{DrawingRefreshInput, GRAPHIC, REFRESH, REPLACED_FONTS, SKIPPED, UPDATE},
    },
    state::last_choice::ChoiceTurn,
    ui::notices,
};
use operations::wire::ids::Numbered as _;
use protocol::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

impl EditorApp {
    /// Просит прочитать рисунки. Каждый станет графикой в библиотеке.
    pub(super) fn import_drawings(&mut self, files: Vec<PathBuf>, use_of: UseOf) {
        self.ask_to_import(Imported::Drawings, files, self.asked_here(use_of));
    }

    /// Графика `compound` берётся теперь из файла `file`.
    pub(super) fn relink_drawing(&mut self, compound: CompoundId, file: &Path) {
        self.ask_for_other_file(REFRESH, file, |path, variant| {
            DrawingRefreshInput::from_file(compound, path, variant)
        });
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

    /// Рисунок, о котором просил человек, лёг в открытую ветку.
    pub(super) fn show_new_drawing(&mut self, file: &Path, turn: Option<ChoiceTurn>, told: &Value) {
        // Выбрали с тех пор другое — готовый рисунок выбора не отнимает и вкладки под ним не меняет.
        if turn == Some(self.state.choice_turn())
            && let Some(compound) = graphic_in(told)
        {
            self.state.choose_card(CardKey::Compound(compound));
            self.state.library.tab = LibraryTab::Graphics;
        }
        let words = |field: &str| {
            let words = told[field].as_array().into_iter().flatten();
            words.filter_map(Value::as_str).collect::<Vec<_>>()
        };
        let skipped = words(SKIPPED).into_iter().filter_map(skipped_named);
        let fonts = words(REPLACED_FONTS).into_iter().map(str::to_owned);
        self.state.notify(notices::drawing_added(
            &name_of(file),
            &skipped.collect(),
            &fonts.collect(),
        ));
    }

    /// Файл сменился, и графика пошла за ним. В ветке, которой на экране нет, об этом не говорят: там и так всё как в файле.
    pub(super) fn follow_refreshed_drawing(&mut self, done: &DoneWork) {
        if done.variant != Some(self.controller.variant()) || done.told[CHANGED] != true {
            return;
        }
        let document = self.controller.document();
        let file = graphic_in(&done.told)
            .and_then(|compound| document.compound(compound)?.file())
            .map(|file| name_of(Path::new(&file.path)));
        if let Some(name) = file {
            self.tell_updated(&name, &done.told);
        }
    }

    fn tell_updated(&mut self, name: &str, told: &Value) {
        let count = |field: &str| {
            let count = told[UPDATE][field].as_u64().unwrap_or_default();
            usize::try_from(count).unwrap_or(usize::MAX)
        };
        let orphans = told[UPDATE]["orphans"].as_array().into_iter().flatten();
        let orphans = orphans.filter_map(Value::as_str).map(str::to_owned);
        let update = DrawingUpdate {
            added: count("added"),
            removed: count("removed"),
            orphans: orphans.collect(),
        };
        self.state.notify(notices::drawing_updated(name, &update));
    }

    /// Раз в кадр: плитки графики и беды с её файлами.
    pub(super) fn follow_drawings(&mut self) {
        let pages = self.engine_ports.pages();
        let document = self.controller.document();
        let mut problems = HashMap::new();
        let mut shelved = Vec::new();
        for (compound, file) in document.drawings() {
            let path = PathBuf::from(&file.path);
            if let Some(refusal) = pages.trouble(&path) {
                problems.insert(path, notices::file_trouble_text(&refusal));
            }
            shelved.push(ShelvedDrawing {
                compound: compound.id(),
                name: compound.name().to_owned(),
                print: file.print,
            });
        }
        self.state.library.drawings = shelved;
        self.state.drawing_problems = problems;
    }
}

fn name_of(file: &Path) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    name.to_string_lossy().into_owned()
}

fn graphic_in(told: &Value) -> Option<CompoundId> {
    CompoundId::of_name(&told[GRAPHIC].as_str()?.parse().ok()?)
}
