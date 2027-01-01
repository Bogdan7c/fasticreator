//! Файлы, которые переписали под прежним именем, глазами окна. Перечитывает их служба ([`renew`](crate::session::services::media::renew)), картинки и звук обновляются сами, а здесь говорят то, чего
//! иначе не заметить: файл стал короче, потерял звук или не читается.
use super::{EditorApp, window_controller::DoneWork};
use crate::{
    model::{ids::MediaId, project::Place},
    session::services::{media::renew::Renewal, relink::version_of},
    state::client_view::Seat,
    ui::notices,
};

/// О чём сказали последним. Переэкспортировали сразу несколько файлов — слова о них складывают, а не меняют одни на другие.
#[derive(Debug, Default)]
pub(super) struct RewrittenFiles {
    notice: String,
    said: Vec<(MediaId, String)>,
}

impl EditorApp {
    pub(super) fn follow_rewritten_file(&mut self, done: &DoneWork) {
        let (Some(renewal), Some(variant)) = (Renewal::told(&done.told), done.variant) else {
            return;
        };
        let Some(media) = renewal.media() else { return };
        let seat = Seat {
            variant,
            place: Place::MAIN,
        };
        // Ветку могли и убрать, а файл — сменить ещё раз: тогда слова эти уже не о нём.
        let Ok(document) = self.controller.read_from(seat) else {
            return;
        };
        let source = document.media_source(media);
        let Some(source) = source.filter(|source| version_of(source) == renewal.version) else {
            return;
        };
        let name = source.name().to_owned();
        if let Some(path) = source.asset_path().map(str::to_owned) {
            self.save.is_found(&path);
        }
        // У остальных веток файл тот же: сказанного о показанной довольно.
        if variant != self.controller.variant() {
            return;
        }
        let said = notices::rewritten_file(&name, &renewal);
        self.say_about_rewritten(media, said);
    }

    fn say_about_rewritten(&mut self, media: MediaId, said: Option<String>) {
        let own = &mut self.rewritten_files;
        if !self.state.shows_notice(&own.notice) {
            own.said.clear();
        }
        // Файл перечитали ещё раз: прежние слова о нём устарели.
        let before = own.said.len();
        own.said.retain(|(known, _)| *known != media);
        let has_outdated = own.said.len() < before;
        own.said.extend(said.map(|said| (media, said)));
        let notice = std::mem::take(&mut own.notice);
        match &own.said[..] {
            [] if has_outdated => self.state.withdraw_notice(&notice),
            [] => {}
            [(_, only)] => {
                own.notice.clone_from(only);
                self.state.notify(only.clone());
            }
            several => {
                own.notice = notices::rewritten_files(several.len());
                let lines: Vec<_> = several.iter().map(|(_, said)| said.as_str()).collect();
                let (notice, lines) = (own.notice.clone(), lines.join("\n"));
                self.state.notify_with(notice, lines);
            }
        }
    }
}
