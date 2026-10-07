//! Один instance проецирует общий clock в source-time. Ни seek, ни clock master worker-а.
use super::clock::{ClockState, MonotonicTime, PresentationDeadline, ProjectClock};
use crate::model::time::{
    TICKS_PER_SECOND, Time,
    mapping::{ClipTimeMapping, SourceTime},
};
use player_core::{
    ExternalPresentationClock, PlayerError, PlayerErrorKind, PlayerResult,
    PresentationClockPosition, PresentationClockState, SourcePresentationDeadline,
};
use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// Host сохраняет ownership ProjectClock; bridge владеет лишь ссылкой и immutable mapping.
/// Worker reads не меняют transport, очередь audio, epochs или монтажный документ.
pub struct SourceClockBridge<T> {
    clock: Arc<Mutex<ProjectClock<T>>>,
    mapping: ClipTimeMapping,
}
impl<T: MonotonicTime> SourceClockBridge<T> {
    pub fn new(clock: Arc<Mutex<ProjectClock<T>>>, mapping: ClipTimeMapping) -> Self {
        Self { clock, mapping }
    }
    fn clock(&self) -> PlayerResult<MutexGuard<'_, ProjectClock<T>>> {
        self.clock
            .lock()
            .map_err(|_| clock_error("Project clock lock is poisoned"))
    }
}
impl<T: MonotonicTime + Send> ExternalPresentationClock for SourceClockBridge<T> {
    fn position_at(&self, _observed_at: Instant) -> PlayerResult<PresentationClockPosition> {
        // ProjectClock использует свой неизменный monotonic origin, а не cadence worker-а.
        // Worker только проецирует время (peek): переходы Ended/anchor делает владелец.
        let snapshot = self.clock()?.peek_snapshot().map_err(clock_error)?;
        let source = self
            .mapping
            .source_at(snapshot.position)
            .map_err(clock_error)?;
        Ok(PresentationClockPosition {
            source_position: source_duration(source)?,
            state: if snapshot.state == ClockState::Playing {
                PresentationClockState::Advancing
            } else {
                PresentationClockState::Frozen
            },
        })
    }
    fn position_after_wall_delay(
        &self,
        _observed_at: Instant,
        delay: Duration,
    ) -> PlayerResult<Duration> {
        let project = self
            .clock()?
            .peek_position_after_wall_delay(delay)
            .map_err(clock_error)?;
        source_duration(self.mapping.source_at(project).map_err(clock_error)?)
    }
    fn deadline(
        &self,
        _observed_at: Instant,
        target: Duration,
    ) -> PlayerResult<SourcePresentationDeadline> {
        let source = source_time(target)?;
        // Цель вне области значений mapping (overflow обратной проекции) — это «вне
        // диапазона часов», а не авария часов: worker не должен считать её фатальной.
        let Ok(mut project) = self.mapping.project_at(source) else {
            return Ok(SourcePresentationDeadline::OutsideClockRange);
        };
        // Inverse nearest rounding не должен назначить показ до source target.
        match self.mapping.source_at(project) {
            Ok(back) if back < source => {
                let Ok(shifted) = project.time().checked_add(Time::from_ticks(1)) else {
                    return Ok(SourcePresentationDeadline::OutsideClockRange);
                };
                project = crate::model::time::mapping::ProjectTime::new(shifted);
            }
            Ok(_) => {}
            Err(_) => return Ok(SourcePresentationDeadline::OutsideClockRange),
        }
        let clock = self.clock()?;
        // Сравниваем source target до inverse rounding: уже наступивший PTS всегда Due.
        let current = clock.peek_snapshot().map_err(clock_error)?;
        // Позиция часов может лежать до начала source-окна клипа (отрицательный
        // source, preroll): тогда сравнивать нечего, цель заведомо в будущем.
        let current_source = self
            .mapping
            .source_at(current.position)
            .ok()
            .and_then(|source| source_duration(source).ok());
        if current_source.is_some_and(|current_source| target <= current_source) {
            return Ok(SourcePresentationDeadline::Due);
        }
        match clock
            .peek_presentation_deadline(project)
            .map_err(clock_error)?
        {
            PresentationDeadline::Due => Ok(SourcePresentationDeadline::Due),
            PresentationDeadline::After(delay) => Ok(SourcePresentationDeadline::After(delay)),
            PresentationDeadline::Frozen => Ok(SourcePresentationDeadline::Frozen),
            PresentationDeadline::OutsideProject => {
                Ok(SourcePresentationDeadline::OutsideClockRange)
            }
        }
    }
}
fn clock_error(error: impl std::fmt::Debug) -> PlayerError {
    PlayerError::new(
        PlayerErrorKind::PresentationClockUnavailable,
        format!("{error:?}"),
    )
}
/// Signed preroll нельзя молча заменить нулём при переходе к Duration API ядра.
fn source_duration(source: SourceTime) -> PlayerResult<Duration> {
    let ticks = u128::try_from(source.time().ticks()).map_err(clock_error)?;
    let nanos = ticks * 1_000_000_000 / TICKS_PER_SECOND as u128;
    Ok(Duration::new(
        (nanos / 1_000_000_000) as u64,
        (nanos % 1_000_000_000) as u32,
    ))
}
fn source_time(duration: Duration) -> PlayerResult<SourceTime> {
    let ticks = (duration.as_nanos() * TICKS_PER_SECOND as u128).div_ceil(1_000_000_000);
    Ok(SourceTime::new(Time::from_ticks(
        i64::try_from(ticks).map_err(clock_error)?,
    )))
}
#[cfg(test)]
mod tests;
