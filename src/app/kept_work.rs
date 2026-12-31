//! Вопросы о работе, которой не место в своём файле: его изменила другая программа, он открыт ещё где-то, или после прошлого
//! запуска осталась копия.
use super::EditorApp;
use crate::{
    project_file::FileTrouble,
    session::project::{FileChoice, KeptCopy, Lost, SafePlaces, Urgency, in_time},
    ui::{
        confirm::{self, CopyAnswer, HomelessAnswer},
        notices,
    },
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

/// Сколько запуску ждать ответа о копиях. Не настройка: исправный диск отвечает за миллисекунды, а с мёртвым окно не должно не открыться.
/// Не дождались — спросят в следующий раз.
const COPIES_ARE_SOUGHT_WITHIN: Duration = Duration::from_millis(500);

/// Что осталось от прошлых запусков и о чём человеку ещё не сказали.
#[derive(Debug, Default)]
pub(super) struct LeftOver {
    /// Копии несохранённой работы, самая свежая первая.
    copies: Vec<PathBuf>,
    /// Записки о работе, которую не удалось записать нигде.
    lost: Vec<(PathBuf, Lost)>,
    /// Вопрос уже на экране.
    is_shown: bool,
}

impl LeftOver {
    const fn is_empty(&self) -> bool {
        self.copies.is_empty() && self.lost.is_empty()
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
    /// соседним окном ещё не наше.
    pub(super) fn keep_copies_in(&mut self, places: SafePlaces) {
        self.controller.home().keep_copies_in(places.clone());
        let projects = self.workspace.recent_projects().to_vec();
        let began = Instant::now();
        // Недавний проект мог лежать на сетевом диске, которого больше нет.
        let found = in_time(&|| began.elapsed() >= COPIES_ARE_SOUGHT_WITHIN, move || {
            LeftOver {
                copies: places.untold(&projects),
                lost: places.lost(),
                is_shown: false,
            }
        });
        self.left_over = found.unwrap_or_default();
    }

    pub(super) fn show_left_over(&mut self, ui: &mut egui::Ui) {
        let is_covered = !self.left_over.is_shown && self.modal_blocks_editor_input();
        if self.left_over.is_empty() || is_covered {
            return;
        }
        self.left_over.is_shown = true;
        if !self.left_over.lost.is_empty() {
            let lost: Vec<_> = self.left_over.lost.iter().map(|(_, lost)| lost).collect();
            if confirm::show_lost_work(ui, &self.config, &notices::lost_work_text(&lost)) {
                self.lost_work_is_told();
            }
        } else if let Some(answer) =
            confirm::show_kept_copy(ui, &self.config, &self.left_over.copies)
        {
            self.answer_copy_question(answer);
        }
    }

    pub(super) fn lost_work_is_told(&mut self) {
        for (note, lost) in std::mem::take(&mut self.left_over.lost) {
            if let Err(error) = SafePlaces::forget_lost(&note, &lost) {
                eprintln!("О пропавшей работе скажут ещё раз: {error}");
            }
        }
    }

    pub(super) fn answer_copy_question(&mut self, answer: CopyAnswer) {
        let copies = std::mem::take(&mut self.left_over.copies);
        let Some(newest) = copies.first() else {
            return;
        };
        match answer {
            CopyAnswer::Open => {
                // Об остальных спросят в следующий раз: открыть можно только одну. И об этой тоже, если до тех пор она не ляжет в
                // свой файл.
                let (controller, events) = (&mut self.controller, &mut self.save_events);
                self.save
                    .request_open_file(newest.clone(), controller, events);
                self.flush_save_events();
            }
            CopyAnswer::ShowInFolder => {
                let folder = newest.parent().unwrap_or(newest);
                // Копии бывают и в других папках: их человек сейчас не увидит, и о них ещё спросят.
                let is_seen = |copy: &&PathBuf| copy.parent() == Some(folder);
                let seen: Vec<_> = copies.iter().filter(is_seen).cloned().collect();
                let on_shown = Box::new(move || {
                    seen.iter().for_each(|copy| KeptCopy::is_told(copy));
                });
                if let Err(error) = (self.folder_opener)(folder, on_shown) {
                    eprintln!("Папка с копиями не открылась: {error}");
                    self.state.notify(folder.display().to_string());
                }
            }
            CopyAnswer::Later => {}
        }
    }

    /// Система просит закончить, а надёжного места работе не нашлось.
    pub(super) fn show_homeless_question(&mut self, ui: &mut egui::Ui) {
        let Some(why) = &self.homeless else {
            return;
        };
        let words = notices::homeless_words(why);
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
        self.homeless = None;
        let name = self.state.project_name.clone();
        let (controller, events) = (&mut self.controller, &mut self.save_events);
        match answer {
            HomelessAnswer::SaveAs => self.save.close_after_saving_as(&name, controller, events),
            HomelessAnswer::CloseAnyway => self.save.close_losing_all(controller),
            HomelessAnswer::Stay => self.last_work.person_stays(),
        }
        self.flush_save_events();
    }
}
