//! Записи голоса, которые никто не дописал: программа упала, систему выключили или диск не дал закончить.
//!
//! Ищет, чинит и убирает их служба ([`unfinished`](crate::session::services::media::unfinished)), а окно спрашивает человека: сказанное второй раз не скажешь, но и класть в проект то, о
//! чём не просили, нельзя. Ищут при запуске, когда открыли проект из другой папки и когда из записи не вышло дубля.
use super::{
    EditorApp,
    asked_works::{AskedFor, Ending, RestoredVoice},
};
use crate::widgets::deadline::wake_after;
use crate::{
    engine::recorder::folders_for,
    session::services::media::{
        import::{IMPORT, MediaImportInput},
        unfinished::{
            DISCARD, FIND, FindInput, FoundVoice, RESTORE, SET_ASIDE, ShownVoice, found_in,
            look_again_in, restored_in,
        },
    },
    ui::{
        confirm::{self, UnfinishedAnswer, UnwantedAnswer},
        notices,
    },
};
use egui::Context;
use kernel::reasons;
use protocol::{JobState, Value};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::Instant,
};

/// Какой вопрос на экране.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Asking {
    /// Никакого: они ждут, пока освободится место.
    #[default]
    Nothing,
    WhatToDo,
    /// Точно ли убрать.
    WhetherToDiscard,
}

#[derive(Debug, Default)]
pub(super) struct UnfinishedVoices {
    found: Vec<FoundVoice>,
    /// Найденные, пока вопрос о прежних уже на экране: о них спросят следом. Вопрос под рукой не растёт, и отвечают только о прочитанном.
    found_since: Vec<FoundVoice>,
    asking: Asking,
    /// Где уже искали: вопрос о папке задают один раз за запуск.
    looked_in: Vec<PathBuf>,
    /// Когда поискать ещё раз: о свежем файле тогда было не понять, пишут ли его.
    look_again_at: Option<Instant>,
    /// О чём ответили «потом»: до следующего запуска не переспрашивают.
    put_off: BTreeSet<String>,
}

impl UnfinishedVoices {
    /// Занят ли человек этим вопросом.
    pub(super) fn is_asked(&self) -> bool {
        self.asking != Asking::Nothing && !self.found.is_empty()
    }

    /// Проект уже другой, и найденное при прежнем могло оказаться в нём: чаще всего это открытая копия, в которой дубль и стоит. Ищут заново, а на что ответили «потом», о том молчат и дальше.
    fn forget_project(&mut self) {
        let put_off = std::mem::take(&mut self.put_off);
        *self = Self {
            put_off,
            ..Self::default()
        };
    }

    /// О каких файлах сейчас спрашивают.
    #[cfg(test)]
    pub(super) fn shown_files(&self) -> Vec<PathBuf> {
        self.found
            .iter()
            .map(|own| own.file.clone().into())
            .collect()
    }
}

impl EditorApp {
    /// Раз в кадр. Диска здесь нет: в папку ходит служба, и только в ту, где ещё не была.
    pub(super) fn look_for_unfinished_voices(&mut self, context: &Context) {
        if let Some(at) = self.unfinished_voices.look_again_at {
            let left = at.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.unfinished_voices.look_again_at = None;
                self.unfinished_voices.looked_in.clear();
            } else {
                wake_after(context, left);
            }
        }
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

    /// Из записи не вышло дубля, а сказанное лежит на диске. Предлагают его сразу: до следующего запуска о нём забыли бы.
    pub(super) fn offer_what_is_left(&mut self, left: &[PathBuf]) {
        let folders: BTreeSet<&Path> = left.iter().filter_map(|own| own.parent()).collect();
        let known = &mut self.unfinished_voices.looked_in;
        known.retain(|own| !folders.contains(own.as_path()));
    }

