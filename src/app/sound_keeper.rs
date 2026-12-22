//! Владелец автоматики звука: помнит, что услышано в файлах, и держит готовые кривые.
//!
//! Слушает файлы медиасервис, той же работой, что рисует форму волны. Здесь решается только,
//! каких файлов ещё не хватает и пора ли пересчитать кривые.
use crate::engine::automation::{Hearing, SoundAutomation};
use crate::engine::plan::PlaybackPlan;
use crate::media::payload::Waveform;
use crate::model::media::MediaContentKey;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct SoundKeeper {
    hearing: Hearing,
    /// Сколько было известно, когда считались кривые.
    considered: u64,
    automation: Arc<SoundAutomation>,
    /// Файлы открытого монтажа, которых ещё никто не слышал.
    unheard: Vec<MediaContentKey>,
}

impl SoundKeeper {
    /// Другой проект: номера материалов в нём свои, прежние выводы к ним не относятся.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    /// Услышано ли что-то новое с прошлого расчёта.
    pub(super) fn has_news(&self) -> bool {
        self.hearing.version() != self.considered
    }

    /// Пересчитывает кривые под монтаж `plan`. Отвечает, стали ли они другими.
    pub(super) fn consider(&mut self, plan: &PlaybackPlan) -> bool {
        self.considered = self.hearing.version();
        self.unheard = self.hearing.unheard(plan);
        let automation = SoundAutomation::of(plan, &self.hearing);
        let changed = *self.automation != automation;
        if changed {
            self.automation = Arc::new(automation);
        }
        changed
    }

    pub(super) fn automation(&self) -> &Arc<SoundAutomation> {
        &self.automation
    }

    pub(super) fn hearing(&self) -> &Hearing {
        &self.hearing
    }

    pub(super) fn unheard(&self) -> &[MediaContentKey] {
        &self.unheard
    }

    pub(super) fn learn(&mut self, content: MediaContentKey, waveform: &Waveform) {
        self.hearing.learn(content, waveform.loudness());
    }
}
