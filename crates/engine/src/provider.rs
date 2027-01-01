//! Фоновая работа с файлами через движок: сведения и миниатюры.
//!
//! У каждого вида работы свой поток: миниатюры не задерживают разбор новых файлов. Миниатюра остаётся в видеопамяти.
use crate::model::source_color::SourceColor;
use crate::{
    media::{
        CancelReason, FramePicture, MediaClock, MediaEvent, MediaFailure, MediaIntent, MediaPath,
        RequestId, ResolvedMediaSource, SourceReport, capability::MediaCapabilities,
        provider::MediaProvider, request::MediaRequest,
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

/// Настройки, от которых зависит разбор файла.
#[derive(Debug, Clone, Copy)]
pub struct ProviderSettings {
    /// Длительность, с которой в монтаж попадает неподвижная картинка.
    pub still_duration: Time,
}

/// Работа одного запроса. Флаг отмены общий с исполнителем.
struct Job {
    request: RequestId,
    intent: MediaIntent,
    cancelled: Arc<AtomicBool>,
}

pub struct EngineMediaProvider {
    analysis: mpsc::Sender<Job>,
    thumbnails: mpsc::Sender<Job>,
    results: mpsc::Receiver<MediaEvent>,
    /// Запросы, ответа на которые ещё ждут.
    active: HashMap<RequestId, Arc<AtomicBool>>,
    /// Ответы, готовые без работы потоков: отмены и немедленные отказы.
    immediate: Vec<MediaEvent>,
}

impl EngineMediaProvider {
    pub fn new(gpu: Gpu, wake: Wake, settings: ProviderSettings) -> std::io::Result<Self> {
        let (reply, results) = mpsc::channel();
        let replies = Replies { reply, wake };
        Ok(Self {
            analysis: spawn(
                "fasticreator-probe",
                replies.clone(),
                move |jobs, replies| {
                    for job in jobs {
                        replies.answer(&job, analyze(&job, settings));
                    }
                },
            )?,
            thumbnails: spawn("fasticreator-thumbnails", replies, move |jobs, replies| {
                run_thumbnails(&jobs, replies, &gpu);
            })?,
            results,
            active: HashMap::new(),
            immediate: Vec::new(),
        })
    }
}

impl MediaProvider for EngineMediaProvider {
    fn capabilities(&self) -> MediaCapabilities {
        MediaCapabilities::all_supported()
    }

    fn submit(&mut self, request: &MediaRequest, _now: MediaClock) {
        let queue = match request.intent() {
            MediaIntent::AnalyzeSource { .. } => &self.analysis,
            MediaIntent::Thumbnail { .. } => &self.thumbnails,
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let job = Job {
            request: request.id(),
            intent: request.intent().clone(),
            cancelled: cancelled.clone(),
        };
        if queue.send(job).is_ok() {
            self.active.insert(request.id(), cancelled);
        } else {
            // Поток завершился из-за паники: её текст уже в stderr.
            self.immediate.push(MediaEvent::Failed {
                request: request.id(),
                error: MediaFailure::ProviderUnavailable,
            });
        }
    }

    fn drain(&mut self, _now: MediaClock, out: &mut Vec<MediaEvent>) {
        out.append(&mut self.immediate);
        for event in self.results.try_iter() {
            // Ответ отменённого запроса опоздал: об отмене уже сообщено.
            if self.active.remove(&event.request()).is_some() {
                out.push(event);
            }
        }
    }

    fn cancel(&mut self, request: RequestId, reason: CancelReason, _now: MediaClock) {
        if let Some(cancelled) = self.active.remove(&request) {
            cancelled.store(true, Ordering::Relaxed);
            self.immediate
                .push(MediaEvent::Cancelled { request, reason });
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

/// Обратный путь к интерфейсу: ответ и просьба перерисовать окно.
#[derive(Clone)]
struct Replies {
    reply: mpsc::Sender<MediaEvent>,
    wake: Wake,
}

impl Replies {
    fn answer(&self, job: &Job, outcome: Outcome) {
        let event = match outcome {
            Ok(event) => event,
            Err(EngineError::Cancelled) => return,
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
        // Получателя нет только при закрытии приложения.
        if self.reply.send(event).is_ok() {
            (self.wake)();
        }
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

fn wrong_queue() -> EngineError {
    EngineError::InvalidRequest("запрос попал не в свою очередь".into())
}

fn source_path(source: &ResolvedMediaSource) -> Result<&Path, EngineError> {
    source
        .asset_path()
        .map(|path| Path::new(path.as_str()))
        .ok_or_else(|| EngineError::SourceMissing(Default::default()))
}

fn analyze(job: &Job, settings: ProviderSettings) -> Outcome {
    job.check_cancelled()?;
    let MediaIntent::AnalyzeSource { path } = &job.intent else {
        return Err(wrong_queue());
    };
    Ok(MediaEvent::SourceAnalyzed {
        request: job.request,
        path: path.clone(),
        report: {
            let cancelled = Arc::clone(&job.cancelled);
            let should_stop = move || cancelled.load(Ordering::Relaxed);
            examine_until(path, settings.still_duration, should_stop)?
        },
    })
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
    source_report(&info, path, ProviderSettings { still_duration })
}

/// Описание для документа: видео без звука остаётся без звука, песня с обложкой — звуком.
fn source_report(
    info: &MediaInfo,
    path: &MediaPath,
    settings: ProviderSettings,
) -> Result<SourceReport, EngineError> {
    let kind = if info.video.is_some() {
        MediaKind::Video
    } else {
        MediaKind::Audio
    };
    let duration = info
        .duration
        .map_or(settings.still_duration, to_project_time);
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
                let renderer = renderer
                    .get_or_insert_with(|| FrameRenderer::new(gpu.clone(), RenderPace::Offline));
                replies.answer(&job, thumbnail(&job, renderer));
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
    let MediaIntent::Thumbnail { source, at, size } = &job.intent else {
        return Err(wrong_queue());
    };
    let size = PixelSize {
        width: size.width(),
        height: size.height(),
    };
    let file = Material::File(source_path(source)?.to_owned());
    let segment = MediaSegment {
        profile: source.color().profile(),
        ..MediaSegment::new(file, to_media_time(*at))
    };
    let timeline = single_frame(source.media().value(), segment, size);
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
