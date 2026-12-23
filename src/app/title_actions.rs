//! Титры: шрифт из файла, свои стили и выделенные буквы.
use super::{EditorApp, file_dialogs::FilePurpose};
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        project::{Clip, Project},
        text::{FontChange, TextEdit},
    },
    personal_file::KeepError,
    ui::{
        inspector::{FontTarget, LivePreview, TitleRequest},
        notices,
    },
};
use lettering::Fonts;
use std::path::Path;

impl EditorApp {
    pub(super) fn follow_title_request(&mut self, request: TitleRequest) {
        match request {
            TitleRequest::Select(selection) => self.state.title_tool.select(selection),
            TitleRequest::Deselect => self.state.title_tool.deselect(),
            TitleRequest::StyleCaptions(scope) => self.state.title_tool.style_captions(scope),
            TitleRequest::ImportFont(target) => self.ask_for_file(FilePurpose::Font(target)),
            TitleRequest::SaveStyle(template) => {
                let saved = self.state.title_styles.save(*template);
                self.explain_keeping(saved, "Style saved.");
            }
            TitleRequest::ForgetStyle(name) => {
                let forgotten = self.state.title_styles.forget(&name);
                self.explain_keeping(forgotten, "Style deleted.");
            }
        }
    }

    /// Говорит, чем кончилось сохранение личной вещи.
    pub(super) fn explain_keeping(&mut self, result: Result<(), KeepError>, done: &'static str) {
        match result {
            Ok(()) => self.state.notify(done),
            Err(error) => self.state.notify(notices::keep_error_text(&error)),
        }
    }

    /// Пока титр печатают в кадре, он показан целиком и без движения: иначе у начала клипа буквы
    /// ещё не появились бы, а курсор стоял бы у пустого места.
    pub(super) fn with_still_title(&self, preview: Option<LivePreview>) -> Option<LivePreview> {
        let Some(writing) = self.state.title_tool.writing() else {
            return preview;
        };
        let title = self.controller.document().clip(writing.clip);
        let moves = title
            .and_then(Clip::text_presentation)
            .is_some_and(|title| !title.motion().is_still());
        let still = moves.then(|| (writing.clip, TextEdit::Motion(Box::default())));
        match (preview, still) {
            (Some(LivePreview::Titles(mut edits)), Some(still)) => {
                edits.push(still);
                Some(LivePreview::Titles(edits))
            }
            (None, Some(still)) => Some(LivePreview::Titles(vec![still])),
            (preview, _) => preview,
        }
    }

    /// Добавляет шрифт из файла и сразу надевает его на титры, ради которых его искали.
    pub(super) fn import_font(&mut self, target: FontTarget, file: &Path) {
        let family = match self.fonts.add(file, Fonts::shared()) {
            Ok(font) => {
                if let Some(reason) = &font.unsaved {
                    self.state.notify(notices::font_unsaved_text(reason, file));
                }
                font.families.into_iter().next()
            }
            Err(error) => {
                eprintln!("Шрифт {}: {error:?}", file.display());
                self.state.notify(notices::font_error_text(&error, file));
                return;
            }
        };
        let Some(family) = family else {
            return;
        };
        let change = FontChange::Family(family);
        let edit = match target.part {
            Some(range) => TextEdit::PartFont { range, change },
            None => TextEdit::Font(change),
        };
        // Пока диалог был открыт, титр могли удалить.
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
mod typing_tests;
