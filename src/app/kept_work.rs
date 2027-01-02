//! Вопросы о работе, которой не место в своём файле: его изменила другая программа, он открыт ещё где-то, или после прошлого
//! запуска осталась копия.
use super::EditorApp;
use crate::{
    project_file::FileTrouble,
    session::project::{FileChoice, LeftCopy, LeftOver, SafePlaces, Search, Urgency},
    ui::{
        confirm::{self, CopyAnswer, HomelessAnswer},
        notices,
    },
};
use std::{
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Вопрос о том, что осталось от прошлых запусков.
#[derive(Debug, Default)]
pub(super) struct AskedAboutLeftOver {
    found: LeftOver,
    /// Вопрос уже на экране.
    is_shown: bool,
    /// Места, которые ещё не ответили. `None` — осмотрены все.
    search: Option<Search>,
    /// Места и копии, которые не прочлись. Там могла лежать и работа поновее.
    unread: Vec<PathBuf>,
    /// Что ответило позже: об этом спросят отдельно. Вопрос, который уже на экране, под рукой не меняется.
    late: LeftOver,
    /// Копии, о которых в этом запуске уже ответили.
    answered: Vec<LeftCopy>,
    /// Записки, которые человек прочёл: их вот-вот уберут.
    read: Vec<PathBuf>,
    chosen: Option<Chosen>,
}

/// Копия, которую выбрали открыть. Чем это кончилось, ещё не известно.
#[derive(Debug)]
struct Chosen {
    path: PathBuf,
    /// О них спросили вместе с ней, и до следующего запуска молчат ради неё.
    others: Vec<LeftCopy>,
}

impl AskedAboutLeftOver {
    const fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    /// Ответило ещё одно место. Пока вопроса на экране нет, он просто станет полнее. А тот, что уже виден, меняется в одном случае: нашлась работа новее предложенной.
    fn follow(&mut self, mut now: LeftOver) {
        now.copies
            .retain(|found| !self.answered.contains(&found.copy));
        now.lost.retain(|(note, _)| !self.read.contains(note));
        self.late = match self.is_shown {
            true => self.found.follow(now),
            false => {
                self.found = now;
                LeftOver::default()
            }
        };
    }

    /// О чём спросят: какие копии нашлись и чего поиск не увидел.
    pub(super) fn question_text(&self) -> String {
        notices::kept_copy_text(&self.found.copies, self.missed(), SystemTime::now())
    }

    fn missed(&self) -> notices::Missed {
        notices::Missed {
            silent: self.search.as_ref().map_or(0, Search::silent),
            unread: self.unread.len(),
        }
    }

    /// Что написано на кнопке, которая открывает копию. Пока неизвестно, последняя ли это работа, кнопка говорит и об этом.
    pub(super) fn open_label(&self) -> &'static str {
        let is_sure = self
            .found
            .copies
            .first()
            .is_none_or(|first| first.doubt.is_empty());
        match is_sure && self.missed().is_nothing() {
            true => notices::OPEN_COPY,
            false => notices::OPEN_COPY_ANYWAY,
        }
    }

    /// Что предложат, самое свежее первым. `None` — какое-то место ещё не ответило.
    #[cfg(test)]
    pub(super) fn offered(&self) -> Option<Vec<std::path::PathBuf>> {
        let copies = self.found.copies.iter();
        let paths = copies.map(|found| found.copy.path.clone());
        self.search.is_none().then(|| paths.collect())
    }

    /// То же вместе с тем, о чём спросят потом.
    #[cfg(test)]
    pub(super) fn to_be_offered(&self) -> Vec<PathBuf> {
        let copies = self.found.copies.iter().chain(&self.late.copies);
        copies.map(|found| found.copy.path.clone()).collect()
    }

    #[cfg(test)]
    pub(super) const fn is_searching(&self) -> bool {
        self.search.is_some()
    }

    /// Занят ли человек этим вопросом.
    pub(super) const fn is_asked(&self) -> bool {
        self.is_shown && !self.is_empty()
    }
}

impl EditorApp {
    /// Отложенный вопрос ждёт, пока человек отпустит мышь и допечатает: он ни о чём не просил, а клавиши достались бы кнопкам.
    fn file_question(&self, context: &egui::Context) -> Option<FileTrouble> {
        let (trouble, urgency) = self.save.stuck()?;
        let hands_are_busy =
            || self.controller.gesture_active() || context.egui_wants_keyboard_input();
        let waits = urgency == Urgency::WhenHandsAreFree && hands_are_busy();
        // Одного вопроса зараз хватает.
        let save = &self.save;
        let is_covered =
            save.question().is_some() || save.dialog_open() || save.opening().is_some();
        (!waits && !is_covered).then_some(trouble)
    }

