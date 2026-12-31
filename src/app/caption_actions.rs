//! Субтитры из речи: поставить на монтаж, сохранить файлом, менять вид всех сразу.
use super::{EditorApp, file_dialogs::FilePurpose};
use crate::{
    atomic_file,
    captions::{CaptionLength, CaptionStage, captions, srt_text},
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        project::{CaptionDress, CaptionEdit, Clip, Project},
    },
    state::{title_tool::CaptionScope, transcript::SubtitlesView},
    ui::notices,
};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

const SUBTITLE_EXTENSION: &str = "srt";

impl EditorApp {
    pub(super) fn subtitles_view(&self) -> SubtitlesView {
        let document = self.controller.document();
        let frame = document.settings().frame_size();
        SubtitlesView {
            any: document.visible_subtitles().next().is_some(),
            made_from_speech: document.captions().next().is_some(),
            length: self
                .state
                .caption_length
                .unwrap_or_else(|| CaptionLength::usual_for(frame)),
        }
    }

    pub(super) fn create_captions(&mut self, length: CaptionLength) {
        let document = self.controller.document();
        let settings = document.settings();
        let dress = dress_for(document, length);
        let stage = CaptionStage {
            frame: settings.frame_size(),
            rate: settings.frame_rate(),
            end: document.content_duration(),
        };
        let captions = captions(&self.state.transcript.lines, length, &dress, &stage);
        self.state.caption_length = Some(length);
        let place = EditorCommand::PlaceCaptions {
            captions,
            dress: Box::new(dress),
        };
        self.apply_actions(vec![EditorAction::Command(place)]);
    }

    pub(super) fn ask_where_to_save_subtitles(&mut self) {
        // Косая черта в имени проекта открыла бы несуществующую папку.
        let name = self.state.project_name.trim().replace('/', "-");
        let name = if name.is_empty() { "Subtitles" } else { &name };
        let name = PathBuf::from(format!("{name}.{SUBTITLE_EXTENSION}"));
        let folder = self.save.location().and_then(Path::parent);
        let suggested = folder.map_or(name.clone(), |folder| folder.join(name));
        self.ask_for_file(FilePurpose::ExportSubtitles { suggested });
    }

    /// Пишет субтитры такими, какие они сейчас: пока диалог был открыт, их могли поправить.
    ///
    /// Диалог отдаёт имя таким, каким его набрали. Расширение дописывает окно, и о замене файла с полным именем человека ещё
    /// никто не спрашивал: занятое не трогают, а спрашивают снова — уже полным именем.
    pub(super) fn save_subtitles(&mut self, chosen: &Path) {
        let is_completed = chosen.extension().is_none();
        let file = match is_completed {
            true => chosen.with_extension(SUBTITLE_EXTENSION),
            false => chosen.to_owned(),
        };
        let text = srt_text(self.controller.document().visible_subtitles());
        let written = match is_completed {
            true => atomic_file::put_if_free(&file, text.as_bytes()),
            false => atomic_file::replace(&file, text.as_bytes()),
        };
        match written {
            Ok(_) => self.state.notify(notices::subtitles_saved(&file)),
            Err(error) if is_completed && error.kind() == ErrorKind::AlreadyExists => {
                self.state.notify(notices::subtitles_name_taken(&file));
                self.ask_for_file(FilePurpose::ExportSubtitles { suggested: file });
            }
            Err(error) => {
                eprintln!("Субтитры не записаны в {}: {error}", file.display());
                self.state.notify(notices::subtitles_not_saved(&error));
            }
        }
    }

    /// Правка вида одного субтитра из речи достаётся всем таким же, если не просили иначе.
    pub(super) fn shared_by_captions(&self, command: EditorCommand) -> EditorCommand {
        if self.state.title_tool.caption_scope() == CaptionScope::This {
            return command;
        }
        let document = self.controller.document();
        let is_caption = |clip: ClipId| document.clip(clip).is_some_and(Clip::is_caption);
        let mut shared = Vec::new();
        let own = without_caption_looks(command, &is_caption, &mut shared);
        if shared.is_empty() {
            return own;
        }
        let common = EditorCommand::EditCaptions { edits: shared };
        match own {
            EditorCommand::Group(mut parts) => {
                parts.push(common);
                EditorCommand::Group(parts)
            }
            own => EditorCommand::Group(vec![own, common]),
        }
    }
}

/// Вид нынешних субтитров, если его меняли руками; иначе заводской для такой длины.
fn dress_for(document: &Project, length: CaptionLength) -> CaptionDress {
    let frame = document.settings().frame_size();
    let is_fresh = |dress: &CaptionDress| {
        CaptionLength::ALL
            .iter()
            .any(|length| length.fresh_dress(frame) == *dress)
    };
    document
        .caption_dress()
        .filter(|dress| !is_fresh(dress))
        .unwrap_or_else(|| length.fresh_dress(frame))
}

/// Вынимает из команды правки вида субтитров и складывает их в `shared` без повторов.
fn without_caption_looks(
    command: EditorCommand,
    is_caption: &dyn Fn(ClipId) -> bool,
    shared: &mut Vec<CaptionEdit>,
) -> EditorCommand {
    let edit = match command {
        EditorCommand::Group(parts) => {
            let parts = parts
                .into_iter()
                .map(|part| without_caption_looks(part, is_caption, shared));
            return EditorCommand::Group(parts.collect());
        }
        EditorCommand::EditClipText { clip, edit }
            if !edit.is_about_letters() && is_caption(clip) =>
        {
            CaptionEdit::Text(edit)
        }
        EditorCommand::EditClipMotion { clip, edit } if is_caption(clip) => {
            // Движение одного субтитра достаётся всем. Правки остальных выделенных — те же самые.
            let is_repeated = shared.iter().any(
                |known| matches!(known, CaptionEdit::Motion { sample, .. } if *sample != clip),
            );
            if is_repeated {
                return EditorCommand::Group(Vec::new());
            }
            CaptionEdit::Motion { sample: clip, edit }
        }
        EditorCommand::EditClipStyle { clip, edits } if is_caption(clip) => {
            CaptionEdit::Style(edits)
        }
        other => return other,
    };
    if !shared.contains(&edit) {
        shared.push(edit);
    }
    EditorCommand::Group(Vec::new())
}

#[cfg(test)]
#[path = "caption_tests.rs"]
mod tests;
