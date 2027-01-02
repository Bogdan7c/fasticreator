//! Работа с файлами через движок: сведения и миниатюры.
//!
//! Миниатюры рисуются в своём потоке и остаются в видеопамяти. Сведения о файле читает [`examine`] на потоке того, кто
//! спросил.
use crate::model::source_color::SourceColor;
use crate::{
    answering::Answering,
    media::{
        CancelReason, FramePicture, MediaClock, MediaEvent, MediaFailure, MediaIntent, MediaPath,
        Reading, RequestId, ResolvedMediaSource, SourceReport,
        capability::MediaCapabilities,
        provider::{BeingRead, MediaProvider},
        request::MediaRequest,
    },
    model::{
        media::MediaKind,
        settings::{FrameRate, FrameSize},
        time::Time,
    },
};
use media_engine::{
    Gpu,
    analysis::{self, MediaInfo},
    error::EngineError,
    playback::Wake,
    render::{FrameRenderer, RenderPace},
    time::{MediaRange, MediaTime},
    timeline::*,
};
use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use super::timeline::{to_media_time, to_project_time};

/// Сколько держать файлы открытыми после последней миниатюры.
const IDLE_SOURCES: Duration = Duration::from_secs(2);

/// Причина отказа вместе с подробностями FFmpeg для журнала.
type Outcome = Result<MediaEvent, EngineError>;

/// Работа одного запроса. Флаг отмены общий с исполнителем.
struct Job {
    request: RequestId,
    intent: MediaIntent,
    cancelled: Arc<AtomicBool>,
    /// Пока просьба жива, исполнитель читает.
    #[expect(dead_code, reason = "нужно не значение, а то, что оно живо")]
    being_read: BeingRead,
}

pub struct EngineMediaProvider {
    thumbnails: mpsc::Sender<Job>,
    results: mpsc::Receiver<MediaEvent>,
    reading: Reading,
    /// Запросы, ответа на которые ещё ждут.
    active: HashMap<RequestId, Arc<AtomicBool>>,
    /// Ответы, готовые без работы потоков: отмены и немедленные отказы.
    immediate: Vec<MediaEvent>,
    wake: Wake,
}

impl EngineMediaProvider {
    pub fn new(gpu: Gpu, wake: Wake) -> std::io::Result<Self> {
        Self::served_by(wake, move |jobs, replies| {
            run_thumbnails(&jobs, replies, &gpu);
        })
    }

    fn served_by(
        wake: Wake,
        work: impl FnOnce(mpsc::Receiver<Job>, &Replies) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (reply, results) = mpsc::channel();
        let replies = Replies(Answering::new(reply, wake.clone()));
        Ok(Self {
            thumbnails: spawn("fasticreator-thumbnails", replies, work)?,
            results,
            reading: Reading::default(),
            active: HashMap::new(),
            immediate: Vec::new(),
            wake,
        })
    }

    /// Отвечает сам, без потока. Спросили об этом посреди кадра, а ответы этот кадр уже разобрал.
    fn answer_at_once(&mut self, event: MediaEvent) {
        self.immediate.push(event);
        (self.wake)();
    }
}

/// Ответить на просьбу больше некому.
const fn unavailable(request: RequestId) -> MediaEvent {
    MediaEvent::Failed {
        request,
        error: MediaFailure::ProviderUnavailable,
    }
}

impl MediaProvider for EngineMediaProvider {
    fn capabilities(&self) -> MediaCapabilities {
        MediaCapabilities::all_supported()
    }

    fn submit(&mut self, request: &MediaRequest, _now: MediaClock) {
        let cancelled = Arc::new(AtomicBool::new(false));
        let job = Job {
            request: request.id(),
            intent: request.intent().clone(),
            cancelled: cancelled.clone(),
            being_read: self.reading.begins(),
        };
        if self.thumbnails.send(job).is_ok() {
            self.active.insert(request.id(), cancelled);
        } else {
            // Поток завершился из-за паники: её текст уже в stderr.
            self.answer_at_once(unavailable(request.id()));
        }
    }

    fn reading(&self) -> Reading {
        self.reading.clone()
    }

