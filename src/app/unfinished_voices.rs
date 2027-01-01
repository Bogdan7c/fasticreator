//! Записи голоса, которые никто не дописал: программа упала, систему выключили или диск не дал закончить.
//!
//! Ищет и чинит их служба ([`unfinished`](crate::session::services::media::unfinished)), а окно спрашивает человека: сказанное второй раз не скажешь, но и класть в проект то, о чём
//! не просили, нельзя. Ищут при запуске и когда открыли проект из другой папки.
use super::{
    EditorApp,
    asked_works::{AskedFor, Ending},
};
use crate::{
    engine::recorder::folders_for,
    session::{
        services::media::{
            import::{IMPORT, MediaImportInput},
            unfinished::{
                FIND, FindInput, FoundVoice, RESTORE, RestoreInput, found_in, restored_in,
            },
        },
        works::Ticket,
    },
    ui::{
        confirm::{self, UnfinishedAnswer},
        notices,
    },
};
use protocol::JobState;
use std::path::PathBuf;

#[derive(Debug, Default)]
pub(super) struct UnfinishedVoices {
    found: Vec<FoundVoice>,
    /// Вопрос уже на экране.
    is_shown: bool,
    /// Где уже искали: вопрос о папке задают один раз за запуск.
    looked_in: Vec<PathBuf>,
}

impl UnfinishedVoices {
    /// Занят ли человек этим вопросом.
    pub(super) const fn is_asked(&self) -> bool {
        self.is_shown && !self.found.is_empty()
    }
}

impl EditorApp {
    /// Раз в кадр. Диска здесь нет: в папку ходит служба, и только в ту, где ещё не была.
    pub(super) fn look_for_unfinished_voices(&mut self) {
        // Упасть могло окно, чей проект ещё ни разу не сохраняли: его записи лежат у программы, и рядом с открытым проектом их нет.
        let unsaved = folders_for(None, self.data_folder.as_deref());
        let folders = self.voice_folders().into_iter().chain(unsaved);
        let folders = folders.flat_map(|own| std::iter::once(own.usual).chain(own.rescued));
        let known = &mut self.unfinished_voices.looked_in;
        let mut new: Vec<PathBuf> = Vec::new();
        for folder in folders {
            if !known.contains(&folder) && !new.contains(&folder) {
                new.push(folder);
            }
        }
        if new.is_empty() {
            return;
        }
        known.extend(new.iter().cloned());
        let folders = new.iter().map(|own| own.to_string_lossy().into_owned());
        let input = FindInput::of(folders.collect());
        self.ask_work(FIND, &input, AskedFor::UnfinishedVoices);
    }

    /// Поиск кончился. Не вышло — человек о нём и не просил: причина остаётся в журнале, а в следующий запуск поищут снова.
    pub(super) fn end_voice_search(&mut self, ending: Ending) {
        match ending.state {
            JobState::Done { result } => self
                .unfinished_voices
                .found
                .extend(found_in(result.as_ref())),
            state => eprintln!("Незаконченных записей голоса не искали: {state:?}"),
        }
    }

    pub(super) fn show_unfinished_voices(&mut self, ui: &mut egui::Ui) {
        let is_covered = !self.unfinished_voices.is_shown && self.modal_blocks_editor_input();
        // Говорящего не перебивают: вопрос забрал бы клавиши, и запись на нём кончилась бы.
        if self.unfinished_voices.found.is_empty() || is_covered || self.voice.is_some() {
            return;
        }
        self.unfinished_voices.is_shown = true;
        let text = notices::unfinished_voices_text(&self.unfinished_voices.found);
        if let Some(answer) = confirm::show_unfinished_voices(ui, &self.config, &text) {
            self.answer_unfinished_voices(answer);
        }
    }

    pub(super) fn answer_unfinished_voices(&mut self, answer: UnfinishedAnswer) {
        self.unfinished_voices.is_shown = false;
        let found = std::mem::take(&mut self.unfinished_voices.found);
        match answer {
            UnfinishedAnswer::Restore => {
                let variant = self.controller.variant();
                for own in found {
                    let input = RestoreInput::of(own.file);
                    let work = self.controller.order(RESTORE, &input);
                    // В библиотеку она ложится следом сама, даже если окно к тому мигу свёрнуто.
                    let import = self
                        .controller
                        .order_with_result_of(&work, IMPORT, move |told| {
                            let file = restored_in(Some(told))?;
                            Some(MediaImportInput::of(vec![file], None, variant))
                        });
                    self.await_work(work, AskedFor::RestoredVoice(import));
                }
            }
            // Файлы остаются, где лежат, и в следующий запуск о них спросят снова.
            UnfinishedAnswer::Later => {}
        }
    }

    /// Запись снова обычная: она ложится в библиотеку открытого проекта, а на монтаж её ставит человек.
    /// `import` — просьба ввезти её.
    pub(super) fn end_voice_restoring(&mut self, import: Ticket, ending: Ending) {
        let restored = match &ending.state {
            JobState::Done { result } => restored_in(result.as_ref()),
            _ => None,
        };
        let Some(file) = restored else {
            return self.state.notify(notices::VOICE_NOT_RESTORED);
        };
        let file = PathBuf::from(file);
        self.state.notify(notices::voice_restored(&file));
        if ending.is_same_project {
            self.await_import(&file, import);
        } else {
            // Просили для прежнего проекта, а запись нужна тому, который открыт.
            self.import_files(&[file]);
        }
    }
}

#[cfg(test)]
#[path = "unfinished_voices_tests.rs"]
mod tests;
