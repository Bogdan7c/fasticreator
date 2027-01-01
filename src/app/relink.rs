//! Поиск потерянного файла глазами окна: выбранную замену проверяет и ставит служба
//! [`media.source.relink`](crate::session::services::relink), а здесь говорят, что вышло.
use super::{EditorApp, window_controller::DoneWork};
use crate::{
    model::{ids::MediaId, media::MediaSource, project::Place},
    session::{
        services::relink::{RELINK, RelinkInput, relinked, version_of},
        works::Ticket,
    },
    state::client_view::Seat,
    ui::notices,
};
use kernel::ProjectTurn;
use protocol::JobState;
use std::path::Path;

/// Замена, которую ещё проверяют.
#[derive(Debug)]
pub(super) struct AwaitedRelink {
    media: MediaId,
    work: Ticket,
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
        self.relinks.push(AwaitedRelink {
            media,
            work: self.controller.order(RELINK, &input),
            project: self.controller.project_turn(),
            file: file
                .file_name()
                .unwrap_or(file.as_os_str())
                .to_string_lossy()
                .into_owned(),
        });
    }

    /// Раз в кадр: чем кончились замены, которых ждёт человек.
    pub(super) fn follow_relinks(&mut self) {
        for awaited in std::mem::take(&mut self.relinks) {
            if awaited.project != self.controller.project_turn() {
                continue;
            }
            let state = self.controller.work_state(&awaited.work);
            match state {
                JobState::Done { .. } => {
                    self.state.notify("Media relinked.");
                    self.warn_of_former_video(awaited.media);
                }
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

    /// Источнику нашли файл — отсюда или из чужой программы, в этой ветке или в соседней. По этому пути файл есть, а потерян ли он в той
    /// ветке, что на экране, видно по её собственному пути. Замену уже отменили или сменили другой — о нынешнем пути эта находка молчит.
    pub(super) fn follow_done_relink(&mut self, done: &DoneWork) {
        let (Some((media, version)), Some(variant)) = (relinked(&done.told), done.variant) else {
            return;
        };
        let seat = Seat {
            variant,
            place: Place::MAIN,
        };
        // Ветку могли и убрать: тогда и искать больше нечего.
        if let Ok(document) = self.controller.read_from(seat)
            && let Some(path) = document
                .media_source(media)
                .filter(|source| version_of(source) == version)
                .and_then(MediaSource::asset_path)
        {
            self.save.is_found(path);
        }
        // Файл мог вернуться на прежнее место: документ тот же, но миниатюру пора просить снова.
        let source = self.controller.document().media_source(media);
        if let Some(content) = source.map(MediaSource::content_key) {
            self.library_media.forget_failure(content);
        }
    }
}
