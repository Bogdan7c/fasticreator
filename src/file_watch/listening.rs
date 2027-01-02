//! Слушает, что система рассказывает о файлах проекта. Пока рассказывает обо всех, обходят их редко.
//!
//! Поток у слушателя свой: подписка сама ходит на диск и на молчащем зависла бы. Тогда о новых файлах просто некому рассказать, и их обходят по часам,
//! как если бы новостей не было вовсе.
use super::{Shared, State};
use crate::disk_news::{DiskNews, Heard, Kept, Places};
use std::{
    collections::BTreeSet,
    io,
    path::PathBuf,
    sync::{Arc, PoisonError},
    thread::Builder,
};

/// О каких файлах система расскажет и что она уже сказала.
#[derive(Default)]
pub(super) struct Listening {
    heard: BTreeSet<PathBuf>,
    /// Новость, на которую ещё не посмотрели.
    has_news: bool,
    /// Сколько новостей было: после каждой папка файла может оказаться уже другой, и подписку проверяют.
    news: u64,
}

impl Listening {
    pub fn hears_all_of(&self, files: &[PathBuf]) -> bool {
        files.iter().all(|file| self.heard.contains(file))
    }

    /// Взгляд застал перемену, о которой система не рассказала: имя могло повести в другую папку, и подписку проверяют.
    pub const fn check_again(&mut self) {
        self.news += 1;
    }

    /// Слушатель проверил подписку на файлы `asked`.
    pub(super) fn subscribed(&mut self, asked: BTreeSet<PathBuf>, kept: Kept) {
        let heard = match kept.heard {
            Heard::Everything => asked,
            Heard::NotAll => BTreeSet::new(),
        };
        // Файл мог смениться между прошлым взглядом и подпиской, даже если файлы те же, а сменилась под ними папка.
        self.has_news |= kept.is_renewed || self.heard != heard;
        self.heard = heard;
    }

    /// Посмотреть пора, даже если система молчит.
    pub const fn hear_news(&mut self) {
        self.has_news = true;
    }

    pub const fn has_news(&self) -> bool {
        self.has_news
    }

    pub const fn take_news(&mut self) -> bool {
        std::mem::replace(&mut self.has_news, false)
    }
}

impl State {
    /// Файлы на дисках, которые отвечают.
    fn answering(&self) -> BTreeSet<PathBuf> {
        let files = self.files.iter();
        let files = files.filter(|(_, known)| !known.is_silent);
        files.map(|(path, _)| path.clone()).collect()
    }
}

pub(super) fn start(shared: &Arc<Shared>) -> io::Result<()> {
    let shared = Arc::clone(shared);
    let thread = Builder::new().name("files-news".to_owned());
    thread.spawn(move || listen(&shared)).map(drop)
}

fn listen(shared: &Arc<Shared>) {
    let mut news = DiskNews::start({
        // Слабая: слушателя держит этот поток, а он уходит вместе с наблюдателем.
        let shared = Arc::downgrade(shared);
        move || {
            if let Some(shared) = shared.upgrade() {
                let listening = &mut shared.state().listening;
                listening.has_news = true;
                listening.news += 1;
                shared.moved.notify_all();
            }
        }
    });
    let mut known = (BTreeSet::new(), 0);
    loop {
        let (now, every) = {
            let is_known = |state: &mut State| {
                !state.is_over && (state.answering(), state.listening.news) == known
            };
            let state = shared.moved.wait_while(shared.state(), is_known);
            let state = state.unwrap_or_else(PoisonError::into_inner);
            if state.is_over {
                return;
            }
            ((state.answering(), state.listening.news), state.every)
        };
        let mut places = Places::default();
        now.0.iter().for_each(|file| places.add_file(file));
        let kept = news.keep(places);
        shared.state().listening.subscribed(now.0.clone(), kept);
        shared.moved.notify_all();
        known = now;
        // Файл, который пишут без остановки, даёт новости сотнями, а проверять подписку чаще, чем смотрят на файлы, незачем. О конце узнают сразу: срок
        // ставит человек, и простой сон держал бы подписку весь этот срок после того, как наблюдателя не стало.
        let lasts = |state: &mut State| !state.is_over;
        drop(
            shared
                .moved
                .wait_timeout_while(shared.state(), every, lasts),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Crew, Known};
    use document::test_support::TempDir;
    use std::{
        collections::BTreeSet,
        fs,
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };

    /// Смотреть на файлы просили раз в час, а наблюдателя убрали сейчас: его потоки уходят сразу и не держат ни подписки, ни открытых файлов.
    #[test]
    fn threads_end_with_the_watcher_however_rare_the_looks() {
        let folder = TempDir::new("files-news-end");
        let file = folder.file("cells.csv");
        fs::write(&file, "1").unwrap();
        let crew = Crew::start(|| ()).unwrap();
        crew.keep_as(
            &BTreeSet::from([file.clone()]),
            Duration::from_secs(3600),
            Known::default,
        );
        let patience = Instant::now() + Duration::from_secs(10);
        // Слушатель подписался, а значит, скоро уснёт до следующей проверки.
        while !crew
            .0
            .state()
            .listening
            .hears_all_of(std::slice::from_ref(&file))
        {
            assert!(Instant::now() < patience, "подписки нет");
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(50));
        let shared = Arc::downgrade(&crew.0);
        drop(crew);
        while shared.strong_count() > 0 {
            assert!(
                Instant::now() < patience,
                "поток остался: {}",
                shared.strong_count()
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}
