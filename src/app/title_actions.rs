//! Титры: шрифт из файла, свои стили и выделенные буквы.
use super::{EditorApp, file_dialogs::FilePurpose, shelf_desk::Awaited};
use crate::curve_shelf::{CurveRequest, SavedCurve};
use crate::model::project::MotionEdit;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        project::Project,
        text::{FontChange, TextEdit},
    },
    personal_file::IfTaken,
    shelves::{Content, Deed, named},
    ui::inspector::{FontTarget, LivePreview, TitleRequest},
};
use lettering::Fonts;
use protocol::{ObjectId, ShelfName};
use std::path::Path;

impl EditorApp {
    pub(super) fn follow_title_request(&mut self, request: TitleRequest) {
        match request {
            TitleRequest::Select(selection) => self.state.title_tool.select(selection),
            TitleRequest::Deselect => self.state.title_tool.deselect(),
            TitleRequest::StyleCaptions(scope) => self.state.title_tool.style_captions(scope),
            TitleRequest::ImportFont(target) => self.ask_for_file(FilePurpose::Font(target)),
            TitleRequest::SaveStyle { clip, name, at } => {
                let from = ObjectId::Clip(clip.value());
                if let Some(taken) = self.take_for_shelf(ShelfName::TitleStyles, &from, Some(at)) {
                    self.put_in_list(named(name), taken.content, "Style saved.");
                }
            }
            TitleRequest::ForgetStyle(name) => {
                self.remove_from_list(ShelfName::TitleStyles, named(name), "Style deleted.");
            }
        }
    }

    /// Передаёт хозяину полок то, о чём попросило меню ключа.
    pub(super) fn follow_curve_requests(&mut self) {
        for request in self.state.curves.take_asked() {
            match request {
                CurveRequest::Save(SavedCurve { name, easing }) => {
                    self.put_in_list(named(name), Content::Curve(easing), "Curve saved.");
                }
                CurveRequest::Forget { name } => {
                    self.remove_from_list(ShelfName::Curves, named(name), "Curve deleted.");
                }
            }
        }
    }

    /// Пока титр печатают в кадре, он показан целиком и без движения: иначе у начала клипа буквы
    /// ещё не появились бы, а курсор стоял бы у пустого места.
    pub(super) fn with_still_title(&self, preview: Option<LivePreview>) -> Option<LivePreview> {
        let Some(writing) = self.state.title_tool.writing() else {
            return preview;
        };
        let title = self.controller.document().clip(writing.clip)?;
        if title.motions().is_empty() {
            return preview;
        }
        let still = EditorCommand::EditClipMotion {
            clip: writing.clip,
            edit: MotionEdit::Replace(Vec::new()),
        };
        let still = |parts: Vec<EditorCommand>| {
            let all = std::iter::once(still).chain(parts);
            Some(LivePreview::Edit(Box::new(EditorCommand::Group(
                all.collect(),
            ))))
        };
        match preview {
            Some(LivePreview::Titles(edits)) => {
                let edits = edits.into_iter();
                still(
                    edits
                        .map(|(clip, edit)| EditorCommand::EditClipText { clip, edit })
                        .collect(),
                )
            }
            None => still(Vec::new()),
            other => other,
        }
    }

    /// Добавляет шрифт из файла. Когда он ляжет на полку, его наденут на титры, ради которых его искали.
    pub(super) fn import_font(&mut self, target: FontTarget, file: &Path) {
        let deed = Deed::Import {
            shelf: ShelfName::Fonts,
            from: file.to_owned(),
            // Другой шрифт в файле с тем же именем остаётся на месте.
            if_taken: IfTaken::AddNumber,
        };
        let file = file.to_owned();
        self.ask_shelf(deed, Awaited::Font { target, file });
    }

    pub(super) fn wear_font(&mut self, target: FontTarget, family: String) {
        let change = FontChange::Family(family);
        let edit = match target.part {
            Some(range) => TextEdit::PartFont { range, change },
            None => TextEdit::Font(change),
        };
        // Пока диалог был открыт, а шрифт ложился на полку, титр могли удалить.
        let document = self.controller.document();
        let commands: Vec<_> = target
            .clips
            .into_iter()
            .filter(|clip| {
                document
                    .clip(*clip)
                    .is_some_and(|clip| clip.text_presentation().is_some())
            })
            .map(|clip| EditorCommand::EditClipText {
                clip,
                edit: edit.clone(),
            })
            .collect();
        if !commands.is_empty() {
            self.apply_actions(vec![EditorAction::Command(EditorCommand::Group(commands))]);
        }
    }
}

/// Шрифты проекта, которых нет на этом компьютере.
pub(super) fn missing_fonts(document: &Project) -> Vec<String> {
    let mut names = document.font_families();
    names.retain(|name| !Fonts::shared().has_family(name));
    names
}

#[cfg(test)]
#[path = "title_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "title_typing_tests.rs"]
pub(super) mod typing_tests;
