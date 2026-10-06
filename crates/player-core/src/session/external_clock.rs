//! Выбор clock mode и fail-closed чтение external boundary.
use super::PlayerSession;
use crate::{
    PlayerError, PlayerErrorKind, PlayerResult, PresentationClockMode, PresentationClockPosition,
    PresentationClockState, SourcePresentationDeadline,
};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

/// Ошибки read-only planner сохраняются до ближайшего tick, который публикует fatal event.
/// RefCell не меняет clock или pipeline: worker остаётся единственным владельцем session.
#[derive(Default)]
pub(super) struct PresentationClockRuntime {
    mode: PresentationClockMode,
    fault: RefCell<Option<PlayerError>>,
}
impl PresentationClockRuntime {
    fn read<T>(
        &self,
        query: impl FnOnce(&dyn crate::ExternalPresentationClock) -> PlayerResult<T>,
    ) -> Option<T> {
        if self.fault.borrow().is_some() {
            return None;
        }
        let result = match &self.mode {
            PresentationClockMode::InternalStandalone => return None,
            PresentationClockMode::External(clock) => query(clock.as_ref()),
            PresentationClockMode::ExternalUnavailable => Err(PlayerError::new(
                PlayerErrorKind::PresentationClockUnavailable,
                "External presentation clock is absent",
            )),
        };
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.fault.borrow_mut().get_or_insert(error);
                None
            }
        }
    }
}
impl PlayerSession {
    /// Создаёт пустую session с выбранным master. После install режим не меняется.
    pub fn with_presentation_clock(mode: PresentationClockMode) -> Self {
        Self {
            presentation_clock: PresentationClockRuntime {
                mode,
                fault: RefCell::new(None),
            },
            ..Self::default()
        }
    }
    /// Worker composition: audio factories сохраняются для standalone режима.
    pub fn with_audio_factories_and_presentation_clock(
        decoder: std::sync::Arc<dyn crate::AudioDecoderFactory>,
        output: std::sync::Arc<dyn crate::AudioOutputFactory>,
        mode: PresentationClockMode,
    ) -> Self {
        Self {
            audio_decoder_factory: decoder,
            audio_output_factory: output,
            ..Self::with_presentation_clock(mode)
        }
    }
    pub(crate) fn uses_external_presentation_clock(&self) -> bool {
        !matches!(
            self.presentation_clock.mode,
            PresentationClockMode::InternalStandalone
        )
    }
    pub(crate) fn external_clock_position(&self, now: Instant) -> PresentationClockPosition {
        self.presentation_clock
            .read(|clock| clock.position_at(now))
            .unwrap_or(PresentationClockPosition {
                source_position: self.current_source_position,
                state: PresentationClockState::Frozen,
            })
    }
    pub(crate) fn external_clock_projection(&self, now: Instant, delay: Duration) -> Duration {
        self.presentation_clock
            .read(|clock| clock.position_after_wall_delay(now, delay))
            .unwrap_or(self.current_source_position)
    }
    pub(crate) fn external_clock_deadline(
        &self,
        now: Instant,
        target: Duration,
    ) -> SourcePresentationDeadline {
        self.presentation_clock
            .read(|clock| clock.deadline(now, target))
            .unwrap_or(SourcePresentationDeadline::Frozen)
    }
    pub(crate) fn external_clock_fault_pending(&self) -> bool {
        self.presentation_clock.fault.borrow().is_some()
    }
    pub(super) fn take_external_clock_fault(&self) -> Option<PlayerError> {
        self.presentation_clock.fault.borrow_mut().take()
    }
}
