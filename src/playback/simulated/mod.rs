//! Явно синтетический continuous producer. Файлы, decoder и GPU здесь отсутствуют.
mod image;
mod install;
#[cfg(test)]
mod tests;
mod worker;

use crate::model::ids::{ClipId, MediaId};
use crate::playback::{adapter::InstallError, audio::InputPort, scheduler::InstanceFactories};
pub use install::Factory;
use player_core::{ExternalPresentationClock, MediaInstanceId};
use std::{
    collections::BTreeSet,
    num::{NonZeroU64, NonZeroUsize},
    sync::{Arc, Mutex},
};
pub use worker::{SyntheticFrame, Worker};

/// Конфигурация work/poll бюджетов принадлежит composition root приложения.
#[derive(Debug, Clone)]
pub struct PlaybackConfig {
    pub source_limit: NonZeroUsize,
    pub polls_per_source: NonZeroUsize,
    pub turns_per_frame: NonZeroUsize,
    pub command_capacity: NonZeroUsize,
    pub cleanup_turn_limit: NonZeroUsize,
    pub audio_capacity_frames: u64,
    pub progress_interval: std::time::Duration,
}
impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            source_limit: NonZeroUsize::new(16).unwrap(),
            polls_per_source: NonZeroUsize::new(8).unwrap(),
            turns_per_frame: NonZeroUsize::new(8).unwrap(),
            command_capacity: NonZeroUsize::new(16).unwrap(),
            cleanup_turn_limit: NonZeroUsize::new(32).unwrap(),
            audio_capacity_frames: 48_000,
            progress_interval: std::time::Duration::from_millis(16),
        }
    }
}
/// Сценарий producer отличается от finite MediaService provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scenario {
    #[default]
    Ready,
    Pending,
    Offline,
    Unsupported,
    Failed,
}
#[derive(Default)]
struct Controls {
    /// Сколько media instance id уже выдано; следующий id — это значение плюс один.
    issued_media_instances: u64,
    scenario: Scenario,
    offline: BTreeSet<MediaId>,
    commands: u64,
    frames: u64,
    #[cfg(test)]
    returned: u64,
    #[cfg(test)]
    late_on_release: bool,
    #[cfg(test)]
    late_queued: u64,
}
#[derive(Clone, Default)]
pub struct SimulationControl(Arc<Mutex<Controls>>);
impl SimulationControl {
    #[cfg(test)]
    pub fn return_count(&self) -> u64 {
        self.0.lock().expect("simulation control").returned
    }
    #[cfg(test)]
    pub fn queue_late_frame_on_release(&self) {
        self.0.lock().expect("simulation control").late_on_release = true;
    }
    #[cfg(test)]
    pub fn late_frame_count(&self) -> u64 {
        self.0.lock().expect("simulation control").late_queued
    }
    /// Выдаёт уникальный в рамках симуляции `MediaInstanceId`: два instance одного
    /// проекта не должны делить identity (раньше он был зашит как 1).
    pub(super) fn issue_media_instance(&self) -> Result<MediaInstanceId, InstallError> {
        let mut controls = self
            .0
            .lock()
            .map_err(|_| InstallError::Protocol("simulation control is poisoned"))?;
        let next = controls
            .issued_media_instances
            .checked_add(1)
            .and_then(NonZeroU64::new)
            .ok_or(InstallError::Protocol("media instance ids are exhausted"))?;
        controls.issued_media_instances = next.get();
        Ok(MediaInstanceId::from_non_zero(next))
    }
    pub fn set_scenario(&self, scenario: Scenario) {
        self.0.lock().expect("simulation control").scenario = scenario;
    }
    pub fn scenario(&self) -> Scenario {
        self.0.lock().expect("simulation control").scenario
    }
    pub fn set_offline(&self, media: impl IntoIterator<Item = MediaId>) {
        self.0.lock().expect("simulation control").offline = media.into_iter().collect();
    }
    pub fn commands(&self) -> u64 {
        self.0.lock().expect("simulation control").commands
    }
    pub fn frames(&self) -> u64 {
        self.0.lock().expect("simulation control").frames
    }
    pub fn is_offline(&self, media: MediaId) -> bool {
        self.0
            .lock()
            .expect("simulation control")
            .offline
            .contains(&media)
    }
}
pub struct Factories {
    control: SimulationControl,
    command_capacity: NonZeroUsize,
}
impl Factories {
    pub fn new(control: SimulationControl, command_capacity: NonZeroUsize) -> Self {
        Self {
            control,
            command_capacity,
        }
    }
}
impl InstanceFactories for Factories {
    type Factory = Factory;
    fn create(
        &mut self,
        clip: ClipId,
        clock: Arc<dyn ExternalPresentationClock>,
        _: Option<InputPort>,
    ) -> Result<Factory, InstallError> {
        Ok(Factory {
            clip,
            clock,
            control: self.control.clone(),
            command_capacity: self.command_capacity,
        })
    }
}
