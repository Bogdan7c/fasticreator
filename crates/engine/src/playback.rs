//! Граница проигрывателя: команды интерфейса и то, что он забирает обратно.
//!
//! Интерфейс зависит от этого контракта, поэтому его поведение проверяется без видеокарты.
use crate::media::FramePicture;
use gpu::Texture;
use media_engine::{
    Gpu,
    audio::SoundLevels,
    playback::{
        PaceNews, PictureSources, PlannedProgramme, PlaybackPhase, Player, SourcesChange, ViewTag,
        Wake,
    },
    render::LayerIssue,
    snaps::FrameSnaps,
    stacks::Lack,
    time::MediaTime,
    timeline::{AfterEnd, AudioFormat, MasterOutput, PixelSize, Timeline},
};
use std::{collections::BTreeSet, sync::Arc, time::Instant};
use trace::FrameTrace;

/// Кадр, готовый к показу.
#[derive(Debug, Clone)]
pub struct DeviceFrame {
    pub picture: FramePicture,
    pub at: MediaTime,
    pub issues: Vec<LayerIssue>,
    /// Картинка облегчена: по лёгким копиям или по готовым кадрам мельче экрана.
    pub is_rough: bool,
    /// Чего не хватило этому самому кадру. Он таким и останется, даже если недостающее уже готово.
    pub lacking: BTreeSet<Lack>,
    /// Другие виды этого же кадра.
    pub views: Vec<(ViewTag, Texture)>,
    /// Откуда кадр: по этой метке показ в окне находит в журнале план и правку.
    pub trace: FrameTrace,
    /// Снимки кадра изнутри, если чёрный ящик их просил. Отдают их ему, когда кадр ушёл на экран.
    pub snaps: Option<Arc<FrameSnaps>>,
}

#[derive(Debug, Clone)]
pub struct DeviceStatus {
    /// Место монтажа, которое слышно в момент `measured_at`.
    pub position: MediaTime,
    pub measured_at: Instant,
    pub phase: PlaybackPhase,
    /// Новый кадр; `None` — прежний ещё верен.
    pub frame: Option<DeviceFrame>,
    /// Громкость дорожек и общего выхода, слышная сейчас.
    pub levels: SoundLevels,
    pub sound_issues: Vec<LayerIssue>,
    pub device_error: Option<String>,
    /// Успевают ли кадры.
    pub pace: PaceNews,
}

pub trait PlaybackDevice {
    /// Другой проект: остановка в начале, кадры прежнего больше не приходят.
    fn open(&mut self, programme: PlannedProgramme, output: PixelSize);
    /// Новая версия того же монтажа: позиция и проигрывание сохраняются.
    fn update(&mut self, programme: PlannedProgramme, output: PixelSize);
    /// `rate`: 1 — обычная скорость, отрицательная — назад.
    fn play(&mut self, rate: f64);
    fn pause(&mut self);
    fn seek(&mut self, at: MediaTime);
    fn set_muted(&mut self, muted: bool);
    /// Откуда брать картинку. Отвечает, соберут ли заново уже нарисованное.
    fn draw_from(&mut self, sources: PictureSources) -> SourcesChange;
    /// Где плейхед прямо сейчас; готовый кадр при этом не забирается.
    fn poll_position(&mut self) -> MediaTime;
    fn poll(&mut self) -> DeviceStatus;
    /// Слышно ли показ прямо сейчас. Спросить можно и из чужого потока: свёрнутое окно о показе не расскажет, а звук в нём идёт.
    fn sounding(&self) -> Sounding;
}

/// Ответ на [`PlaybackDevice::sounding`].
pub type Sounding = Arc<dyn Fn() -> bool + Send + Sync>;

/// Пустому таймлайну кадр нужен только для размера чёрной картинки.
const EMPTY_FRAME: PixelSize = PixelSize {
    width: 1920,
    height: 1080,
};

/// Таймлайн, пока проект не открыт.
pub(crate) fn empty_timeline() -> Timeline {
    Timeline {
        after_end: AfterEnd::Empty,
        felt_tracks: Vec::new(),
        canvas: EMPTY_FRAME,
        material_frame: EMPTY_FRAME,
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
        contents: Default::default(),
        echoes: Vec::new(),
    }
}

/// Настоящий проигрыватель на видеокарте.
pub struct EnginePlayback(Player);

impl EnginePlayback {
    pub fn new(gpu: Gpu, wake: Wake) -> std::io::Result<Self> {
        let timeline = empty_timeline();
        let output = timeline.canvas;
        Player::new(gpu, Arc::new(timeline), output, wake).map(Self)
    }
}

impl PlaybackDevice for EnginePlayback {
    fn open(&mut self, programme: PlannedProgramme, output: PixelSize) {
        self.0.open(programme, output);
    }

    fn update(&mut self, programme: PlannedProgramme, output: PixelSize) {
        self.0.set_content(programme, output);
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

    fn draw_from(&mut self, sources: PictureSources) -> SourcesChange {
        self.0.draw_from(sources)
    }

    fn poll_position(&mut self) -> MediaTime {
        self.0.position()
    }

    fn sounding(&self) -> Sounding {
        self.0.sounding()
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
                is_rough: frame.is_rough,
                lacking: frame.lacking,
                views: frame.views,
                trace: frame.trace,
                snaps: frame.snaps,
            }),
            levels: status.levels,
            sound_issues: status.sound_issues,
            device_error: status.device_error,
            pace: status.pace,
        }
    }
}
