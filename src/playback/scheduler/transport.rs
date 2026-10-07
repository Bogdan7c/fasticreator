//! Намерения транспорта и возврат presentation payloads остаются у их owners.
use super::*;
use crate::playback::{
    adapter::lifecycle::FrameReturn, clock::PresentationDeadline, seek::SeekTarget,
    time::ProjectTime,
};

/// Незавершённый reset нового audio seek. Пока он не завершён, consumption
/// старой эпохи не опрашивается; retry выполняется до обычного scheduler turn.
#[derive(Clone, Copy)]
pub(super) struct AudioReset {
    epoch: crate::playback::audio::AudioEpoch,
    format: crate::playback::audio::AudioFormat,
    transport: OutputTransport,
}

impl<B: InstanceFactories, T: MonotonicTime + Send + 'static> ProjectScheduler<B, T>
where
    Executor<B>: RetirementOwner + ExternalClockObserver,
{
    pub fn play(
        &mut self,
        audio: &mut impl CommonAudioOutput,
    ) -> Result<ClockSnapshot, SchedulerError> {
        let mut clock = self
            .clock
            .lock()
            .map_err(|_| SchedulerError::PoisonedClock)?;
        if let Some(reset) = &mut self.pending_audio_reset {
            reset.transport = OutputTransport::Playing;
            clock.play().map_err(SchedulerError::Clock)
        } else if clock.audio_epoch().is_some() {
            clock.play_audio(audio).map_err(SchedulerError::Clock)
        } else {
            clock.play().map_err(SchedulerError::Clock)
        }
    }
    pub fn pause(
        &mut self,
        audio: &mut impl CommonAudioOutput,
    ) -> Result<ClockSnapshot, SchedulerError> {
        let mut clock = self
            .clock
            .lock()
            .map_err(|_| SchedulerError::PoisonedClock)?;
        if let Some(reset) = &mut self.pending_audio_reset {
            reset.transport = OutputTransport::Paused;
            clock.pause().map_err(SchedulerError::Clock)
        } else if clock.audio_epoch().is_some() {
            clock.pause_audio(audio).map_err(SchedulerError::Clock)
        } else {
            clock.pause().map_err(SchedulerError::Clock)
        }
    }
    /// Audio seek создаёт новую эпоху. Scheduler на следующем turn пересоздаёт
    /// inputs/workers по S14. Reset выхода отложен до tick: committed seek сразу
    /// получает presentation target, а ошибка reset сохраняет recovery obligation.
    pub fn seek_position(
        &mut self,
        at: ProjectTime,
        audio: &mut impl CommonAudioOutput,
    ) -> Result<ClockSnapshot, SchedulerError> {
        let snapshot = {
            let mut clock = self
                .clock
                .lock()
                .map_err(|_| SchedulerError::PoisonedClock)?;
            // Формат читается до seek: ошибка выхода не должна оставить clock сдвинутым.
            let format = if clock.audio_epoch().is_some() {
                Some(
                    audio
                        .consumption()
                        .map_err(|e| SchedulerError::Clock(ClockError::Audio(e)))?
                        .format,
                )
            } else {
                None
            };
            let snapshot = clock.seek(at).map_err(SchedulerError::Clock)?;
            // Эпоха и формат существуют вместе: audio-режим даёт оба, monotonic — ни одного.
            self.pending_audio_reset =
                clock
                    .audio_epoch()
                    .zip(format)
                    .map(|(epoch, format)| AudioReset {
                        epoch,
                        format,
                        transport: match snapshot.state {
                            ClockState::Playing | ClockState::Buffering => OutputTransport::Playing,
                            ClockState::Ended => OutputTransport::Stopped,
                            ClockState::Paused => OutputTransport::Paused,
                        },
                    });
            snapshot
        };
        self.notify_clock_changed();
        Ok(snapshot)
    }
    /// Ошибка reset замораживает audio clock и сохраняет intent. После recovery
    /// reset повторяется целиком с нулевого consumption, поэтому скачка нет.
    pub(super) fn reset_audio_if_needed(
        &mut self,
        audio: &mut impl CommonAudioOutput,
    ) -> Result<(), SchedulerError> {
        let Some(reset) = self.pending_audio_reset else {
            return Ok(());
        };
        let result = audio
            .start_epoch(reset.epoch, reset.format)
            .and_then(|()| audio.set_transport(reset.transport));
        if let Err(error) = result {
            self.notify_clock_changed();
            return self
                .clock
                .lock()
                .map_err(|_| SchedulerError::PoisonedClock)?
                .observe_audio(Err(error))
                .map(|_| ())
                .map_err(SchedulerError::Clock);
        }
        self.pending_audio_reset = None;
        Ok(())
    }
    pub fn presentation_deadline(
        &mut self,
        at: ProjectTime,
    ) -> Result<PresentationDeadline, SchedulerError> {
        self.clock
            .lock()
            .map_err(|_| SchedulerError::PoisonedClock)?
            .presentation_deadline(at)
            .map_err(SchedulerError::Clock)
    }
    /// Absent сохраняет intent у presentation до install. Full сохраняет latest
    /// команду в lifecycle, не порождая новую работу на каждом UI tick.
    pub fn seek_source(&mut self, target: SeekTarget) -> Result<SubmitOutcome, SchedulerError> {
        let clip = target.key.clip();
        let Some(instance) = self.instances.get_mut(&clip).filter(|i| !i.retiring) else {
            return Ok(SubmitOutcome::Absent);
        };
        let Some(source) = instance.lifecycle.current_source() else {
            return Ok(SubmitOutcome::Absent);
        };
        let command = CommandEnvelope {
            id: self
                .commands
                .issue()
                .map_err(|_| SchedulerError::IdentityExhausted)?,
            command: PlaybackCommand::Seek { source, target },
        };
        let outcome = instance.lifecycle.try_submit_current(command);
        // EOF старой seek эпохи не закрывает новую цель в том же clip, но сбрасывается
        // только когда цель реально принята (Accepted) либо удержана lifecycle (QueueFull).
        if matches!(
            outcome,
            SubmitOutcome::Accepted | SubmitOutcome::QueueFull(_)
        ) {
            instance.eof = false;
        }
        if matches!(outcome, SubmitOutcome::Accepted) {
            instance.transport = None;
        }
        Ok(outcome)
    }
    /// Поиск включает retiring instance: last/future frame может пережить boundary.
    pub fn return_frame(
        &mut self,
        source: SourceIdentity,
        frame: <Executor<B> as PlaybackExecutor>::Frame,
    ) -> FrameReturn<<Executor<B> as PlaybackExecutor>::Frame> {
        match self.instances.get_mut(&source.clip) {
            Some(instance) => instance.lifecycle.return_frame(source, frame),
            None => FrameReturn::UnknownOwner(frame),
        }
    }
}