    pub(super) fn show_file_question(&mut self, ui: &mut egui::Ui) {
        let Some(trouble) = self.file_question(ui.ctx()) else {
            return;
        };
        self.save.is_asked();
        let answer = match trouble {
            FileTrouble::ChangedOutside { .. } => confirm::show_changed_outside(ui, &self.config),
            FileTrouble::OpenElsewhere => confirm::show_open_elsewhere(ui, &self.config),
            FileTrouble::LockUnreadable => confirm::show_lock_unreadable(ui, &self.config),
        };
        if let Some(choice) = answer {
            self.answer_file_question(choice);
        }
    }

    pub(super) fn answer_file_question(&mut self, choice: FileChoice) {
        let name = self.state.project_name.clone();
        let (controller, events) = (&mut self.controller, &mut self.save_events);
        self.save.answer_stuck(choice, &name, controller, events);
        // Проект мог смениться: последствия видны в этом же кадре.
        self.flush_save_events();
    }

    /// Где держать копии работы. Заодно смотрят, что осталось от прошлых запусков: один раз, при запуске, потому что сбережённое
    /// соседним окном ещё не наше. Места, которое не ответило вовремя, не ждут: оно расскажет о своём само.
    pub(super) fn keep_copies_in(&mut self, places: SafePlaces) {
        let home = self.controller.home();
        let wanted = self.workspace.settings().unsaved_work;
        let places = places.near(self.workspace.recent_projects());
        home.keep_copies_in(places.keeping_discarded(wanted.keeps_discarded()));
        // С этого мига копиям есть куда ложиться.
        self.save.keep_copies(wanted.copies());
        let mut search = self.seek_left_over();
        self.left_over = AskedAboutLeftOver {
            found: search.in_time(),
            unread: search.unread().to_vec(),
            search: Some(search).filter(|search| !search.is_over()),
            ..Default::default()
        };
        self.tell_unread();
    }

    /// Обыскали всё, спросить не о чем, а что-то не прочлось: «копий нет» это не значит, и человеку говорят об этом словами. Есть о чём спросить — скажет сам вопрос.
    fn tell_unread(&mut self) {
        let asked = &self.left_over;
        if asked.search.is_some() || asked.unread.is_empty() || !asked.found.copies.is_empty() {
            return;
        }
        let paths: Vec<_> = asked
            .unread
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        let text = notices::unread_copies_text(paths.len());
        self.state.notify_with(text, paths.join("\n"));
    }

    fn seek_left_over(&self) -> Search {
        let waker = self.controller.waker();
        self.controller.home().seek_left_over(move || waker.wake())
    }

    /// Файл не открылся. Была это выбранная копия — пока висел вопрос, её могли и убрать, — об остальных спрашивают снова, и о том, что лежит сейчас.
    pub(super) fn is_not_opened(&mut self, path: &Path) {
        let chosen = self.left_over.chosen.take();
        if let Some(chosen) = chosen.filter(|chosen| chosen.path == path) {
            let asked = &mut self.left_over;
            asked.answered.retain(|copy| !chosen.others.contains(copy));
            asked.is_shown = false;
            self.left_over.search = Some(self.seek_left_over());
        }
    }

    /// Забирает то, что нашли места, которых не дождались при запуске.
    pub(super) fn follow_left_over(&mut self) {
        let Some(search) = &mut self.left_over.search else {
            return;
        };
        let found = self.controller.home().found_so_far(search);
        self.left_over.unread = search.unread().to_vec();
        let is_over = search.is_over();
        if is_over {
            self.left_over.search = None;
        }
        if let Some(found) = found {
            self.left_over.follow(found);
        }
        if is_over {
            self.tell_unread();
        }
    }

    /// Ответ получен. Дальше — то, что нашлось позже; его человек не ждал, и спрашивают, когда руки свободны.
    fn take_late_ones(&mut self, context: &egui::Context) {
        let hands_are_busy =
            self.controller.gesture_active() || context.egui_wants_keyboard_input();
        if self.left_over.is_empty() && !self.left_over.late.is_empty() && !hands_are_busy {
            self.left_over.found = std::mem::take(&mut self.left_over.late);
            self.left_over.is_shown = false;
        }
    }

