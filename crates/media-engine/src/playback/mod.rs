//! Проигрыватель таймлайна. Интерфейс отдаёт команды и забирает готовое, никогда не ожидая:
//! кадры рисует один поток, звук готовит другой.
mod clock;
mod meter_tape;
mod pace;
mod programme;
mod ready_frames;
mod session;
mod skips;
mod sound;
mod soundtrack;
mod stumble;

#[cfg(test)]
mod snap_order_tests;
#[cfg(test)]
mod tests;

pub use pace::{FrameCost, Missed, PaceNews};
pub use programme::{PlannedProgramme, Programme, SideView, ViewPace, ViewTag};
pub(crate) use ready_frames::FramePurpose;
pub use ready_frames::{Motion, PictureSources, ReadyFrames, SourcesChange, Stills};
pub use session::PlaybackPhase;
#[cfg(any(test, feature = "test-support"))]
pub use sound::stand;
pub use sound::{BLOCK_FRAMES as SOUND_PIECE, STOCK as SOUND_STOCK};
pub use soundtrack::is_audible;

use crate::{
    audio::SoundLevels,
    journal::{self, FrameWatch},
    render::{FrameRenderer, LayerIssue, RenderPace, RenderedFrame},
    time::MediaTime,
    timeline::{PixelSize, Timeline},
};
use session::{Drawn, PictureWork, Session};
use std::{
    collections::BTreeSet,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Как часто проверять часы, когда кадры готовы заранее.
const PICTURE_POLL: Duration = Duration::from_millis(4);
/// Как часто на паузе проверять папку шейдеров, если они берутся из неё.
const SHADER_POLL: Duration = Duration::from_millis(250);

/// Просьба перерисовать окно; вызывается из рабочих потоков.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Состояние между потоками проигрывателя.
struct Shared {
    session: Mutex<Session>,
    changed: Condvar,
}

impl Shared {
    /// Паника соседнего потока не должна уносить с собой весь редактор.
    fn lock(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn notify(&self) {
        self.changed.notify_all();
    }

    fn wait<'a>(
        &self,
        session: MutexGuard<'a, Session>,
        limit: Option<Duration>,
    ) -> MutexGuard<'a, Session> {
        match limit {
            Some(limit) => {
                self.changed
                    .wait_timeout(session, limit)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
            None => self
                .changed
                .wait(session)
                .unwrap_or_else(PoisonError::into_inner),
        }
    }
}

/// Что изменилось к этому моменту.
#[derive(Debug)]
pub struct PlayerStatus {
    /// Место монтажа, которое человек слышит в момент `measured_at`.
    pub position: MediaTime,
    pub measured_at: Instant,
    pub phase: PlaybackPhase,
    /// Новый кадр для показа; `None` — прежний ещё верен.
    pub frame: Option<RenderedFrame>,
    /// Громкость звука, который слышен сейчас.
    pub levels: SoundLevels,
    pub sound_issues: Vec<LayerIssue>,
    /// Почему нет звука: карта не найдена или отключена.
    pub device_error: Option<String>,
    /// Успевают ли кадры.
    pub pace: PaceNews,
}

pub struct Player {
    shared: Arc<Shared>,
    speakers: Arc<sound::Speakers>,
    threads: Vec<JoinHandle<()>>,
}

impl Player {
    pub fn new(
        gpu: gpu::Gpu,
        timeline: Arc<Timeline>,
        output: PixelSize,
        wake: Wake,
    ) -> std::io::Result<Self> {
        Self::with_sound(gpu, timeline, output, wake, sound::run)
    }

    /// `sound` — тело потока звука: настоящее играет на карте системы, а в проверках — на подставной.
    fn with_sound(
        gpu: gpu::Gpu,
        timeline: Arc<Timeline>,
        output: PixelSize,
        wake: Wake,
        sound: impl FnOnce(&Shared, Arc<sound::Speakers>) + Send + 'static,
    ) -> std::io::Result<Self> {
        // Первая запись новой метки может подождать соседа, а потоку звука ждать нельзя.
        journal::declare();
        let shared = Arc::new(Shared {
            session: Mutex::new(Session::new(timeline, output)),
            changed: Condvar::new(),
        });
        let mut player = Self {
            shared: shared.clone(),
            speakers: Arc::default(),
            threads: Vec::new(),
        };
        let picture = shared.clone();
        let blank = blank_picture(&gpu).map_err(std::io::Error::other)?;
        player.threads.push(
            std::thread::Builder::new()
                .name("fasticreator-picture".into())
                .spawn(move || run_picture(&picture, gpu, &blank, &wake))?,
        );
        let speakers = player.speakers.clone();
        player.threads.push(
            std::thread::Builder::new()
                .name("fasticreator-sound".into())
                .spawn(move || sound(&shared, speakers))?,
        );
        Ok(player)
    }

    fn change<Told>(&self, change: impl FnOnce(&mut Session, Instant) -> Told) -> Told {
        let now = Instant::now();
        let mut session = self.shared.lock();
        session.settle(now);
        let told = change(&mut session, now);
        drop(session);
        self.shared.notify();
        told
    }

    /// Новая версия монтажа; проигрывание продолжается с того же места.
    pub fn set_content(&self, programme: impl Into<PlannedProgramme>, output: PixelSize) {
        let programme = programme.into();
        self.change(|session, _| session.replace_content(programme, output));
    }

    /// Другой проект: проигрывание останавливается в начале, прежний кадр уже не придёт.
    pub fn open(&self, programme: impl Into<PlannedProgramme>, output: PixelSize) {
        let programme = programme.into();
        self.change(|session, _| session.open(programme, output));
    }

    /// Откуда брать кадры. Отвечает, соберут ли заново уже нарисованное.
    pub fn draw_from(&self, sources: PictureSources) -> SourcesChange {
        self.change(|session, _| session.draw_from(sources))
    }

    /// Выключает звук в колонках. Часы, индикатор и громкость в проекте не меняются.
    pub fn set_muted(&self, muted: bool) {
        self.speakers.set_muted(muted);
    }

    /// `rate` — скорость: 1 обычная, 2 вдвое быстрее, отрицательная — назад.
    /// Звук слышен до четырёхкратной скорости, в обе стороны.
    pub fn play(&self, rate: f64) {
        self.change(|session, now| session.play(rate, now));
    }

    pub fn pause(&self) {
        self.change(|session, now| session.pause(now));
    }

    pub fn seek(&self, at: MediaTime) {
        self.change(|session, _| session.seek(at));
    }

    pub fn position(&self) -> MediaTime {
        self.shared.lock().position(Instant::now())
    }

    /// Слышно ли показ прямо сейчас: он идёт, в монтаже есть звук, и колонки не выключены. Спрашивают из любого потока и тогда, когда самого
    /// показа никто не ведёт.
    pub fn sounding(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let (shared, speakers) = (Arc::clone(&self.shared), Arc::clone(&self.speakers));
        Arc::new(move || {
            if speakers.is_muted() {
                return false;
            }
            shared.lock().is_heard()
        })
    }

    pub fn poll(&self) -> PlayerStatus {
        let now = Instant::now();
        let mut session = self.shared.lock();
        session.settle(now);
        PlayerStatus {
            position: session.position(now),
            measured_at: now,
            phase: session.phase(),
            frame: session.take_picture(now),
            levels: session.levels(now),
            sound_issues: session.sound_issues.clone(),
            device_error: session.device_error.clone(),
            pace: session.pace.take(),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.lock().close();
        self.shared.notify();
        for thread in self.threads.drain(..) {
            // Паника потока уже напечатана; при закрытии с ней ничего не сделать.
            let _ = thread.join();
        }
    }
}

/// Чёрная точка. Создаётся заранее: когда видеокарта сломается, новую уже не получить.
fn blank_picture(gpu: &gpu::Gpu) -> gpu::Result<gpu::Texture> {
    let black = [0, 0, 0, u8::MAX];
    gpu.upload_texture(
        gpu::Purpose::Picture,
        gpu::Size::new(1, 1),
        crate::render::SCREEN_FORMAT,
        &black,
        black.len(),
    )
}

/// Чёрный кадр с причиной вместо картинки. Номер клипа 0 означает сбой всего кадра.
fn failed_frame(
    job: &session::PictureJob,
    blank: &gpu::Texture,
    error: crate::error::EngineError,
) -> RenderedFrame {
    RenderedFrame {
        texture: blank.clone(),
        size: job.output,
        at: job.at,
        issues: vec![crate::render::LayerIssue { clip: 0, error }],
        software_decoded: Vec::new(),
        views: Vec::new(),
        stacked: 0,
        is_rough: false,
        lacking: BTreeSet::new(),
        submission: None,
        trace: job.trace,
        snaps: None,
    }
}

/// Рисует виды кадра. Кадр ценнее их: сбой вида говорит о себе, но кадра не отменяет.
fn draw_views(renderer: &mut FrameRenderer, job: &session::PictureJob, frame: &mut RenderedFrame) {
    for view in &job.views {
        match renderer.render(&view.timeline, job.at, job.output) {
            // О сломанных клипах уже сказал сам кадр.
            Ok(drawn) => frame.views.push((view.tag, drawn.texture)),
            Err(error) => {
                let issue = LayerIssue { clip: 0, error };
                if !frame.issues.contains(&issue) {
                    frame.issues.push(issue);
                }
            }
        }
    }
}

/// Тело потока картинки.
fn run_picture(shared: &Shared, gpu: gpu::Gpu, blank: &gpu::Texture, wake: &Wake) {
    trace::name_thread(&journal::PICTURE_THREAD);
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Live);
    let mut stopwatch = pace::Stopwatch::new(gpu.clone());
    let mut watch = FrameWatch::new(gpu.clone());
    let mut prepared = MediaTime::ZERO;
    loop {
        let reloaded = renderer.reload_shaders();
        // Замеры законченного приносит уборка. Ждать её до следующего кадра журналу нельзя: он спросил бы слишком поздно.
        let costs = if watch.notice() {
            gpu.tidy();
            stopwatch.finished(|timing| watch.measured(timing))
        } else {
            Vec::new()
        };
        let mut session = shared.lock();
        session.pace.add_costs(costs);
        watch.tell(|start, at| session.due(start, at));
        if session.shutdown {
            return;
        }
        if reloaded {
            session.redraw();
        }
        let now = Instant::now();
        session.settle(now);
        match session.picture_work(now) {
            PictureWork::Render(job) => {
                drop(session);
                journal::ordered(job.trace, job.at, job.purpose, job.ready_frames);
                let preparing = journal::preparing(job.trace);
                stopwatch.start(&job);
                renderer.work_for(job.trace);
                renderer.snap_next(job.snaps.clone());
                renderer.set_detail(job.detail.clone());
                let drawn = match &job.stacks {
                    Some(stacks) => {
                        renderer.render_with_stacks(&job.timeline, job.at, job.output, stacks)
                    }
                    None => renderer.render(&job.timeline, job.at, job.output),
                };
                stopwatch.stop(drawn.as_ref().ok());
                let frame = match drawn {
                    Ok(mut frame) => {
                        draw_views(&mut renderer, &job, &mut frame);
                        frame
                    }
                    // Сбой самой видеокарты: показываем его как проблему кадра, а не молчим.
                    Err(error) => {
                        journal::failed(job.trace, &error);
                        failed_frame(&job, blank, error)
                    }
                };
                preparing.end();
                let finished = Instant::now();
                if let Some(submission) = frame.submission {
                    watch.follow(frame.trace, submission, job.at, job.played_in());
                }
                let costs = stopwatch.finished(|timing| watch.measured(timing));
                let mut session = shared.lock();
                session.pace.add_costs(costs);
                let drawn = Drawn {
                    picture: frame,
                    finished,
                };
                session.picture_done(&job, drawn, Instant::now());
                drop(session);
                shared.notify();
                wake();
            }
            PictureWork::Prepare(timeline, at, stacks, detail) => {
                drop(session);
                // Четверть секунды — достаточный шаг, чтобы не перебирать клипы каждый раз.
                if (at.as_secs_f64() - prepared.as_secs_f64()).abs() > 0.25 {
                    prepared = at;
                    renderer.set_detail(detail);
                    match &stacks {
                        Some(stacks) => renderer.prepare_with_stacks(&timeline, at, stacks),
                        None => renderer.prepare(&timeline, at),
                    }
                }
                drop(shared.wait(shared.lock(), Some(PICTURE_POLL)));
            }
            PictureWork::RefineIn(patience) => {
                let patience = if watch.is_busy() {
                    patience.min(PICTURE_POLL)
                } else {
                    patience
                };
                drop(shared.wait(session, Some(patience)));
            }
            PictureWork::Wait => {
                // На паузе поток спит до перемены; правку шейдера никто, кроме него, не заметит.
                let limit = if session.phase() == PlaybackPhase::Playing || watch.is_busy() {
                    Some(PICTURE_POLL)
                } else {
                    renderer.may_reload_shaders().then_some(SHADER_POLL)
                };
                drop(shared.wait(session, limit));
            }
        }
    }
}
