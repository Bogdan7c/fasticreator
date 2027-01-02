//! Показ папок проводником. Просьбу принимает платформа ([`crate::desktop`]) и делает в своём потоке: диска под кадром нет, а отказ приходит в один из
//! следующих кадров.
use super::EditorApp;
use crate::desktop::{FolderAnswer, OnAnswer};
use std::{
    io,
    path::Path,
    sync::mpsc::{Receiver, Sender, channel},
};

/// Что сказать человеку, если до проводника не дошло: какую папку показывали и почему не вышло.
pub(super) type Words = fn(&Path, &io::Error) -> String;

/// Что сделать, когда проводник папку открыл. Зовут из его потока.
pub(super) type OnShown = Box<dyn FnOnce() + Send>;

/// Отказы проводника, которые ещё не сказаны человеку.
pub(super) struct FolderNews {
    tell: Sender<String>,
    told: Receiver<String>,
}

impl Default for FolderNews {
    fn default() -> Self {
        let (tell, told) = channel();
        Self { tell, told }
    }
}

impl EditorApp {
    /// Просит проводник показать папку и не ждёт его.
    pub(super) fn show_folder(&mut self, folder: &Path) {
        let words: Words = |_, error| format!("The folder could not be opened: {error}.");
        self.show_folder_telling(folder, words, Box::new(|| {}));
    }

    /// То же со своими словами отказа и делом на случай, когда папку увидели.
    pub(super) fn show_folder_telling(&mut self, folder: &Path, words: Words, on_shown: OnShown) {
        let (tell, waker) = (self.folder_news.tell.clone(), self.controller.waker());
        let shown = folder.to_owned();
        let on_answer: OnAnswer = Box::new(move |answer| match answer {
            FolderAnswer::Shown => on_shown(),
            FolderAnswer::NotStarted(error) => {
                eprintln!("desktop: папка не открылась: {error}");
                // Окно уже убрано — говорить некому, а в терминале это есть.
                if tell.send(words(&shown, &error)).is_ok() {
                    waker.wake();
                }
            }
            // Программа запустилась, а что ей не понравилось, она сказала сама. Что папку видели, не считают.
            FolderAnswer::Refused(status) => eprintln!("desktop: папка не открылась: {status}"),
        });
        if let Err(error) = (self.folder_opener)(folder, on_answer) {
            let text = words(folder, &error);
            self.state.notify(text);
        }
    }

    /// Говорит человеку об отказах проводника.
    pub(super) fn follow_folders(&mut self) {
        while let Ok(text) = self.folder_news.told.try_recv() {
            self.state.notify(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use std::sync::Mutex;

    /// Проводник отвечает потом и из своего потока: тогда окно будят, и человеку говорят.
    #[test]
    fn a_late_refusal_wakes_the_window_and_is_said() {
        static ASKED: Mutex<Option<OnAnswer>> = Mutex::new(None);
        let mut app = EditorApp::for_tests(AppConfig::default());
        app.folder_opener = |_, on_answer| {
            *ASKED.lock().unwrap() = Some(on_answer);
            Ok(())
        };
        app.show_folder(Path::new("somewhere"));
        // Это ухо слышит то же, что поток, который просит окно перерисоваться.
        let mut window = app.controller.another_ear().expect("окно слушают");
        window.has_news();
        app.follow_folders();
        assert_eq!(app.state.last_notice, None, "ответа ещё нет");

        let on_answer = ASKED.lock().unwrap().take().expect("проводника позвали");
        let refused = FolderAnswer::NotStarted(io::Error::other("no desktop"));
        std::thread::spawn(move || on_answer(refused))
            .join()
            .unwrap();
        assert!(window.has_news(), "окно не разбудили");
        app.follow_folders();
        let notice = app.state.last_notice.clone().unwrap_or_default();
        assert!(notice.contains("no desktop"), "{notice}");
    }
}
