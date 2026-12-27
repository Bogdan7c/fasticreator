//! Замер «до и после»: одни и те же числа одной сцены из любой сборки, строкой JSON.
//!
//! `FASTICREATOR_COST_PROJECT=<файл> cargo test --release --bin fasticreator scene_cost -- --ignored --nocapture`.
//! Запускать по одному: видеокарта у замеров общая. Сводит их `tools/core_cost.py`.
#![allow(clippy::unwrap_used)]
use super::frames::timeline_of;
use super::task::OpenMontage;
use crate::{
    editor::{CommandOutcome, CompoundEdit, DocumentChange, EditorCommand, EditorController},
    engine::{
        plan::PlaybackPlan,
        shelves::{FootageLooks, Shelves},
    },
    model::{
        ids::ClipId,
        project::{FrameEdit, LinkPolicy, LookEdit, Place, Project, SequenceId},
        readings::Readings,
        settings::FrameAspectPreset,
    },
};
use media_engine::render::{FrameRenderer, RenderPace};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

/// Середина и хвосты в миллисекундах: средним заминка прячется.
fn spread(mut times: Vec<Duration>) -> String {
    times.sort_unstable();
    let at = |share: f64| {
        let place = ((times.len() - 1) as f64 * share).round() as usize;
        times[place].as_secs_f64() * 1e3
    };
    format!(
        "{{\"p50\":{:.4},\"p95\":{:.4},\"p99\":{:.4},\"max\":{:.4},\"count\":{}}}",
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.0),
        times.len()
    )
}

fn timed(times: usize, mut work: impl FnMut(usize)) -> String {
    let spent = (0..times).map(|number| {
        let started = Instant::now();
        work(number);
        started.elapsed()
    });
    spread(spent.collect())
}

/// Сколько памяти занимает процесс, в мегабайтах.
fn resident() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|line| line.starts_with("VmRSS"));
    let kilobytes = line.and_then(|line| line.split_whitespace().nth(1)?.parse::<f64>().ok());
    kilobytes.unwrap_or(f64::NAN) / 1024.0
}

/// Клиент, который правит документ и сразу читает его со своего места, как окно каждый кадр.
struct Client {
    editor: EditorController,
    place: Place,
    readings: Readings,
    seen: Arc<Project>,
}

impl Client {
    fn new(project: &Project, place: Place) -> Self {
        let mut client = Self {
            editor: EditorController::new(project.clone()),
            place,
            readings: Readings::default(),
            seen: Arc::new(project.clone()),
        };
        client.read();
        client
    }

    fn read(&mut self) {
        let (document, knowledge) = (self.editor.document(), self.editor.knowledge());
        self.seen = self.readings.read(document, self.place, knowledge).unwrap();
    }

    fn turn(&mut self, clip: ClipId, number: usize) -> CommandOutcome {
        let mut style = self.seen.clip(clip).unwrap().style().clone();
        style.opacity = (number % 90) as f32 + 5.0;
        let command = EditorCommand::SetClipStyle { clip, style };
        let outcome = self.editor.apply(self.place, command).unwrap();
        self.read();
        outcome
    }

    /// Ползунок под мышью: правка видна, а запись в истории одна.
    fn dragged(&mut self, clip: ClipId) -> String {
        self.editor.begin_gesture(self.place).unwrap();
        let spent = timed(300, |number| drop(self.turn(clip, number)));
        self.editor.commit_gesture();
        spent
    }
}

/// Тот же монтаж с вертикальным форматом, и показан он.
fn with_a_format(project: &Project) -> (Project, Place) {
    let mut editor = EditorController::new(project.clone());
    let add = FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: String::new(),
    };
    let added = editor.apply(Place::MAIN, EditorCommand::Frames(add));
    let DocumentChange::FormatAdded { format } = *added.unwrap().change() else {
        panic!("формат не появился");
    };
    let place = Place {
        format: Some(format),
        ..Place::MAIN
    };
    (editor.document().clone(), place)
}

