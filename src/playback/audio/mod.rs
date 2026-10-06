//! Общий выход: счётчик sample frames, а не число каналов или decoded samples.
//! Порты — независимые входы источников; mixer и устройство здесь не реализованы.
use std::num::NonZeroU32;

pub mod fake;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelLayout {
    Mono,
    Stereo,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: NonZeroU32,
    pub layout: ChannelLayout,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioEpoch(pub u64);
impl AudioEpoch {
    pub fn next(self) -> Result<Self, AudioError> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(AudioError::CounterOverflow)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputHealth {
    Ready,
    Underrun,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Monitor {
    Audible,
    Off,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputTransport {
    Playing,
    Paused,
    Stopped,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioError {
    Absent,
    Disconnected,
    DeviceFailure,
    CounterOverflow,
    CounterRegression,
    FormatMismatch,
    StaleEpoch,
    UnknownPort,
    Backpressure,
}
/// Кумулятивные frames текущей эпохи. Повторный отчёт идемпотентен.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsumptionReport {
    pub epoch: AudioEpoch,
    pub format: AudioFormat,
    pub consumed_frames: u64,
    pub health: OutputHealth,
}
/// Начало эпохи атомарно очищает старые входы и счётчики выхода.
pub trait CommonAudioOutput {
    fn start_epoch(&mut self, epoch: AudioEpoch, format: AudioFormat) -> Result<(), AudioError>;
    fn set_transport(&mut self, transport: OutputTransport) -> Result<(), AudioError>;
    fn set_monitor(&mut self, monitor: Monitor) -> Result<(), AudioError>;
    fn consumption(&self) -> Result<ConsumptionReport, AudioError>;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InputPort(pub u64);
/// Содержимое входа отличается от тишины, которую намеренно выдаёт общий выход.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceFrames {
    pub epoch: AudioEpoch,
    pub format: AudioFormat,
    pub frames: u64,
}
pub trait SourceAudioInputs {
    fn open_input(&mut self) -> Result<InputPort, AudioError>;
    fn submit_source_frames(
        &mut self,
        port: InputPort,
        frames: SourceFrames,
    ) -> Result<(), AudioError>;
    fn close_input(&mut self, port: InputPort) -> Result<(), AudioError>;
}