    /// Поиск кончился. Не вышло — человек о нём и не просил: причина остаётся в журнале, а в следующий запуск поищут снова.
    pub(super) fn end_voice_search(&mut self, ending: Ending) {
        if !ending.is_same_project {
            // Нашли при прежнем проекте. При нынешнем уже ищут сами.
            return;
        }
        let JobState::Done { result } = ending.state else {
            return eprintln!("Незаконченных записей голоса не искали: {:?}", ending.state);
        };
        let wait = look_again_in(result.as_ref());
        let UnfinishedVoices {
            found,
            found_since,
            asking,
            put_off,
            look_again_at,
            ..
        } = &mut self.unfinished_voices;
        *look_again_at = wait.map(|wait| Instant::now() + wait).or(*look_again_at);
        let new = found_in(result.as_ref()).into_iter();
        let new = new.filter(|own| !put_off.contains(&own.file));
        for own in new {
            let mut known = found.iter().chain(&*found_since);
            if known.any(|known| known.file == own.file) {
                continue;
            }
            if *asking == Asking::Nothing {
                found.push(own);
            } else {
                found_since.push(own);
            }
        }
    }

    pub(super) fn show_unfinished_voices(&mut self, ui: &mut egui::Ui) {
        let own = &mut self.unfinished_voices;
        let is_waiting = own.asking == Asking::Nothing;
        // Говорящего не перебивают: вопрос забрал бы клавиши, и запись на нём кончилась бы.
        if own.found.is_empty() || self.voice.is_some() {
            return;
        }
        if is_waiting && self.modal_blocks_editor_input() {
            return;
        }
        if is_waiting {
            self.unfinished_voices.asking = Asking::WhatToDo;
        }
        let found = &self.unfinished_voices.found;
        if self.unfinished_voices.asking == Asking::WhetherToDiscard {
            let text = notices::unwanted_voices_text(found);
            if let Some(answer) = confirm::show_unwanted_voices(ui, &self.config, &text) {
                self.answer_unwanted_voices(answer);
            }
            return;
        }
        let words = (
            notices::unfinished_voices_title(found),
            &*notices::unfinished_voices_text(found),
        );
        if let Some(answer) = confirm::show_unfinished_voices(ui, &self.config, words) {
            self.answer_unfinished_voices(answer);
        }
    }

    fn answer_unfinished_voices(&mut self, answer: UnfinishedAnswer) {
        if answer == UnfinishedAnswer::Discard {
            self.unfinished_voices.asking = Asking::WhetherToDiscard;
            return;
        }
        let found = self.take_unfinished_voices();
        if answer == UnfinishedAnswer::Later {
            // Файлы остаются, где лежат, и в следующий запуск о них спросят снова.
            let put_off = found.into_iter().map(|own| own.file);
            self.unfinished_voices.put_off.extend(put_off);
            return;
        }
        let variant = self.controller.variant();
        for own in found {
            let found = PathBuf::from(&own.file);
            let input = ShownVoice::of(own);
            let work = self.controller.order(RESTORE, &input);
            // В библиотеку она ложится следом сама, даже если окно к тому мигу свёрнуто.
            let next = move |told: &Value| {
                let voice = restored_in(Some(told))?;
                Some(MediaImportInput::of_voice(voice, variant))
            };
            let import = self.controller.order_with_result_of(&work, IMPORT, next);
            self.await_work(
                work,
                AskedFor::RestoredVoice(RestoredVoice { found, import }),
            );
        }
    }

    fn answer_unwanted_voices(&mut self, answer: UnwantedAnswer) {
        match answer {
            UnwantedAnswer::Keep => self.unfinished_voices.asking = Asking::WhatToDo,
            UnwantedAnswer::ToTrash => {
                for own in self.take_unfinished_voices() {
                    let input = ShownVoice::of(own);
                    self.ask_work(DISCARD, &input, AskedFor::DiscardedVoice);
                }
            }
        }
    }

    /// Вопрос решён.
    fn take_unfinished_voices(&mut self) -> Vec<FoundVoice> {
        let own = &mut self.unfinished_voices;
        own.asking = Asking::Nothing;
        let next = std::mem::take(&mut own.found_since);
        std::mem::replace(&mut own.found, next)
    }