/// Первые клипы каждой дорожки собраны в один составной со вторым видом, и открыт этот вид.
fn with_a_look(project: &Project) -> (Project, Place) {
    const FOLDED: usize = 50;
    let mut editor = EditorController::new(project.clone());
    let mut apply = |edit| editor.apply(Place::MAIN, EditorCommand::Compound(edit));
    let tracks = project.tracks().iter();
    let clips = tracks.flat_map(|track| track.clips().iter().take(FOLDED));
    let folded = apply(CompoundEdit::Fold {
        clips: clips.map(|clip| clip.id()).collect(),
        links: LinkPolicy::IgnoreLinks,
        center: None,
    });
    assert!(folded.is_ok(), "{folded:?}");
    let compound = editor.document().compounds().last().unwrap().id();
    let add = LookEdit::Add { like: None };
    let add = CompoundEdit::Look {
        compound,
        edit: add,
    };
    let added = editor.apply(Place::MAIN, EditorCommand::Compound(add));
    let DocumentChange::LookAdded { look } = *added.unwrap().change() else {
        panic!("вид не появился");
    };
    let place = Place {
        look: Some(look),
        ..Place::of(SequenceId::Compound(compound))
    };
    (editor.document().clone(), place)
}

#[test]
#[ignore = "замер, а не проверка"]
fn scene_cost() {
    const FRAMES: usize = 240;
    let path = std::env::var("FASTICREATOR_COST_PROJECT").unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let decode = || crate::project_file::decode(&bytes).unwrap();
    let project: Project = decode();
    let clip = project
        .tracks()
        .iter()
        .find_map(|track| track.clips().first())
        .unwrap()
        .id();
    let mut lines = vec![
        ("open", timed(20, |_| drop(decode()))),
        (
            "clone",
            timed(200, |_| drop(std::hint::black_box(project.clone()))),
        ),
        (
            "encode",
            timed(20, |_| drop(crate::project_file::encode(&project).unwrap())),
        ),
        (
            "plan",
            timed(20, |_| drop(PlaybackPlan::snapshot(&project).unwrap())),
        ),
    ];
    let mut client = Client::new(&project, Place::MAIN);
    let mut outcomes = Vec::new();
    lines.push((
        "command",
        timed(200, |number| outcomes.push(client.turn(clip, number))),
    ));
    // Список изменённого просят не при каждой правке, поэтому и цена у него своя.
    lines.push((
        "touched",
        timed(outcomes.len(), |number| {
            assert_eq!(outcomes[number].touched().len(), 1);
        }),
    ));
    drop(outcomes);
    lines.push((
        "undo",
        timed(100, |_| {
            client.editor.undo().unwrap();
            client.read();
        }),
    ));
    lines.push(("drag", client.dragged(clip)));
    let (formatted, vertical) = with_a_format(&project);
    let mut client = Client::new(&formatted, vertical);
    lines.push(("drag_format", client.dragged(clip)));
    let (looked, light) = with_a_look(&project);
    let mut client = Client::new(&looked, light);
    lines.push(("drag_look", client.dragged(clip)));

    let gpu = media_engine::test_support::gpu();
    let montage = OpenMontage::of(&project, &Shelves::of_system(FootageLooks::usual())).unwrap();
    let Ok(timeline) = timeline_of(&gpu, &montage, &AtomicBool::new(false)) else {
        panic!("монтаж не собрался");
    };
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let count = timeline.frame_rate.frame_index(timeline.duration).max(1) as usize;
    let mut draw = |frame: usize| {
        let at = timeline.frame_rate.frame_start((frame % count) as i64);
        let started = Instant::now();
        let drawn = renderer.render(&timeline, at, timeline.canvas).unwrap();
        let prepared = started.elapsed();
        if let Some(submission) = drawn.submission {
            gpu.wait(submission, Duration::from_secs(20)).unwrap();
        }
        (prepared, started.elapsed())
    };
    let (_, first) = draw(0);
    // Прогрев: конвейеры собраны, файлы открыты, физика посчитана.
    for frame in 0..FRAMES.min(count) {
        draw(frame);
    }
    let (prepared, whole): (Vec<_>, Vec<_>) = (0..FRAMES).map(&mut draw).unzip();
    lines.push(("frame_cpu", spread(prepared)));
    lines.push(("frame", spread(whole)));
    // Прыжки: простое число обходит монтаж вразброс и всегда одинаково.
    let jumps = (0..40).map(|number| draw(number * 7919 % count).1);
    lines.push(("seek", spread(jumps.collect())));
    let used: u64 = gpu.memory().total();
    let lines: Vec<String> = lines
        .iter()
        .map(|(name, numbers)| format!("\"{name}\":{numbers}"))
        .collect();
    println!(
        "COST {{\"scene\":\"{}\",\"first_ms\":{:.1},\"rss_mb\":{:.1},\"gpu_mb\":{:.1},{}}}",
        std::path::Path::new(&path).file_stem().unwrap().display(),
        first.as_secs_f64() * 1e3,
        resident(),
        used as f64 / 1e6,
        lines.join(",")
    );
}
