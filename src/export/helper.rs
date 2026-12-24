//! Процесс-помощник: читает задание, собирает тот же монтаж, что показывает превью, и пишет файл.
use super::protocol::{ExportTask, HelperMessage, to_line};
use super::request::{ExportCodec, ExportContainer};
use crate::effect_trial::{HelperJudge, permits_now};
use crate::engine::{
    automation::{SoundAutomation, listen_to},
    build_timeline,
    plan::{MontagePlan, PlaybackPlan},
    shelves::{Shelves, steady_shelf},
    steady_making::{ReadyPaths, need_of},
};
use crate::model::ids::MediaId;
use crate::model::project::{ClipContent, Project};
use crate::model::steadiness::SteadyOrder;
use crate::model::time::{Time, TimeRange};
use crate::project_file::unresolved_sources;
use crate::ui::notices::engine_error_text;
use media_engine::{
    Gpu, Neural, Validation,
    cleaning::clean_now,
    error::EngineError,
    export::{Container, ExportSettings, SoundTrack, VideoCodec, export},
    steady::steady_now,
    time::{FrameRate, MediaRange, MediaTime},
    timeline::{PixelSize, Timeline},
    veils::make_now,
};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Read, Write},
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Чаще сообщать незачем: полоса в окне сдвинется меньше чем на точку.
const PROGRESS_STEP: f64 = 0.005;

/// Выполняет одно задание из stdin. Итог уходит последней строкой stdout.
pub(crate) fn run() -> ExitCode {
    let message = match read_task().and_then(|(task, cancel)| perform(&task, &cancel)) {
        Ok(()) => HelperMessage::Finished,
        Err(Stop::Cancelled) => HelperMessage::Cancelled,
        Err(Stop::Failed(reason)) => HelperMessage::Failed(reason),
    };
    if let Err(error) = send(&message) {
        eprintln!("export: некому сообщить итог {message:?}: {error}");
        return ExitCode::FAILURE;
    }
    match message {
        HelperMessage::Failed(_) => ExitCode::FAILURE,
        _ => ExitCode::SUCCESS,
    }
}

enum Stop {
    Cancelled,
    Failed(String),
}

impl From<String> for Stop {
    fn from(reason: String) -> Self {
        Self::Failed(reason)
    }
}

impl From<EngineError> for Stop {
    fn from(error: EngineError) -> Self {
        // Подробности для разбора; пользователю уходит короткая причина.
        eprintln!("export: {error}");
        match error {
            EngineError::Cancelled => Self::Cancelled,
            EngineError::Encode(reason) => {
                Self::Failed(format!("The video encoder failed: {reason}"))
            }
            EngineError::Output { reason, .. } => {
                Self::Failed(format!("The file cannot be written: {reason}"))
            }
            EngineError::InvalidRequest(_) => {
                Self::Failed("This montage cannot be exported with these settings.".to_owned())
            }
            other => Self::Failed(engine_error_text(&other)),
        }
    }
}

/// Читает задание и начинает следить за каналом: его конец значит отмену.
fn read_task() -> Result<(ExportTask, Arc<AtomicBool>), Stop> {
    let mut input = BufReader::new(std::io::stdin());
    let mut line = String::new();
    let read = input
        .read_line(&mut line)
        .map_err(|error| format!("The export task cannot be read: {error}"))?;
    if read == 0 {
        return Err(Stop::Cancelled);
    }
    let task = serde_json::from_str(&line)
        .map_err(|error| format!("The export task cannot be read: {error}"))?;
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    std::thread::Builder::new()
        .name("export-cancel".into())
        .spawn(move || {
            // Сбой чтения — тоже потерянный редактор.
            let _ = input.read_to_end(&mut Vec::new());
            flag.store(true, Ordering::Relaxed);
        })
        .map_err(|error| format!("The exporter cannot start: {error}"))?;
    Ok((task, cancel))
}