    fn drain(&mut self, _now: MediaClock, out: &mut Vec<MediaEvent>) {
        out.append(&mut self.immediate);
        loop {
            match self.results.try_recv() {
                Ok(event) => {
                    // Ответ отменённого запроса опоздал: об отмене уже сообщено.
                    if self.active.remove(&event.request()).is_some() {
                        out.push(event);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => return,
                // Потока больше нет. Всё, за что он взялся, ждало бы вечно.
                Err(mpsc::TryRecvError::Disconnected) => {
                    let left = self.active.drain();
                    out.extend(left.map(|(request, _)| unavailable(request)));
                    return;
                }
            }
        }
    }

    fn cancel(&mut self, request: RequestId, reason: CancelReason, _now: MediaClock) {
        if let Some(cancelled) = self.active.remove(&request) {
            cancelled.store(true, Ordering::Relaxed);
            self.answer_at_once(MediaEvent::Cancelled { request, reason });
        }
    }
}

impl Drop for EngineMediaProvider {
    fn drop(&mut self) {
        // Потоки сами завершатся, когда закроются очереди; просим бросить начатое.
        for cancelled in self.active.values() {
            cancelled.store(true, Ordering::Relaxed);
        }
    }
}

/// Обратный путь к интерфейсу.
struct Replies(Answering<MediaEvent>);

/// Чем кончилась работа для того, кто её делал.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// Чем бы она ни кончилась, её начали и довели до ответа.
    Whole,
    /// Паникой: тому, чем её делали, больше нельзя верить.
    Fallen,
}

impl Replies {
    /// Отвечает тем, что вышло из работы. Упала — это тоже ответ: из-за одного файла остальные картинки не пропадают до перезапуска.
    fn answer(&self, job: &Job, work: impl FnOnce() -> Outcome) -> Ended {
        let Ok(outcome) = catch_unwind(AssertUnwindSafe(work)) else {
            // О самой панике уже сказали терминал и чёрный ящик.
            self.0.answer(MediaEvent::Failed {
                request: job.request,
                error: MediaFailure::DecodeFailed,
            });
            return Ended::Fallen;
        };
        let event = match outcome {
            Ok(event) => event,
            Err(EngineError::Cancelled) => return Ended::Whole,
            Err(error) => {
                // Интерфейс показывает короткую причину, подробности FFmpeg — в журнале.
                eprintln!("Media request failed: {error}");
                MediaEvent::Failed {
                    request: job.request,
                    error: match error {
                        EngineError::SourceMissing(_) => MediaFailure::SourceMissing,
                        _ => MediaFailure::DecodeFailed,
                    },
                }
            }
        };
        self.0.answer(event);
        Ended::Whole
    }
}

fn spawn(
    name: &str,
    replies: Replies,
    work: impl FnOnce(mpsc::Receiver<Job>, &Replies) + Send + 'static,
) -> std::io::Result<mpsc::Sender<Job>> {
    let (queue, jobs) = mpsc::channel();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || work(jobs, &replies))?;
    Ok(queue)
}

impl Job {
    fn check_cancelled(&self) -> Result<(), EngineError> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        Ok(())
    }
}

fn source_path(source: &ResolvedMediaSource) -> Result<&Path, EngineError> {
    source
        .asset_path()
        .map(|path| Path::new(path.as_str()))
        .ok_or_else(|| EngineError::SourceMissing(Default::default()))
}

/// Читает, что лежит в файле. `still_duration` — сколько в монтаже длится неподвижная картинка.
pub fn examine(path: &MediaPath, still_duration: Time) -> Result<SourceReport, EngineError> {
    examine_until(path, still_duration, || false)
}

/// То же, но читать бросают, как только ответа больше не ждут: [`analysis::probe_until`].
pub fn examine_until(
    path: &MediaPath,
    still_duration: Time,
    should_stop: impl Fn() -> bool + Clone + Send + 'static,
) -> Result<SourceReport, EngineError> {
    let info = analysis::probe_until(Path::new(path.as_str()), should_stop)?;
    source_report(&info, path, still_duration)
}

