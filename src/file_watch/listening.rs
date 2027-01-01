//! Слушает, что система рассказывает о файлах проекта. Пока рассказывает обо всех, обходят их редко.
//!
//! Поток у слушателя свой: подписка сама ходит на диск и на молчащем зависла бы. Тогда о новых файлах просто некому рассказать, и их обходят по часам,
//! как если бы новостей не было вовсе.
use super::{Shared, State};
use crate::disk_news::{DiskNews, Heard, Places};
use std::{
    collections::BTreeSet,
    io,
    path::PathBuf,
    sync::{Arc, PoisonError},
    thread::{self, Builder},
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
        let heard = match news.keep(places) {
            Heard::Everything => now.0.clone(),
            Heard::NotAll => BTreeSet::new(),
        };
        known = now;
        {
            let listening = &mut shared.state().listening;
            if listening.heard != heard {
                listening.heard = heard;
                // Файл мог смениться между прошлым взглядом и подпиской.
                listening.has_news = true;
                shared.moved.notify_all();
            }
        }
        // Файл, который пишут без остановки, даёт новости сотнями, а проверять подписку чаще, чем смотрят на файлы, незачем.
        thread::sleep(every);
    }
}