fn perform(task: &ExportTask, cancel: &AtomicBool) -> Result<(), Stop> {
    let mut project = task.project()?;
    let range = TimeRange::new(
        Time::from_ticks(task.start_ticks),
        Time::from_ticks(task.end_ticks),
    )
    .map_err(|error| format!("The export range is wrong: {error:?}"))?;
    let plan = PlaybackPlan::snapshot(&project)
        .map_err(|error| format!("The project cannot be read: {error:?}"))?;
    let offline: HashSet<MediaId> = unresolved_sources(&project).into_iter().collect();
    let lost = lost_sources(&project, &plan, range, &offline);
    if !lost.is_empty() {
        return Err(Stop::Failed(format!("Missing files: {}", lost.join(", "))));
    }
    let hearing = listen_to(&plan, cancel)?;
    let automation = SoundAutomation::of(&plan, &hearing);
    let gpu = Gpu::headless(Validation::from_environment()).map_err(EngineError::from)?;
    let mut reported = 0.0;
    let mut report = |done: f64| {
        if done - reported < PROGRESS_STEP {
            return;
        }
        reported = done;
        if send(&HelperMessage::Progress(done)).is_err() {
            // Редактора больше нет: дописывать файл не для кого.
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let orders = project.steady_orders();
    let mut shelves = Shelves::of_system();
    let mut prepared = 0.0;
    if !orders.is_empty() {
        prepared = STEADY_SHARE;
        shelves.steadied = steady_paths(&gpu, &project, &orders, cancel, &mut |done| {
            report(STEADY_SHARE * f64::from(done));
        })?;
        project.show_steady_pictures(shelves.steadied.pictures());
    }
    // Титры и маски едут за выправленным кадром, поэтому снимок монтажа берётся заново.
    let plan = PlaybackPlan::snapshot(&project)
        .map_err(|error| format!("The project cannot be read: {error:?}"))?;
    // Редактор обычно уже всё проверил, и итоги просто читаются с диска.
    let permits = permits_now(&HelperJudge::new(&gpu), &project);
    let timeline = build_timeline(&plan, &offline, &automation, &shelves, &permits);
    let settings = settings(task);
    let mut cleaned = prepared;
    if matches!(settings.sound, SoundTrack::Aac { .. }) {
        clean_voices(&gpu, &timeline, cancel, &mut |done| {
            cleaned = prepared + CLEANING_SHARE;
            report(prepared + CLEANING_SHARE * f64::from(done));
        })?;
    }
    let veils = timeline.veils_to_make();
    if !veils.is_empty() {
        let before = cleaned;
        cleaned += VEIL_SHARE;
        make_now(&gpu, &veils, cancel, &mut |done| {
            report(before + VEIL_SHARE * f64::from(done));
        })?;
    }
    export(&gpu, &timeline, &settings, cancel, &mut |done| {
        report(cleaned + (1.0 - cleaned) * done);
    })?;
    Ok(())
}

/// Доля полосы, которая достаётся очистке голоса, если её ещё не сделал редактор.
const CLEANING_SHARE: f64 = 0.2;
/// То же для накидок.
const VEIL_SHARE: f64 = 0.2;
/// И для стабилизации.
const STEADY_SHARE: f64 = 0.15;

/// Пути камеры для всех клипов, которым нужна стабилизация. Замеры редактора берутся с диска.
fn steady_paths(
    gpu: &Gpu,
    project: &Project,
    orders: &[SteadyOrder],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<ReadyPaths, Stop> {
    let wanted = orders.iter();
    let wanted = wanted.filter_map(|order| Some((*order, need_of(project, order)?)));
    let (orders, needs): (Vec<_>, Vec<_>) = wanted.unzip();
    // За пределом следит окно редактора: помощник про него не знает.
    let shelf = steady_shelf(u64::MAX);
    let ready = steady_now(gpu, &shelf, &needs, cancel, progress)?;
    let ready = orders.into_iter().zip(ready);
    Ok(ready
        .filter_map(|(order, path)| Some((order, path?)))
        .collect())
}

/// Дочищает голоса, до которых редактор не дошёл. В превью такая минута звучит с шумом, а в
/// готовый файл шум попасть не должен.
fn clean_voices(
    gpu: &Gpu,
    timeline: &Timeline,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Stop> {
    let needs = timeline.voices_to_clean(MediaTime::ZERO);
    if needs.is_empty() {
        return Ok(());
    }
    let neural = Neural::start(gpu.clone(), || {})
        .map_err(|error| format!("The voice cannot be cleaned: {error}"))?;
    Ok(clean_now(&neural, &needs, cancel, progress)?)
}

/// Имена материалов, которые слышны или видны в отрезке, но чьих файлов нет на месте.
/// Превью такие клипы пропускает, а в готовом файле тихая потеря недопустима.
fn lost_sources(
    project: &Project,
    plan: &PlaybackPlan,
    range: TimeRange,
    offline: &HashSet<MediaId>,
) -> Vec<String> {
    let mut lost = Vec::new();
    collect_lost(plan, plan.montage(), range, &mut |source| {
        if !offline.contains(&source) {
            return;
        }
        let name = project
            .media_source(source)
            .map_or_else(String::new, |source| source.name().to_owned());
        if !lost.contains(&name) {
            lost.push(name);
        }
    });
    lost
}

/// Называет каждый материал отрезка, спускаясь и в составные клипы. Внутри составного
/// смотрим всё содержимое: переход и смена скорости заглядывают и за показанный кусок.
fn collect_lost(
    plan: &PlaybackPlan,
    montage: &MontagePlan,
    range: TimeRange,
    visit: &mut impl FnMut(MediaId),
) {
    let clips = [montage.visual(), montage.audio()]
        .into_iter()
        .flat_map(|branch| branch.tracks())
        .filter(|track| track.contributes_to_output())
        .flat_map(|track| track.clips())
        .filter(|clip| clip.enabled() && clip.timeline().intersects(range));
    for clip in clips {
        match clip.content() {
            ClipContent::Media(source) => visit(*source),
            ClipContent::Compound(compound) => {
                let Some(inner) = plan.compound(*compound) else {
                    continue;
                };
                // У пустого содержимого нет и материалов.
                if let Ok(whole) = TimeRange::new(Time::ZERO, inner.duration()) {
                    collect_lost(plan, inner, whole, visit);
                }
            }
            ClipContent::Text { .. } | ClipContent::Adjustment => {}
        }
    }
}

fn settings(task: &ExportTask) -> ExportSettings {
    ExportSettings {
        path: task.output.clone(),
        range: MediaRange::new(
            MediaTime::from_ticks(task.start_ticks),
            MediaTime::from_ticks(task.end_ticks),
        ),
        size: PixelSize {
            width: task.width,
            height: task.height,
        },
        frame_rate: FrameRate {
            numerator: task.frame_rate_numerator,
            denominator: task.frame_rate_denominator,
        },
        container: match task.format.container {
            ExportContainer::Mp4 => Container::Mp4,
            ExportContainer::Mov => Container::Mov,
            ExportContainer::Mkv => Container::Mkv,
        },
        codec: match task.format.codec {
            ExportCodec::H264 => VideoCodec::H264,
            ExportCodec::Hevc => VideoCodec::Hevc,
            ExportCodec::Av1 => VideoCodec::Av1,
        },
        video_bit_rate: task.video_bit_rate,
        sound: task
            .audio_bit_rate
            .map_or(SoundTrack::None, |bit_rate| SoundTrack::Aac { bit_rate }),
    }
}

fn send(message: &HelperMessage) -> Result<(), String> {
    let line = to_line(message)?;
    let mut output = std::io::stdout().lock();
    output
        .write_all(line.as_bytes())
        .and_then(|()| output.flush())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::project::TrackKind;

    #[test]
    fn lost_files_are_named_once_and_only_when_they_are_used() {
        let project = super::super::request::tests::demo();
        let plan = PlaybackPlan::snapshot(&project).unwrap();
        let whole = TimeRange::new(Time::ZERO, project.content_duration()).unwrap();
        let video = project
            .tracks()
            .iter()
            .find(|track| track.kind() == TrackKind::Video && !track.clips().is_empty())
            .unwrap();
        let source = video.clips()[0].media_source().unwrap();
        let name = project.media_source(source).unwrap().name().to_owned();
        let offline = HashSet::from([source]);
        assert_eq!(lost_sources(&project, &plan, whole, &offline), [name]);
        assert!(lost_sources(&project, &plan, whole, &HashSet::new()).is_empty());
        let far = Time::from_ticks(whole.end().ticks() + 1);
        let after = TimeRange::new(whole.end(), far).unwrap();
        assert!(lost_sources(&project, &plan, after, &offline).is_empty());
    }
}
