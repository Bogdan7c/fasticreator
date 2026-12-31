//! Проигрыватель для проверок интерфейса: время двигает тест, картинка — один цвет.
use super::playback::{DeviceFrame, DeviceStatus, PlaybackDevice, Sounding, empty_timeline};
use crate::media::{FrameImage, FramePicture};
use media_engine::{
    audio::SoundLevels,
    playback::{
        Motion, PaceNews, PictureSources, PlannedProgramme, PlaybackPhase, SideView, SourcesChange,
    },
    render::LayerIssue,
    stacks::Lack,
    time::MediaTime,
    timeline::{PixelSize, Timeline},
};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use trace::{FrameTrace, PlanId};

/// Что проигрыватель получил и чем тест управляет.
pub struct FakeState {
    pub timeline: Arc<Timeline>,
    /// Какие ещё виды кадра заказаны.
    pub views: Vec<SideView>,
    pub output: PixelSize,
    pub phase: PlaybackPhase,
    pub position: MediaTime,
    pub rate: f64,
    pub muted: bool,
    /// Счётчики команд: по ним видно лишнюю работу.
    pub opened: usize,
    pub updated: usize,
    pub seeks: usize,
    pub plays: usize,
    /// `false` — кадры не приходят, как при медленном диске.
    pub delivers_frames: bool,
    /// Приходят ли кадры облегчёнными.
    pub is_rough: bool,
    /// Чего не хватает кадрам, которые он отдаёт.
    pub lacking: BTreeSet<Lack>,
    /// План, по которому рисуют: номер едет с кадром, как у настоящего.
    plan: Option<PlanId>,
    /// Чего рисовальщик не смог на каждом из следующих кадров.
    pub issues: Vec<LayerIssue>,
    pub device_error: Option<String>,
    pub levels: SoundLevels,
    pub sources: PictureSources,
    /// Что проигрыватель расскажет о своих кадрах при ближайшем опросе.
    pub pace: PaceNews,
    now: f64,
    /// Настоящее мгновение, от которого отсчитано время теста.
    pub epoch: Instant,
    dirty: bool,
}

/// Копия указывает на тот же проигрыватель: одна у приложения, другая у теста.
#[derive(Clone)]
pub struct FakePlayback(Arc<Mutex<FakeState>>);

impl Default for FakePlayback {
    fn default() -> Self {
        let timeline = empty_timeline();
        Self(Arc::new(Mutex::new(FakeState {
            output: timeline.canvas,
            timeline: Arc::new(timeline),
            views: Vec::new(),
            phase: PlaybackPhase::Paused,
            position: MediaTime::ZERO,
            rate: 1.0,
            muted: false,
            opened: 0,
            updated: 0,
            seeks: 0,
            plays: 0,
            delivers_frames: true,
            is_rough: false,
            lacking: BTreeSet::new(),
            plan: None,
            issues: Vec::new(),
            device_error: None,
            levels: SoundLevels::default(),
            sources: PictureSources::default(),
            pace: PaceNews::default(),
            now: 0.0,
            epoch: Instant::now(),
            dirty: true,
        })))
    }
}

impl FakePlayback {
    pub fn state(&self) -> MutexGuard<'_, FakeState> {
        self.0.lock().unwrap()
    }

    /// Измеренное только что считается измеренным сейчас. Часы проверки идут своим шагом, и на медленной машине отстают от настоящих,
    /// а программа по ту сторону двери досчитывает место плейхеда по настоящим: показ для неё кончился бы раньше времени.
    pub fn is_measured_now(&self) {
        let mut state = self.state();
        let passed = Duration::from_secs_f64(state.now);
        if let Some(epoch) = Instant::now().checked_sub(passed) {
            state.epoch = epoch;
        }
    }

    /// Двигает часы к моменту `now` в секундах.
    pub fn advance_to(&self, now: f64) {
        let mut state = self.state();
        let elapsed = (now - state.now).max(0.0);
        state.now = now;
        if state.phase != PlaybackPhase::Playing || elapsed == 0.0 {
            return;
        }
        let at = state.position.as_secs_f64() + elapsed * state.rate;
        let end = state.timeline.duration;
        state.position = MediaTime::from_secs_f64(at).clamp(MediaTime::ZERO, end);
        if state.rate > 0.0 && state.position >= end {
            state.phase = PlaybackPhase::Ended;
        } else if state.rate < 0.0 && state.position <= MediaTime::ZERO {
            state.phase = PlaybackPhase::Paused;
        }
        state.dirty = true;
    }
}