    /// Запись снова обычная: она ложится в библиотеку открытого проекта, а на монтаж её ставит человек.
    pub(super) fn end_voice_restoring(&mut self, voice: RestoredVoice, ending: Ending) {
        let restored = match &ending.state {
            JobState::Done { result } => restored_in(result.as_ref()),
            _ => None,
        };
        if is_about_another(&ending.state) {
            return self.another_voice_is_in_place();
        }
        let Some(restored) = restored else {
            if ending.is_same_project {
                return self.state.notify(notices::VOICE_NOT_RESTORED);
            }
            // Проект сменили раньше, чем за неё взялись: она так и лежит незаконченной.
            return self.voice_stays_with_its_project(&voice.found);
        };
        let file = PathBuf::from(&restored.file);
        if ending.is_same_project {
            self.state.notify(notices::voice_restored(&file));
            self.await_voice_import(restored, voice.import);
        } else if self.controller.has_done(&voice.import) {
            self.state.notify(notices::voice_restored_before(&file));
        }
        // Не успела — она уже отложена, и скажет об этом конец той просьбы.
    }

    /// Открыли другой проект, а запись возвращали для прежнего, и лечь в него она не успела. В нынешний её не кладут: об этом никто не просил. Она снова незаконченная, и прежний предложит её,
    /// когда его откроют. Заказывают это сразу, и следующих кадров оно не ждёт.
    pub(super) fn set_voices_of_the_former_project_aside(&mut self) {
        self.unfinished_voices.forget_project();
        let mut aside = Vec::new();
        let order = &self.controller;
        for asked in &self.asked_works {
            match &asked.what {
                AskedFor::RestoredVoice(voice) if !order.has_done(&voice.import) => {
                    let next = |told: &Value| restored_in(Some(told));
                    aside.push(order.order_with_result_of(&asked.work, SET_ASIDE, next));
                }
                // Уже вернули, и окно об этом сказало, а в библиотеку она ещё летит.
                AskedFor::LandingVoice(voice) if !order.has_done(&asked.work) => {
                    aside.push(order.order(SET_ASIDE, voice));
                }
                _ => {}
            }
        }
        for work in aside {
            self.await_work(work, AskedFor::VoiceSetAside);
        }
    }

    pub(super) fn end_voice_setting_aside(&mut self, ending: &Ending) {
        // Не вернули её или не дали убрать имя — файл в любом случае цел, а о самом возвращении уже сказано.
        let JobState::Done { result } = &ending.state else {
            return;
        };
        if let Some(voice) = restored_in(result.as_ref()) {
            self.voice_stays_with_its_project(Path::new(&voice.file));
        }
    }

    fn voice_stays_with_its_project(&mut self, file: &Path) {
        self.state.notify(notices::VOICE_STAYS_WITH_ITS_PROJECT);
        // Откроют прежний проект ещё в этот запуск — в его папку заглянут снова.
        self.offer_what_is_left(&[file.to_owned()]);
    }

    pub(super) fn end_voice_discarding(&mut self, ending: &Ending) {
        self.state.notify(match &ending.state {
            JobState::Done { .. } => notices::VOICE_IN_TRASH,
            state if is_about_another(state) => return self.another_voice_is_in_place(),
            _ => notices::VOICE_NOT_IN_TRASH,
        });
    }

    /// Под этим именем уже другая запись. Её человек не видел: о ней спросят, как о любой другой.
    fn another_voice_is_in_place(&mut self) {
        self.unfinished_voices.looked_in.clear();
        self.state.notify(notices::ANOTHER_VOICE_IN_PLACE);
    }
}

fn is_about_another(state: &JobState) -> bool {
    let another = reasons::VOICE_ANOTHER_RECORDING;
    matches!(state, JobState::Failed { refusal } if refusal.reason.as_deref() == Some(another))
}
