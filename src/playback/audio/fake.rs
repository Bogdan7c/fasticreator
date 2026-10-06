//! Управляемый выход для проверки контрактов. Не суммирует входы как mixer.
use super::*;
use std::collections::HashMap;

pub struct FakeAudioOutput {
    report: ConsumptionReport,
    transport: OutputTransport,
    monitor: Monitor,
    ports: HashMap<InputPort, u64>,
    next_port: u64,
    capacity: u64,
    failure: Option<AudioError>,
}
impl FakeAudioOutput {
    pub fn new(format: AudioFormat, capacity_frames_per_port: u64) -> Self {
        Self {
            report: ConsumptionReport {
                epoch: AudioEpoch(0),
                format,
                consumed_frames: 0,
                health: OutputHealth::Ready,
            },
            transport: OutputTransport::Stopped,
            monitor: Monitor::Audible,
            ports: HashMap::new(),
            next_port: 0,
            capacity: capacity_frames_per_port,
            failure: None,
        }
    }
    fn available(&self) -> Result<(), AudioError> {
        self.failure.map_or(Ok(()), Err)
    }
    pub fn fail(&mut self, error: AudioError) {
        self.failure = Some(error);
    }
    pub fn recover(&mut self) {
        self.failure = None;
    }
    pub fn underrun(&mut self) -> Result<(), AudioError> {
        self.available()?;
        self.report.health = OutputHealth::Underrun;
        Ok(())
    }
    pub fn resume(&mut self) -> Result<(), AudioError> {
        self.available()?;
        self.report.health = OutputHealth::Ready;
        Ok(())
    }
    /// Frames подтверждает тестовый consumer общего выхода, независимо от суммы
    /// queued source frames. Monitor-off сохраняет потребление.
    pub fn consume_output(&mut self, frames: u64) -> Result<(), AudioError> {
        self.available()?;
        if self.transport == OutputTransport::Playing && self.report.health == OutputHealth::Ready {
            self.report.consumed_frames = self
                .report
                .consumed_frames
                .checked_add(frames)
                .ok_or(AudioError::CounterOverflow)?;
        }
        Ok(())
    }
    /// Намеренный монтажный gap — потреблённая тишина, а не underrun.
    pub fn consume_gap_silence(&mut self, frames: u64) -> Result<(), AudioError> {
        self.consume_output(frames)
    }
    pub fn queued_frames(&self, port: InputPort) -> Result<u64, AudioError> {
        self.ports
            .get(&port)
            .copied()
            .ok_or(AudioError::UnknownPort)
    }
    pub fn transport(&self) -> OutputTransport {
        self.transport
    }
    /// Диагностика намерения monitor; не влияет на consumption.
    #[cfg(test)]
    pub fn monitor(&self) -> Monitor {
        self.monitor
    }
}
impl CommonAudioOutput for FakeAudioOutput {
    fn start_epoch(&mut self, epoch: AudioEpoch, format: AudioFormat) -> Result<(), AudioError> {
        self.available()?;
        self.report = ConsumptionReport {
            epoch,
            format,
            consumed_frames: 0,
            health: OutputHealth::Ready,
        };
        for queued in self.ports.values_mut() {
            *queued = 0;
        }
        Ok(())
    }
    fn set_transport(&mut self, transport: OutputTransport) -> Result<(), AudioError> {
        self.available()?;
        self.transport = transport;
        Ok(())
    }
    fn set_monitor(&mut self, monitor: Monitor) -> Result<(), AudioError> {
        self.available()?;
        self.monitor = monitor;
        Ok(())
    }
    fn consumption(&self) -> Result<ConsumptionReport, AudioError> {
        self.available()?;
        Ok(self.report)
    }
}
impl SourceAudioInputs for FakeAudioOutput {
    fn open_input(&mut self) -> Result<InputPort, AudioError> {
        self.available()?;
        let next = self
            .next_port
            .checked_add(1)
            .ok_or(AudioError::CounterOverflow)?;
        let port = InputPort(next);
        self.ports.insert(port, 0);
        self.next_port = next;
        Ok(port)
    }
    fn submit_source_frames(
        &mut self,
        port: InputPort,
        frames: SourceFrames,
    ) -> Result<(), AudioError> {
        self.available()?;
        if frames.epoch != self.report.epoch {
            return Err(AudioError::StaleEpoch);
        }
        if frames.format != self.report.format {
            return Err(AudioError::FormatMismatch);
        }
        let queued = self.ports.get_mut(&port).ok_or(AudioError::UnknownPort)?;
        let total = queued
            .checked_add(frames.frames)
            .ok_or(AudioError::CounterOverflow)?;
        if total > self.capacity {
            return Err(AudioError::Backpressure);
        }
        *queued = total;
        Ok(())
    }
    fn close_input(&mut self, port: InputPort) -> Result<(), AudioError> {
        self.available()?;
        self.ports
            .remove(&port)
            .map(|_| ())
            .ok_or(AudioError::UnknownPort)
    }
}
