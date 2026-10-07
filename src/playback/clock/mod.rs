//! Общие часы без аудио. Ни UI, ни worker не прибавляют к ним своё delta time.
//! Legacy PlayerState остаётся только в старом UI route до S16; смешивать owners нельзя.
use std::time::Duration;

use crate::model::time::{TICKS_PER_SECOND, Time, mapping::ProjectTime};

mod audio;
mod monotonic;
pub use monotonic::MonotonicTime;
// Production-источник времени предоставляет host (app/shell); системные часы нужны только тестам.
#[cfg(test)]
pub use monotonic::SystemMonotonicTime;

/// Состояние транспорта. Buffering сохраняет намерение Play, но замораживает время.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockState {
    Paused,
    Playing,
    Buffering,
    Ended,
}

/// Наблюдаемая позиция проекта; не requested seek и не actual frame PTS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockSnapshot {
    pub position: ProjectTime,
    pub state: ClockState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockError {
    /// Длительность проекта не может быть отрицательной.
    NegativeDuration,
    /// Seek вне закрытого диапазона [0, duration] отвергается без clamp.
    PositionOutOfRange,
    /// Отсутствующий/отказавший источник времени: транспорт не изменяется.
    TimeSourceUnavailable,
    /// Источник вернулся назад относительно последнего успешного наблюдения.
    MonotonicRegression,
    Audio(crate::playback::audio::AudioError),
}

/// Намерение presentation: опоздавший кадр не получает искусственную задержку.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentationDeadline {
    /// Цель уже наступила; решение о пропуске позднего кадра принадлежит scheduler.
    Due,
    /// Осталось монотонное время до цели; значение округлено вверх до наносекунды.
    After(Duration),
    /// Будущая цель не наступит, пока транспорт заморожен.
    Frozen,
    /// Presentation принимает только [0, duration), в отличие от Seek на EOF.
    OutsideProject,
}

/// Кто перевёл транспорт в Buffering. От этого зависит, кто вправе снять паузу:
/// audio-отчёт может выйти только из «своего» буферинга, но не из запрошенного host-ом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BufferingReason {
    /// Явный `begin_buffering`: снимается только `end_buffering`/`pause`.
    Requested,
    /// Underrun либо ошибка выхода: снимается следующим хорошим audio-отчётом.
    AudioHealth,
}

/// Владелец транспорта и anchor. Duration::ZERO означает пустой диапазон проекта.
pub struct ProjectClock<T> {
    time_source: T,
    duration: Time,
    snapshot: ClockSnapshot,
    anchor_time: Duration,
    anchor_position: ProjectTime,
    last_observed: Duration,
    audio: Option<audio::AudioAnchor>,
    audio_epoch_serial: u64,
    /// Осмысленно только пока `snapshot.state == Buffering`.
    buffering_reason: BufferingReason,
}

impl<T: MonotonicTime> ProjectClock<T> {
    pub fn new(duration: Time, time_source: T) -> Result<Self, ClockError> {
        if duration.is_negative() {
            return Err(ClockError::NegativeDuration);
        }
        let now = time_source.now()?;
        let position = ProjectTime::new(Time::ZERO);
        Ok(Self {
            time_source,
            duration,
            snapshot: ClockSnapshot {
                position,
                state: if duration == Time::ZERO {
                    ClockState::Ended
                } else {
                    ClockState::Paused
                },
            },
            anchor_time: now,
            anchor_position: position,
            last_observed: now,
            audio: None,
            audio_epoch_serial: 0,
            buffering_reason: BufferingReason::Requested,
        })
    }

    /// Опрос не переустанавливает anchor: дробные тики не теряются между вызовами.
    pub fn snapshot(&mut self) -> Result<ClockSnapshot, ClockError> {
        let now = self.observe_time()?;
        self.advance(now);
        Ok(self.snapshot)
    }

    /// Чистая проекция на текущий момент для чтений вне владельца (worker thread):
    /// не двигает `last_observed`, не переводит transport в Ended и не пишет snapshot.
    /// Переходы состояния остаются за владельцем, который вызывает `snapshot()`.
    pub fn peek_snapshot(&self) -> Result<ClockSnapshot, ClockError> {
        let now = self.sample_time()?;
        Ok(self.projected_snapshot(now))
    }

