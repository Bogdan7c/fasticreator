//! Эффекты из папки пользователя: какие из них ждут пробы, чем она кончилась, и показ папки. Саму папку читает хозяин полок, а пробует служба `effect.check`.
use super::EditorApp;
use crate::{
    effect_library::{EffectProblem, Snapshot, Verdict},
    effect_trial::{EffectStanding, Sought},
    ui::{left_library::EffectPlace, notices},
};
use std::{path::Path, sync::Arc};

impl EditorApp {
    /// Папка эффектов стала другой: новое идёт на пробу.
    pub(super) fn take_effects(&mut self, found: Arc<Snapshot>) {
        // О переменах на других полках библиотеке эффектов знать незачем: проба не повторяется.
        if !self.effect_checks.is_new(&found) {
            return;
        }
        let candidates = self.state.effects.take(Snapshot::clone(&found));
        let known = &self.engine_ports.ahead().effects;
        known.seek(Sought::Library, candidates);
    }

    /// Забирает итоги проб.
    pub(super) fn follow_own_trials(&mut self) {
        let known = self.engine_ports.ahead().effects.clone();
        let checks = &self.effect_checks;
        self.state.effects.settle(|effect| {
            // Без пробы в библиотеку не попасть: нет итога — значит, его ещё ждут.
            match checks.standing(&known, effect) {
                None | Some(EffectStanding::Checking) => Verdict::Waiting,
                Some(EffectStanding::Passed(_)) => Verdict::Works,
                Some(EffectStanding::Refused(refusal)) => Verdict::Refused(EffectProblem {
                    text: notices::own_refusal_text(&refusal),
                    can_check_again: refusal.can_change(),
                }),
            }
        });
    }

    pub(super) fn check_own_effect_again(&mut self, folder: &str) {
        if let Some(effect) = self.state.effects.candidate(folder).cloned() {
            self.check_effect_again(&effect);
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
