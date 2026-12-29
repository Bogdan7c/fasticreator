//! Поиск потерянного файла глазами окна: выбранную замену проверяет и ставит служба
//! [`media.source.relink`](crate::session::works::relink), а здесь говорят, что вышло.
use super::EditorApp;
use crate::{
    model::{ids::MediaId, media::MediaSource},
    session::works::relink::{RELINK, RelinkInput},
    ui::notices,
};
use kernel::ProjectTurn;
use protocol::{Job, JobId, JobState};
use std::path::Path;

/// Замена, которую ещё проверяют.
#[derive(Debug)]
pub(super) struct AwaitedRelink {
    job: JobId,
    project: ProjectTurn,
    /// Имя файла: им называют неподходящий.
    file: String,
}

impl EditorApp {
    pub(super) fn request_relink(&mut self, media: MediaId, file: &Path) {
        let path = file.to_string_lossy().into_owned();
        if path.trim().is_empty() {
            // Диалог вернул пустой путь: выбирать нечего.
            self.state.notify("No file was chosen.");
            return;
        }
        let input = RelinkInput::of(media, path, self.controller.variant());
        match self.controller.order(RELINK, &input) {
            Ok(job) => self.relinks.push(AwaitedRelink {
                job,
                project: self.controller.project_turn(),
                file: file
                    .file_name()
                    .unwrap_or(file.as_os_str())
                    .to_string_lossy()
                    .into_owned(),
            }),
            Err(refusal) => self.state.notify(notices::work_refusal_text(&refusal)),
        }
    }

    /// Раз в кадр: чем кончились замены, которых ждёт человек.
    pub(super) fn follow_relinks(&mut self) {
        for awaited in std::mem::take(&mut self.relinks) {
            if awaited.project != self.controller.project_turn() {
                continue;
            }
            let state = self.controller.work_state(awaited.job);
            match state {
                JobState::Done { .. } => self.state.notify("Media relinked."),
                JobState::Failed { refusal } => {
                    let notice = notices::not_relinked_text(&awaited.file, &refusal);
                    self.state.notify(notice);
                }
                JobState::Outdated => {
                    let notice = notices::relinked_meanwhile_text(&awaited.file);
                    self.state.notify(notice);
                }
                JobState::Cancelled => {}
                _ => self.relinks.push(awaited),
            }
        }
    }

    /// Источнику нашли файл — отсюда или из чужой программы: он на месте, и пометку о потере снимают.
    pub(super) fn follow_ended_relink(&mut self, job: &Job) {
        let JobState::Done {
            result: Some(told), ..
        } = &job.state
        else {
            return;
        };
        let Some(media) = crate::session::works::relink::relinked(told) else {
            return;
        };
        self.save.mark_source_relinked(media);
        // Файл мог вернуться на прежнее место: документ тот же, но миниатюру пора просить снова.
        let source = self.controller.document().media_source(media);
        if let Some(content) = source.map(MediaSource::content_key) {
            self.library_media.forget_failure(content);
        }
    }
}
