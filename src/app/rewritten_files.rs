//! Файлы, которые переписали под прежним именем, глазами окна. Перечитывает их служба ([`renew`](crate::session::services::media::renew)), картинки и звук обновляются сами, а здесь говорят то, чего
//! иначе не заметить: файл стал короче, потерял звук, не читается или на нём держится посчитанное по прежнему видео. Такое остаётся на месте, пока человек не решит: найти пути заново
//! можно прямо из сообщения, а по одному — в инспекторе.
use super::{EditorApp, window_controller::DoneWork};
use crate::{
    editor::DocumentRevision,
    model::{
        ids::{MediaId, ObjectId},
        project::{FormerWork, Place, Project},
    },
    session::services::{media::renew::Renewal, relink::version_of},
    state::{client_view::Seat, notice_offer::NoticeOffer},
    ui::notices,
};

/// О чём сказали последним. Переэкспортировали сразу несколько файлов — слова о них складывают, а не меняют одни на другие.
#[derive(Debug, Default)]
pub(super) struct RewrittenFiles {
    notice: String,
    said: Vec<Said>,
    /// Какую версию документа смотрели, когда проверяли, нужна ли ещё кнопка.
    checked: Option<DocumentRevision>,
}

#[derive(Debug)]
struct Said {
    media: MediaId,
    line: String,
    /// Есть ли среди посчитанного по прежнему видео пути, которые можно найти заново.
    has_paths: bool,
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
        let (former, has_paths) = former_in(&document, media, &name);
        if let Some(path) = source.asset_path().map(str::to_owned) {
            self.save.is_found(&path);
        }
        // У остальных веток файл тот же: сказанного о показанной довольно.
        if variant != self.controller.variant() {
            return;
        }
        let said = notices::rewritten_file(&name, &renewal);
        let said: Vec<String> = said.into_iter().chain(former).collect();
        let said = (!said.is_empty()).then(|| said.join(" "));
        self.say_about_rewritten(
            media,
            said.map(|line| Said {
                media,
                line,
                has_paths,
            }),
        );
    }

    /// Источнику указали другой файл. То же ли в нём видео, видно только по содержимому: переехавший молчит, а о чужом говорят теми же словами, что и о подменённом.
    pub(super) fn warn_of_former_video(&mut self, media: MediaId) {
        self.follow_others();
        let document = self.controller.document();
        let Some(source) = document.media_source(media) else {
            return;
        };
        let (former, has_paths) = former_in(document, media, source.name());
        if let Some(line) = former {
            let said = Said {
                media,
                line,
                has_paths,
            };
            self.say_about_rewritten(media, Some(said));
        }
    }

    fn say_about_rewritten(&mut self, media: MediaId, said: Option<Said>) {
        let own = &mut self.rewritten_files;
        if !self.state.shows_notice(&own.notice) {
            own.said.clear();
        }
        // Файл перечитали ещё раз: прежние слова о нём устарели.
        let before = own.said.len();
        own.said.retain(|said| said.media != media);
        let has_outdated = own.said.len() < before;
        own.said.extend(said);
        own.checked = None;
        let notice = std::mem::take(&mut own.notice);
        match &own.said[..] {
            [] if has_outdated => self.state.withdraw_notice(&notice),
            [] => {}
            [only] => {
                own.notice.clone_from(&only.line);
                self.state.notify(only.line.clone());
            }
            several => {
                own.notice = notices::rewritten_files(several.len());
                let lines: Vec<_> = several.iter().map(|said| said.line.as_str()).collect();
                let (notice, lines) = (own.notice.clone(), lines.join("\n"));
                self.state.notify_with(notice, lines);
            }
        }
        let own = self.rewritten_files.said.iter();
        let again: Vec<_> = own
            .filter(|said| said.has_paths)
            .map(|said| said.media)
            .collect();
        if !again.is_empty() {
            self.state.offer_with_notice(NoticeOffer::TrackAgain(again));
        }
    }

    /// Человек согласился на то, что предлагает сообщение.
    pub(super) fn take_notice_offer(&mut self) {
        let Some(NoticeOffer::TrackAgain(media)) = self.state.notice_offer().cloned() else {
            return;
        };
        let notice = std::mem::take(&mut self.rewritten_files.notice);
        self.state.withdraw_notice(&notice);
        for object in media
            .into_iter()
            .flat_map(|media| former_paths(self.controller.document(), media))
            .collect::<Vec<_>>()
        {
            self.track_path_again(object);
        }
    }

    /// Раз в кадр: пути нашли заново, признали верными или вернули прежнее видео — предлагать больше нечего. Смотрят это, только пока кнопка на экране и документ другой.
    pub(super) fn withdraw_needless_offer(&mut self) {
        let Some(NoticeOffer::TrackAgain(media)) = self.state.notice_offer() else {
            return;
        };
        let revision = self.controller.revision();
        if self.rewritten_files.checked == Some(revision) {
            return;
        }
        let document = self.controller.document();
        let is_needed = media
            .iter()
            .any(|media| !former_paths(document, *media).is_empty());
        self.rewritten_files.checked = Some(revision);
        if !is_needed {
            let notice = std::mem::take(&mut self.rewritten_files.notice);
            self.state.withdraw_notice(&notice);
        }
    }
}

/// Предметы этого видео, за которыми что-то едет по пути из прежнего, каждый по разу.
fn former_paths(document: &Project, media: MediaId) -> Vec<ObjectId> {
    let mut paths = Vec::new();
    for (_, works) in document.clips_of_former_work(Some(media)) {
        for work in works {
            if let FormerWork::Path(object) = work
                && !paths.contains(&object)
            {
                paths.push(object);
            }
        }
    }
    paths
}

/// Слова о том, что держится на прежнем видео, и есть ли среди этого пути.
fn former_in(document: &Project, media: MediaId, name: &str) -> (Option<String>, bool) {
    let paths = former_paths(document, media);
    let works = document.clips_of_former_work(Some(media));
    let works = works.iter().flat_map(|(_, works)| works);
    let is_cut_out = |work: &&FormerWork| matches!(work, FormerWork::CutOut(_));
    let names = paths.iter().filter_map(|path| {
        let object = document.tracked_objects().get(*path)?;
        Some(object.name())
    });
    let left = notices::FormerVideo {
        paths: names.collect(),
        cut_outs: works.filter(is_cut_out).count(),
    };
    (notices::former_video(name, &left), !paths.is_empty())
}

#[cfg(test)]
#[path = "former_video_tests.rs"]
mod former_video_tests;
