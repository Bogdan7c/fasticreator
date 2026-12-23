//! Проба незнакомых эффектов глазами окна: пояснение в инспекторе и сообщение об отказе.
use super::EditorApp;
use crate::{
    effect_trial::{EffectStanding, Refusal, unfamiliar_effects},
    model::{creative::EffectKind, ids::EffectId, project::Project},
    state::effect_note::{EffectNote, NoteAction},
    ui::notices,
};
use media_engine::{effect_cost::EffectCost, timeline::PixelSize};
use std::{collections::BTreeSet, time::Duration};

impl EditorApp {
    /// Обновляет пояснения к эффектам выбранных клипов: о других в окне не говорится.
    pub(super) fn follow_effect_trials(&mut self) {
        let news = self.playback.take_effect_news();
        self.follow_effect_folder();
        let document = self.controller.document();
        if !news.is_empty() {
            // Об эффекте из папки, которого в монтаже нет, говорит сама библиотека.
            let used = unfamiliar_effects(document);
            let refused = news.iter().filter(|news| used.contains(&news.effect));
            // Один отказ — одно сообщение: негодный эффект мог лежать на сотне клипов.
            let names = refused.map(|news| news.effect.name()).collect();
            if let Some(text) = notices::refused_effects_text(names) {
                self.state.notify(text);
            }
        }
        let selected = self.state.selection().clips().iter();
        let clips = selected.filter_map(|clip| document.clip(*clip));
        let instances = clips.flat_map(|clip| clip.effects().instances());
        let notes = instances.filter_map(|instance| {
            let settings = instance.kind().settings()?;
            let standing = self.playback.effect_standing(settings.effect())?;
            Some((instance.id(), self.effect_note(standing)?))
        });
        self.state.effect_notes = notes.collect();
    }

    /// `None`: эффект проверен и успевает за проигрыванием, говорить не о чем.
    fn effect_note(&self, standing: &EffectStanding) -> Option<EffectNote> {
        match standing {
            EffectStanding::Checking => Some(EffectNote::plain(notices::EFFECT_IS_CHECKED)),
            EffectStanding::Passed(cost) => {
                let time = self.slow_frame(*cost)?;
                Some(EffectNote::plain(notices::heavy_effect_text(time)))
            }
            EffectStanding::Refused(refusal) => Some(EffectNote {
                text: notices::refusal_text(refusal),
                details: notices::refusal_details(refusal),
                action: match refusal {
                    // Тот же код на том же драйвере даст тот же ответ.
                    Refusal::Broken { .. } => None,
                    Refusal::Interrupted | Refusal::NotStarted(_) => Some(NoteAction::CheckAgain),
                },
            }),
        }
    }

    /// Сколько эффект рисует кадр проекта. `None`: успевает за частотой кадров.
    fn slow_frame(&self, cost: EffectCost) -> Option<Duration> {
        let settings = self.controller.document().settings();
        let size = settings.frame_size();
        let time = cost.frame_time(PixelSize {
            width: size.width(),
            height: size.height(),
        });
        let frame = settings.frame_rate().frame_duration().as_secs_f64();
        (time.as_secs_f64() > frame).then_some(time)
    }

    /// Ждёт итогов и забирает их, как это сделал бы разбуженный кадр.
    #[cfg(test)]
    pub(super) fn wait_for_effect_trials(&mut self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while self.playback.is_checking_effects() {
            assert!(std::time::Instant::now() < deadline, "проба не кончается");
            std::thread::sleep(Duration::from_millis(1));
            self.follow_effect_trials();
        }
    }

    /// Проверяет эффект заново по просьбе человека.
    pub(super) fn check_effect_again(&mut self, effect: EffectId) {
        let mut clips = self.controller.document().clips_everywhere();
        let instance = clips.find_map(|clip| clip.effects().instance(effect));
        let settings = instance.and_then(|instance| instance.kind().settings());
        if let Some(settings) = settings {
            let effect = settings.effect().clone();
            self.playback.check_effect_again(effect);
        }
    }
}

/// Эффекты проекта, которых эта программа не знает и копию которых прочитать не смогла.
pub(super) fn missing_effects(document: &Project) -> Vec<String> {
    let clips = document.clips_everywhere();
    let instances = clips.flat_map(|clip| clip.effects().instances());
    let names: BTreeSet<&str> = instances
        .filter_map(|instance| match instance.kind() {
            EffectKind::Unknown(effect) => Some(effect.kind_id.as_str()),
            EffectKind::Catalog(_) | EffectKind::Lut(_) => None,
        })
        .collect();
    names.into_iter().map(str::to_owned).collect()
}

#[cfg(test)]
#[path = "effect_check_tests.rs"]
mod tests;