/// Описание для документа: видео без звука остаётся без звука, песня с обложкой — звуком.
fn source_report(
    info: &MediaInfo,
    path: &MediaPath,
    still_duration: Time,
) -> Result<SourceReport, EngineError> {
    let kind = if info.video.is_some() {
        MediaKind::Video
    } else {
        MediaKind::Audio
    };
    let duration = info.duration.map_or(still_duration, to_project_time);
    if duration <= Time::ZERO {
        return Err(EngineError::Open {
            path: path.as_str().into(),
            reason: "нулевая длительность".into(),
        });
    }
    let mut report = SourceReport::of(kind, duration);
    if let Some(video) = &info.video {
        let size = FrameSize::new(video.display_size.width, video.display_size.height).map_err(
            |error| EngineError::Open {
                path: path.as_str().into(),
                reason: format!("неверный размер кадра: {error:?}"),
            },
        )?;
        report = report.with_video(size);
        let rate = video.frame_rate;
        if let Some(rate) =
            rate.and_then(|rate| FrameRate::new(rate.numerator, rate.denominator).ok())
        {
            report = report.with_frame_rate(rate);
        }
        if let Some(profile) = video.marked_profile {
            report = report.with_color(SourceColor::Profile(profile));
        }
    }
    if info.duration.is_none() {
        report = report.into_still_image();
    }
    if info.audio.is_some() {
        report = report.with_audio();
    }
    Ok(report)
}

fn run_thumbnails(jobs: &mpsc::Receiver<Job>, replies: &Replies, gpu: &Gpu) {
    let mut renderer: Option<FrameRenderer> = None;
    let mut are_files_open = false;
    loop {
        let next = if are_files_open {
            jobs.recv_timeout(IDLE_SOURCES)
        } else {
            // Закрывать нечего, и до следующей просьбы просыпаться незачем.
            jobs.recv().map_err(Into::into)
        };
        match next {
            Ok(job) => {
                are_files_open = true;
                let ended = replies.answer(&job, || {
                    let renderer = renderer.get_or_insert_with(|| {
                        FrameRenderer::new(gpu.clone(), RenderPace::Offline)
                    });
                    thumbnail(&job, renderer)
                });
                if ended == Ended::Fallen {
                    renderer = None;
                }
            }
            // Простой: закрываем файлы, чтобы не держать декодеры зря.
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(renderer) = &mut renderer {
                    renderer.close_sources();
                }
                are_files_open = false;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn thumbnail(job: &Job, renderer: &mut FrameRenderer) -> Outcome {
    job.check_cancelled()?;
    let MediaIntent::Thumbnail { source, at, size } = &job.intent;
    let size = PixelSize {
        width: size.width(),
        height: size.height(),
    };
    let path = source_path(source)?;
    let segment = MediaSegment {
        profile: source.color().profile(),
        ..MediaSegment::new(Material::File(path.to_owned()), to_media_time(*at))
    };
    let timeline = Timeline {
        contents: FileContents::of([(path.to_owned(), source.content())]),
        ..single_frame(source.media().value(), segment, size)
    };
    let frame = renderer.render(&timeline, MediaTime::ZERO, size)?;
    if let Some(issue) = frame.issues.into_iter().next() {
        return Err(issue.error);
    }
    Ok(MediaEvent::FrameReady {
        request: job.request,
        at: *at,
        frame: FramePicture::Gpu(frame.texture),
    })
}

/// Таймлайн из одного клипа без оформления: миниатюра рисуется тем же путём, что и превью.
fn single_frame(id: u64, segment: MediaSegment, size: PixelSize) -> Timeline {
    let duration = MediaTime::from_secs_f64(1.0);
    Timeline {
        after_end: AfterEnd::Empty,
        felt_tracks: Vec::new(),
        canvas: size,
        material_frame: size,
        duration,
        visual_tracks: vec![VisualTrack {
            clips: vec![VisualClip {
                id,
                range: MediaRange::new(MediaTime::ZERO, duration),
                content: VisualContent::Media(segment),
                style: Arc::new(PlainLook),
                effects: Effects::default(),
                masks: Effects::default(),
                veil: None,
                matte: None,
                pins: None,
                fall: None,
                copies: None,
                steady: Default::default(),
                blend: BlendMode::Normal,
                shutter: None,
                reckoning: None,
            }],
            ..VisualTrack::default()
        }],
        ..super::playback::empty_timeline()
    }
}

/// Клип без изменений.
#[derive(Debug)]
struct PlainLook;

impl StyleSource for PlainLook {
    fn visual_at(&self, _at: media_engine::timeline::Moment<'_>) -> VisualStyle {
        VisualStyle::default()
    }

    fn gain_at(&self, _at: MediaTime) -> f32 {
        1.0
    }
}

#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;