impl PlaybackDevice for FakePlayback {
    fn sounding(&self) -> Sounding {
        let own = self.clone();
        Arc::new(move || {
            let state = own.state();
            let is_going = matches!(
                state.phase,
                PlaybackPhase::Playing | PlaybackPhase::Buffering
            );
            is_going && !state.muted && state.timeline.has_sound()
        })
    }

    fn open(&mut self, programme: PlannedProgramme, output: PixelSize) {
        let PlannedProgramme { programme, trace } = programme;
        let mut state = self.state();
        state.plan = Some(trace.plan);
        state.timeline = programme.timeline;
        state.views = programme.views;
        state.output = output;
        state.phase = PlaybackPhase::Paused;
        state.position = MediaTime::ZERO;
        state.opened += 1;
        state.dirty = true;
    }

    fn update(&mut self, programme: PlannedProgramme, output: PixelSize) {
        let PlannedProgramme { programme, trace } = programme;
        let mut state = self.state();
        state.plan = Some(trace.plan);
        state.position = state.position.min(programme.timeline.duration);
        state.timeline = programme.timeline;
        state.views = programme.views;
        state.output = output;
        state.updated += 1;
        state.dirty = true;
    }

    fn play(&mut self, rate: f64) {
        let mut state = self.state();
        if rate > 0.0 && state.position >= state.timeline.duration {
            return;
        }
        state.rate = rate;
        state.plays += 1;
        state.phase = PlaybackPhase::Playing;
    }

    fn pause(&mut self) {
        self.state().phase = PlaybackPhase::Paused;
    }

    fn seek(&mut self, at: MediaTime) {
        let mut state = self.state();
        state.position = at.clamp(MediaTime::ZERO, state.timeline.duration);
        state.seeks += 1;
        state.dirty = true;
        if state.phase == PlaybackPhase::Ended {
            state.phase = PlaybackPhase::Paused;
        }
    }

    fn set_muted(&mut self, muted: bool) {
        self.state().muted = muted;
    }

    fn draw_from(&mut self, sources: PictureSources) -> SourcesChange {
        let mut state = self.state();
        let motion = match state.phase {
            PlaybackPhase::Playing | PlaybackPhase::Buffering => Motion::Plays,
            PlaybackPhase::Paused | PlaybackPhase::Ended => Motion::Stands,
        };
        let change = state.sources.change_to(&sources, motion);
        state.sources = sources;
        state.dirty |= change == SourcesChange::Redraws;
        change
    }

    fn poll_position(&mut self) -> MediaTime {
        self.state().position
    }

    fn poll(&mut self) -> DeviceStatus {
        let mut state = self.state();
        let deliver = state.dirty && state.delivers_frames;
        if deliver {
            state.dirty = false;
        }
        DeviceStatus {
            position: state.position,
            measured_at: state.epoch + Duration::from_secs_f64(state.now),
            phase: state.phase,
            frame: deliver.then(|| DeviceFrame {
                picture: FramePicture::Pixels(
                    FrameImage::new(2, 2, vec![90; 16]).expect("размер совпадает"),
                ),
                at: state.position,
                is_rough: state.is_rough,
                lacking: state.lacking.clone(),
                issues: state.issues.clone(),
                views: Vec::new(),
                trace: FrameTrace::ordered(state.plan),
                snaps: None,
            }),
            levels: state.levels.clone(),
            sound_issues: Vec::new(),
            device_error: state.device_error.clone(),
            pace: std::mem::take(&mut state.pace),
        }
    }
}
