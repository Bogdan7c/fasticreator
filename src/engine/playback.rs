//! Граница проигрывателя: команды интерфейса и то, что он забирает обратно.
//!
//! Интерфейс зависит от этого контракта, поэтому его поведение проверяется без видеокарты.
use crate::media::FramePicture;
use media_engine::{
    Gpu,
    audio::SoundLevels,
    playback::{PlaybackPhase, Player, Wake},
    render::LayerIssue,
    time::MediaTime,
    timeline::{AudioFormat, MasterOutput, PixelSize, Timeline},
};
use std::{sync::Arc, time::Instant};

/// Кадр, готовый к показу.
#[derive(Debug, Clone)]
pub(crate) struct DeviceFrame {
    pub(crate) picture: FramePicture,
    pub(crate) at: MediaTime,
    pub(crate) issues: Vec<LayerIssue>,
    /// Клипы, формат которых видеокарта не умеет декодировать сама.
    pub(crate) software_decoded: Vec<u64>,
}

#[derive(Debug, Clone)]
pub(crate) struct DeviceStatus {
    /// Место монтажа, которое слышно в момент `measured_at`.
    pub(crate) position: MediaTime,
    pub(crate) measured_at: Instant,
    pub(crate) phase: PlaybackPhase,
    /// Новый кадр; `None` — прежний ещё верен.
    pub(crate) frame: Option<DeviceFrame>,
    /// Громкость дорожек и общего выхода, слышная сейчас.
    pub(crate) levels: SoundLevels,
    pub(crate) sound_issues: Vec<LayerIssue>,
    pub(crate) device_error: Option<String>,
}

pub(crate) trait PlaybackDevice {
    /// Другой проект: остановка в начале, кадры прежнего больше не приходят.
    fn open(&mut self, timeline: Arc<Timeline>, output: PixelSize);
    /// Новая версия того же монтажа: позиция и проигрывание сохраняются.
    fn update(&mut self, timeline: Arc<Timeline>, output: PixelSize);
    /// `rate`: 1 — обычная скорость, отрицательная — назад.
    fn play(&mut self, rate: f64);
    fn pause(&mut self);
    fn seek(&mut self, at: MediaTime);
    fn set_muted(&mut self, muted: bool);
    /// Где плейхед прямо сейчас; готовый кадр при этом не забирается.
    fn poll_position(&mut self) -> MediaTime;
    fn poll(&mut self) -> DeviceStatus;
}

/// Таймлайн, пока проект не открыт.
pub(crate) fn empty_timeline() -> Timeline {
    Timeline {
        canvas: PixelSize {
            width: 1920,
            height: 1080,
        },
        frame_rate: media_engine::time::FrameRate {
            numerator: 30,
            denominator: 1,
        },
        audio: AudioFormat {
            sample_rate: 48_000,
            channels: 2,
        },
        duration: MediaTime::ZERO,
        visual_tracks: Vec::new(),
        audio_tracks: Vec::new(),
        master: MasterOutput::default(),
        audio_clips: Vec::new(),
        audio_layers: Vec::new(),
    }
}

/// Настоящий проигрыватель на видеокарте.
pub(crate) struct EnginePlayback(Player);

impl EnginePlayback {
    pub(crate) fn new(gpu: Gpu, wake: Wake) -> std::io::Result<Self> {
        let timeline = empty_timeline();
        let output = timeline.canvas;
        Player::new(gpu, Arc::new(timeline), output, wake).map(Self)
    }
}

impl PlaybackDevice for EnginePlayback {
    fn open(&mut self, timeline: Arc<Timeline>, output: PixelSize) {
        self.0.open(timeline, output);
    }

    fn update(&mut self, timeline: Arc<Timeline>, output: PixelSize) {
        self.0.set_content(timeline, output);
    }

    fn play(&mut self, rate: f64) {
        self.0.play(rate);
    }

    fn pause(&mut self) {
        self.0.pause();
    }

    fn seek(&mut self, at: MediaTime) {
        self.0.seek(at);
    }

    fn set_muted(&mut self, muted: bool) {
        self.0.set_muted(muted);
    }

    fn poll_position(&mut self) -> MediaTime {
        self.0.position()
    }

    fn poll(&mut self) -> DeviceStatus {
        let status = self.0.poll();
        DeviceStatus {
            position: status.position,
            measured_at: status.measured_at,
            phase: status.phase,
            frame: status.frame.map(|frame| DeviceFrame {
                picture: FramePicture::Gpu(frame.texture),
                at: frame.at,
                issues: frame.issues,
                software_decoded: frame.software_decoded,
            }),
            levels: status.levels,
            sound_issues: status.sound_issues,
            device_error: status.device_error,
        }
    }
}