    /// На EOF Play не перематывает неявно: для повторного запуска требуется Seek.
    pub fn play(&mut self) -> Result<ClockSnapshot, ClockError> {
        self.transition(ClockState::Playing)
    }
    /// Сохраняет актуальную позицию и отменяет намерение автоматического resume.
    pub fn pause(&mut self) -> Result<ClockSnapshot, ClockError> {
        self.transition(ClockState::Paused)
    }
    /// Замораживает только Playing; завершённый/paused transport не запускается.
    pub fn begin_buffering(&mut self) -> Result<ClockSnapshot, ClockError> {
        let now = self.observe_time()?;
        self.advance(now);
        if self.snapshot.state == ClockState::Playing {
            self.reanchor(now, ClockState::Buffering);
            self.buffering_reason = BufferingReason::Requested;
        }
        Ok(self.snapshot)
    }
    /// Новый anchor исключает накопленное время простоя. Pause отменяет auto-resume.
    pub fn end_buffering(&mut self) -> Result<ClockSnapshot, ClockError> {
        let now = self.observe_time()?;
        self.advance(now);
        if self.snapshot.state == ClockState::Buffering {
            self.reanchor(now, ClockState::Playing);
        }
        Ok(self.snapshot)
    }
    /// Seek разрешён в [0, duration], включая EOF. Неверная цель ничего не меняет.
    /// Playing/Buffering сохраняются; уход с EOF начинает paused transport.
    pub fn seek(&mut self, target: ProjectTime) -> Result<ClockSnapshot, ClockError> {
        if target.time().is_negative() || target.time() > self.duration {
            return Err(ClockError::PositionOutOfRange);
        }
        let next_epoch = if self.audio.is_some() {
            Some(
                self.audio_epoch_serial
                    .checked_add(1)
                    .ok_or(ClockError::Audio(
                        crate::playback::audio::AudioError::CounterOverflow,
                    ))?,
            )
        } else {
            None
        };
        let now = self.observe_time()?;
        self.advance(now);
        let state = if target.time() == self.duration {
            ClockState::Ended
        } else if self.snapshot.state == ClockState::Ended {
            ClockState::Paused
        } else {
            self.snapshot.state
        };
        self.snapshot.position = target;
        // next_epoch заранее проверен выше и есть ровно тогда, когда включён audio-режим.
        if let (Some(audio), Some(epoch)) = (&mut self.audio, next_epoch) {
            audio.reset_after_seek(target, epoch);
            self.audio_epoch_serial = epoch;
        }
        self.reanchor(now, state);
        Ok(self.snapshot)
    }

    /// Одна project-time цель для scheduler; source mapping выполняется вне часов.
    /// Будущая цель в paused/buffering не имеет deadline до возобновления.
    pub fn presentation_deadline(
        &mut self,
        target: ProjectTime,
    ) -> Result<PresentationDeadline, ClockError> {
        let now = self.observe_time()?;
        self.advance(now);
        Ok(self.deadline_at(now, target))
    }

    /// То же, что `presentation_deadline`, но без записи состояния (см. `peek_snapshot`).
    pub fn peek_presentation_deadline(
        &self,
        target: ProjectTime,
    ) -> Result<PresentationDeadline, ClockError> {
        let now = self.sample_time()?;
        Ok(self.deadline_at(now, target))
    }

    /// Read-only прогноз для presentation; transport/EOF не меняются от будущего времени.
    /// Audio consumption не предсказывается, даже при Playing.
    pub fn position_after_wall_delay(
        &mut self,
        delay: Duration,
    ) -> Result<ProjectTime, ClockError> {
        let now = self.observe_time()?;
        self.advance(now);
        Ok(self.position_after_delay_at(now, delay))
    }

    /// То же, что `position_after_wall_delay`, но без записи состояния (см. `peek_snapshot`).
    pub fn peek_position_after_wall_delay(
        &self,
        delay: Duration,
    ) -> Result<ProjectTime, ClockError> {
        let now = self.sample_time()?;
        Ok(self.position_after_delay_at(now, delay))
    }

