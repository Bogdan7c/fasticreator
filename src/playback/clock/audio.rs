//! Sample anchor принадлежит часам; выход лишь сообщает факт потребления.
use super::*;
use crate::playback::audio::{
    AudioEpoch, AudioError, AudioFormat, ConsumptionReport, OutputHealth,
};

pub(super) struct AudioAnchor {
    epoch: AudioEpoch,
    format: AudioFormat,
    consumed: u64,
    origin_frames: u64,
    origin_position: ProjectTime,
}
impl AudioAnchor {
    pub(super) fn reset_after_seek(&mut self, target: ProjectTime, epoch: u64) {
        self.epoch = AudioEpoch(epoch);
        self.origin_position = target;
        self.consumed = 0;
        self.origin_frames = 0;
    }
}
impl<T: MonotonicTime> ProjectClock<T> {
    /// Переключение сохраняет текущую позицию; новый выход начинает с нуля.
    /// Возвращённую эпоху вызывающий передаёт start_epoch общего выхода.
    pub fn use_audio(&mut self, format: AudioFormat) -> Result<AudioEpoch, ClockError> {
        let epoch = AudioEpoch(
            self.audio_epoch_serial
                .checked_add(1)
                .ok_or(ClockError::Audio(AudioError::CounterOverflow))?,
        );
        let snapshot = self.snapshot()?;
        self.audio_epoch_serial = epoch.0;
        self.audio = Some(AudioAnchor {
            epoch,
            format,
            consumed: 0,
            origin_frames: 0,
            origin_position: snapshot.position,
        });
        Ok(epoch)
    }
    /// До смены режима вызывающий опрашивает последнее consumption и останавливает выход.
    pub fn use_monotonic(&mut self) -> Result<ClockSnapshot, ClockError> {
        let now = self.observe_time()?;
        self.advance(now);
        self.audio = None;
        self.reanchor(now, self.snapshot.state);
        Ok(self.snapshot)
    }
    /// Опрос общего выхода доставляет consumption и обязательно останавливает его
    /// на EOF. Ошибка Stop видима вызывающему, который должен повторить команду.
    pub fn poll_audio(
        &mut self,
        output: &mut impl crate::playback::audio::CommonAudioOutput,
    ) -> Result<ClockSnapshot, ClockError> {
        let snapshot = self.observe_audio(output.consumption())?;
        if snapshot.state == ClockState::Ended {
            output
                .set_transport(crate::playback::audio::OutputTransport::Stopped)
                .map_err(ClockError::Audio)?;
        }
        Ok(snapshot)
    }
    /// Сначала останавливаем consumer, затем учитываем финальный отчёт и Pause.
    /// Так samples между последним UI poll и Pause не теряются.
    pub fn pause_audio(
        &mut self,
        output: &mut impl crate::playback::audio::CommonAudioOutput,
    ) -> Result<ClockSnapshot, ClockError> {
        if self.audio.is_none() {
            return Err(ClockError::Audio(AudioError::Absent));
        }
        output
            .set_transport(crate::playback::audio::OutputTransport::Paused)
            .map_err(ClockError::Audio)?;
        self.poll_audio(output)?;
        self.pause()
    }
    /// Paused consumption становится baseline, а не временем следующего Play.
    pub fn play_audio(
        &mut self,
        output: &mut impl crate::playback::audio::CommonAudioOutput,
    ) -> Result<ClockSnapshot, ClockError> {
        self.poll_audio(output)?;
        if self.snapshot.state == ClockState::Ended {
            return Ok(self.snapshot);
        }
        output
            .set_transport(crate::playback::audio::OutputTransport::Playing)
            .map_err(ClockError::Audio)?;
        self.play()
    }
    pub fn audio_epoch(&self) -> Option<AudioEpoch> {
        self.audio.as_ref().map(|a| a.epoch)
    }
    /// Stale отчёт не меняет ни позицию, ни buffering. Ошибка выхода замораживает
    /// активный transport; отсутствие выхода не включает monotonic fallback молча.
    pub fn observe_audio(
        &mut self,
        report: Result<ConsumptionReport, AudioError>,
    ) -> Result<ClockSnapshot, ClockError> {
        let report = match report {
            Ok(report) => report,
            Err(error) => {
                if self.audio.is_some() && self.snapshot.state == ClockState::Playing {
                    self.snapshot.state = ClockState::Buffering;
                    self.buffering_reason = BufferingReason::AudioHealth;
                }
                return Err(ClockError::Audio(error));
            }
        };
        let anchor = self
            .audio
            .as_mut()
            .ok_or(ClockError::Audio(AudioError::Absent))?;
        if report.epoch != anchor.epoch {
            return Err(ClockError::Audio(AudioError::StaleEpoch));
        }
        if report.format != anchor.format {
            return Err(ClockError::Audio(AudioError::FormatMismatch));
        }
        if report.consumed_frames < anchor.consumed {
            return Err(ClockError::Audio(AudioError::CounterRegression));
        }
        // Pause/seek отделяют новый anchor, чтобы чужие или накопленные samples
        // не прибавились при следующем Play. Дробный остаток при polling сохраняется.
        // Явно запрошенный Buffering ведёт себя как пауза: хороший отчёт не снимает его,
        // а накопленное потребление становится новым baseline (без скачка после resume).
        let held_by_request = self.snapshot.state == ClockState::Buffering
            && self.buffering_reason == BufferingReason::Requested;
        if held_by_request || matches!(self.snapshot.state, ClockState::Paused | ClockState::Ended)
        {
            anchor.origin_frames = report.consumed_frames;
            anchor.origin_position = self.snapshot.position;
        } else {
            let ticks = (report.consumed_frames - anchor.origin_frames) as u128
                * TICKS_PER_SECOND as u128
                / anchor.format.sample_rate.get() as u128;
            let remaining = (self.duration.ticks() - anchor.origin_position.time().ticks()) as u128;
            self.snapshot.position = ProjectTime::new(Time::from_ticks(
                anchor.origin_position.time().ticks() + ticks.min(remaining) as i64,
            ));
            self.snapshot.state = if ticks >= remaining {
                ClockState::Ended
            } else if report.health == OutputHealth::Underrun {
                self.buffering_reason = BufferingReason::AudioHealth;
                ClockState::Buffering
            } else {
                ClockState::Playing
            };
        }
        anchor.consumed = report.consumed_frames;
        Ok(self.snapshot)
    }
}

#[cfg(test)]
mod tests;