    pub(super) fn show_left_over(&mut self, ui: &mut egui::Ui) {
        self.take_late_ones(ui.ctx());
        let is_covered = !self.left_over.is_shown && self.modal_blocks_editor_input();
        if self.left_over.is_empty() || is_covered {
            return;
        }
        self.left_over.is_shown = true;
        if !self.left_over.found.lost.is_empty() {
            let lost: Vec<_> = self
                .left_over
                .found
                .lost
                .iter()
                .map(|(_, lost)| lost)
                .collect();
            if confirm::show_lost_work(ui, &self.config, &notices::lost_work_text(&lost)) {
                self.lost_work_is_told();
            }
        } else {
            let text = self.left_over.question_text();
            let open = self.left_over.open_label();
            if let Some(answer) = confirm::show_kept_copy(ui, &self.config, &text, open) {
                self.answer_copy_question(answer);
            }
        }
    }

    pub(super) fn lost_work_is_told(&mut self) {
        let told = std::mem::take(&mut self.left_over.found.lost);
        let notes = told.iter().map(|(note, _)| note.clone());
        self.left_over.read.extend(notes);
        self.controller.home().chore(move |_| {
            told.iter()
                .for_each(|(note, lost)| SafePlaces::forget_or_tell(note, lost));
        });
    }

    pub(super) fn answer_copy_question(&mut self, answer: CopyAnswer) {
        let copies = std::mem::take(&mut self.left_over.found.copies);
        let answered = copies.iter().map(|found| found.copy.clone());
        self.left_over.answered.extend(answered);
        self.left_over.chosen = None;
        let Some(newest) = copies.first() else {
            return;
        };
        match answer {
            CopyAnswer::Open => {
                // Об остальных спросят в следующий раз: открыть можно только одну. И об этой тоже, если до тех пор она не ляжет в
                // свой файл.
                self.left_over.chosen = Some(Chosen {
                    path: newest.copy.path.clone(),
                    others: copies[1..].iter().map(|found| found.copy.clone()).collect(),
                });
                let (controller, events) = (&mut self.controller, &mut self.save_events);
                self.save
                    .request_open_file(newest.copy.clone(), controller, events);
                self.flush_save_events();
            }
            CopyAnswer::ShowInFolder => {
                let newest = &newest.copy.path;
                let folder = newest.parent().unwrap_or(newest);
                // Копии бывают и в других папках: их человек сейчас не увидит, и о них ещё спросят.
                let seen = copies.iter().cloned();
                let seen: Vec<_> = seen
                    .filter(|found| found.copy.path.parent() == Some(folder))
                    .collect();
                let home = self.controller.home().clone();
                let on_shown = Box::new(move || {
                    seen.iter().for_each(|found| home.is_told_about(found));
                });
                // Не открылась — человеку остаётся путь, по которому копии лежат.
                let path = |folder: &Path, _: &io::Error| folder.display().to_string();
                self.show_folder_telling(folder, path, on_shown);
            }
            CopyAnswer::Later => {}
        }
    }

    /// Система просит закончить, а надёжного места работе не нашлось.
    pub(super) fn show_homeless_question(&mut self, ui: &mut egui::Ui) {
        let Some(held) = &self.homeless else {
            return;
        };
        let words = notices::homeless_words(held);
        // Пока спрашивают, чужие программы правят: ответ относится к той работе, о которой написано.
        let work = self.controller.seen_work();
        let mut text = words.text.clone();
        if *self.homeless_asked_at.get_or_insert(work) != work {
            text = format!("{} {text}", notices::CHANGED_WHILE_ASKED);
        }
        let about = confirm::AskedAbout::version(work);
        if let Some(answer) = confirm::show_homeless(ui, &self.config, &words, &text, about) {
            self.answer_homeless(answer);
        }
    }

    pub(super) fn answer_homeless(&mut self, answer: HomelessAnswer) {
        // Закрыть окно, когда копия лежит, — не отказ от работы: о ней спросит следующий запуск.
        let held = self.homeless.take();
        let leaves_a_copy = held.is_some_and(|held| held.copy().is_some());
        let name = self.state.project_name.clone();
        let (controller, events) = (&mut self.controller, &mut self.save_events);
        match answer {
            HomelessAnswer::SaveAs => self.save.close_after_saving_as(&name, controller, events),
            HomelessAnswer::CloseAnyway if leaves_a_copy => {
                self.save.close_leaving_copies(controller);
            }
            HomelessAnswer::CloseAnyway => self.save.close_losing_all(controller),
            HomelessAnswer::Stay => self.last_work.person_stays(),
        }
        self.flush_save_events();
    }
}
