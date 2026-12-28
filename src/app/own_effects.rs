//! Эффекты из папки пользователя: проба и показ папки. Саму папку читает хозяин полок.
use super::EditorApp;
use crate::{
    effect_library::{EffectProblem, Snapshot, Verdict},
    effect_trial::{EffectStanding, Refusal},
    ui::{left_library::EffectPlace, notices},
};
use std::{path::Path, sync::Arc};

impl EditorApp {
    /// Папка эффектов стала другой: новое идёт на пробу.
    pub(super) fn take_effects(&mut self, found: Arc<Snapshot>) {
        // О переменах на других полках библиотеке эффектов знать незачем: проба не повторяется.
        if Arc::ptr_eq(&found, &self.effects_seen) {
            return;
        }
        self.effects_seen = Arc::clone(&found);
        let candidates = self.state.effects.take(Snapshot::clone(&found));
        self.playback.try_effects(candidates);
    }

    /// Забирает итоги проб.
    pub(super) fn follow_own_trials(&mut self) {
        let playback = &self.playback;
        self.state.effects.settle(|effect| {
            // Без пробы в библиотеку не попасть: нет итога — значит, его ещё ждут.
            match playback.effect_standing(effect) {
                None | Some(EffectStanding::Checking) => Verdict::Waiting,
                Some(EffectStanding::Passed(_)) => Verdict::Works,
                Some(EffectStanding::Refused(refusal)) => Verdict::Refused(EffectProblem {
                    text: notices::own_refusal_text(refusal),
                    can_check_again: !matches!(refusal, Refusal::Broken { .. }),
                }),
            }
        });
    }

    pub(super) fn check_own_effect_again(&mut self, folder: &str) {
        if let Some(effect) = self.state.effects.candidate(folder) {
            self.playback.check_effect_again(effect.clone());
        }
    }

    pub(super) fn open_effect_folder(&mut self, place: EffectPlace) {
        let path = match place {
            EffectPlace::Library => {
                let home = self.shelves.home().effects_folder();
                home.map(Path::to_owned)
            }
            EffectPlace::Folder(path) => Some(path),
        };
        match path {
            Some(path) => self.show_folder(&path),
            None => self.state.notify(notices::NO_EFFECTS_FOLDER),
        }
    }

    pub(super) fn show_folder(&mut self, folder: &Path) {
        if let Err(error) = (self.folder_opener)(folder, Box::new(|| {})) {
            let text = format!("The folder could not be opened: {error}.");
            self.state.notify(text);
        }
    }
}

#[cfg(test)]
#[path = "own_effects_tests.rs"]
pub(super) mod tests;
