//! Субтитры из речи: поставить на монтаж, сохранить файлом, менять вид всех сразу.
use super::{
    EditorApp,
    asked_works::{AskedFor, Ending},
    file_dialogs::FilePurpose,
};
use crate::{
    captions::{CaptionLength, CaptionStage, captions},
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        project::{CaptionDress, CaptionEdit, Clip, Project},
    },
    session::{
        services::media::captions::{CaptionsInput, EXPORT_CAPTIONS},
        works::{FileSeen, WARNING},
    },
    state::{client_view::Seat, title_tool::CaptionScope, transcript::SubtitlesView},
    ui::notices,
};
use kernel::reasons;
use protocol::JobState;
use std::path::{Path, PathBuf};

const SUBTITLE_EXTENSION: &str = "srt";

/// Куда и откуда велели записать субтитры.
#[derive(Debug)]
pub(super) struct SubtitlesOrder {
    file: PathBuf,
    agreed: Option<FileSeen>,
    seat: Seat,
}

/// Имя, выбранное в системном диалоге, и файл, который под ним лежит. Расширение дописывает окно, и о файле с полным именем человека никто не спрашивал:
/// согласия на его замену нет. Ходит на диск, поэтому зовут в потоке диалога.
pub(super) fn chosen_for_subtitles(chosen: &Path) -> (PathBuf, Option<FileSeen>) {
    if chosen.extension().is_none() {
        return (chosen.with_extension(SUBTITLE_EXTENSION), None);
    }
    (chosen.to_owned(), FileSeen::agreed_by_person(chosen))
}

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

    /// Пишет субтитры такими, какие они сейчас: пока диалог был открыт, их могли поправить. `agreed` — файл, который лежал под этим именем, когда его
    /// выбрали: заменить согласились его, а не любой другой.
    pub(super) fn save_subtitles(&mut self, file: &Path, agreed: Option<FileSeen>) {
        self.order_subtitles(SubtitlesOrder {
            file: file.to_owned(),
            agreed,
            seat: self.controller.seat(),
        });
    }

    fn order_subtitles(&mut self, order: SubtitlesOrder) {
        let path = order.file.to_string_lossy().into_owned();
        let from = (order.seat.variant, order.seat.place);
        let input = CaptionsInput::of(path, order.agreed.clone(), from);
        self.ask_work(EXPORT_CAPTIONS, &input, AskedFor::Subtitles(order));
    }

    pub(super) fn end_subtitles(&mut self, order: SubtitlesOrder, ending: Ending) {
        let refusal = match ending.state {
            JobState::Done { result } => {
                // Файл на месте, а диск этого, может быть, не подтвердил: прежнего уже нет, и человек должен знать.
                let is_doubtful = result.is_some_and(|told| told.get(WARNING).is_some());
                let said = if is_doubtful {
                    notices::subtitles_unconfirmed(&order.file)
                } else {
                    notices::subtitles_saved(&order.file)
                };
                return self.state.notify(said);
            }
            // Субтитры поправили, пока файл писался: записать надо нынешние.
            JobState::Outdated if ending.is_same_project => return self.order_subtitles(order),
            JobState::Failed { refusal } => refusal,
            // Остановил сам человек.
            _ => return,
        };
        if ending.is_same_project && refusal.reason.as_deref() == Some(reasons::PLACE_TAKEN) {
            // Имя дописало окно, или файл появился позже: о такой замене человека ещё не спрашивали. Спрашивают теперь — уже полным именем.
            self.state
                .notify(notices::subtitles_name_taken(&order.file));
            return self.ask_for_file(FilePurpose::ExportSubtitles {
                suggested: order.file,
            });
        }
        self.state
            .notify(notices::subtitles_not_saved_text(&refusal));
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