    fn deadline_at(&self, now: Duration, target: ProjectTime) -> PresentationDeadline {
        if target.time().is_negative() || target.time() >= self.duration {
            return PresentationDeadline::OutsideProject;
        }
        let snapshot = self.projected_snapshot(now);
        if target <= snapshot.position {
            return PresentationDeadline::Due;
        }
        if snapshot.state != ClockState::Playing {
            return PresentationDeadline::Frozen;
        }
        if self.audio.is_some() {
            // Будущее потребление неизвестно; scheduler ждёт следующего отчёта.
            return PresentationDeadline::Frozen;
        }
        // Целимся в anchor, а не в округлённый snapshot: polling не сдвигает deadline.
        let ticks = (target.time().ticks() - self.anchor_position.time().ticks()) as u128;
        let nanos = (ticks * 1_000_000_000).div_ceil(TICKS_PER_SECOND as u128);
        let elapsed = (now - self.anchor_time).as_nanos();
        let remaining = nanos.saturating_sub(elapsed);
        PresentationDeadline::After(Duration::new(
            (remaining / 1_000_000_000) as u64,
            (remaining % 1_000_000_000) as u32,
        ))
    }

    fn position_after_delay_at(&self, now: Duration, delay: Duration) -> ProjectTime {
        let snapshot = self.projected_snapshot(now);
        if self.audio.is_some() || snapshot.state != ClockState::Playing {
            return snapshot.position;
        }
        // Clamp до преобразования в i64; Duration::MAX не требует float/saturation.
        let elapsed = (now - self.anchor_time).as_nanos() + delay.as_nanos();
        let ticks = elapsed * TICKS_PER_SECOND as u128 / 1_000_000_000;
        let remaining = (self.duration.ticks() - self.anchor_position.time().ticks()) as u128;
        ProjectTime::new(if ticks >= remaining {
            self.duration
        } else {
            Time::from_ticks(self.anchor_position.time().ticks() + ticks as i64)
        })
    }

    fn transition(&mut self, state: ClockState) -> Result<ClockSnapshot, ClockError> {
        let now = self.observe_time()?;
        self.advance(now);
        // Повторный Play сохраняет дробный остаток и не снимает buffering.
        if self.snapshot.state != ClockState::Ended
            && self.snapshot.state != state
            && !(state == ClockState::Playing && self.snapshot.state == ClockState::Buffering)
        {
            self.reanchor(now, state);
        }
        Ok(self.snapshot)
    }
    /// Читает источник времени и проверяет монотонность, ничего не записывая.
    fn sample_time(&self) -> Result<Duration, ClockError> {
        let now = self.time_source.now()?;
        if now < self.last_observed {
            return Err(ClockError::MonotonicRegression);
        }
        Ok(now)
    }
    fn observe_time(&mut self) -> Result<Duration, ClockError> {
        let now = self.sample_time()?;
        self.last_observed = now;
        Ok(now)
    }
    fn advance(&mut self, now: Duration) {
        self.snapshot = self.projected_snapshot(now);
    }
    /// Чистая функция «каким был бы snapshot в момент `now`»; единственная формула
    /// продвижения, общая для владельца (`advance`) и worker-чтений (`peek_*`).
    fn projected_snapshot(&self, now: Duration) -> ClockSnapshot {
        if self.audio.is_some() || self.snapshot.state != ClockState::Playing {
            return self.snapshot;
        }
        // u128 вмещает весь Duration×tick-rate; clamp до i64 исключает overflow.
        let ticks = (now - self.anchor_time).as_nanos() * TICKS_PER_SECOND as u128 / 1_000_000_000;
        let remaining = (self.duration.ticks() - self.anchor_position.time().ticks()) as u128;
        if ticks >= remaining {
            ClockSnapshot {
                position: ProjectTime::new(self.duration),
                state: ClockState::Ended,
            }
        } else {
            ClockSnapshot {
                position: ProjectTime::new(Time::from_ticks(
                    self.anchor_position.time().ticks() + ticks as i64,
                )),
                state: ClockState::Playing,
            }
        }
    }
    fn reanchor(&mut self, now: Duration, state: ClockState) {
        self.anchor_time = now;
        self.anchor_position = self.snapshot.position;
        self.snapshot.state = state;
    }
}

#[cfg(test)]
mod tests;
