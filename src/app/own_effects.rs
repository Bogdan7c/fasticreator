//! Эффекты из папки пользователя: слежение, проба и показ папки.
use super::EditorApp;
use crate::{
    effect_library::{EffectFolder, EffectProblem, Verdict},
    effect_trial::{EffectStanding, Refusal},
    ui::{left_library::EffectPlace, notices},
};
use anyhow::Context as _;
use media_engine::playback::Wake;

const EFFECTS_FOLDER: &str = "effects";

impl EditorApp {
    /// Начинает следить за папкой эффектов. Без домашней папки остаются встроенные.
    pub(super) fn watch_own_effects(&mut self, wake: Wake) -> anyhow::Result<()> {
        let Some(home) = &self.data_folder else {
            return Ok(());
        };
        let every = self.config.background.effect_folder_interval;
        let folder = EffectFolder::watch(home.join(EFFECTS_FOLDER), every, wake)
            .context("Не удалось запустить слежение за папкой эффектов")?;
        self.effect_folder = Some(folder);
        Ok(())
    }

    /// Забирает новости папки и итоги проб.
    pub(super) fn follow_effect_folder(&mut self) {
        let news = self.effect_folder.as_ref().and_then(EffectFolder::news);
        if let Some(snapshot) = news {
            let candidates = self.state.effects.take(snapshot);
            self.playback.try_effects(candidates);
        }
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
        let path = match &place {
            EffectPlace::Library => self.effect_folder.as_ref().map(EffectFolder::path),
            EffectPlace::Effect(path) => Some(path.as_path()),
        };
        let opened = path.map(self.folder_opener);
        match opened {
            Some(Ok(())) => {}
            Some(Err(error)) => {
                let text = format!("The folder could not be opened: {error}.");
                self.state.notify(text);
            }
            None => self
                .state
                .notify("There is no home folder to keep effects in."),
        }
    }
}

#[cfg(test)]
#[path = "own_effects_tests.rs"]
mod tests;
