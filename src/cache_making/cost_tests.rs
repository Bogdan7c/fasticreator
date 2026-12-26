//! Замер «до и после»: одни и те же числа одной сцены из любой сборки, строкой JSON.
//!
//! `FASTICREATOR_COST_PROJECT=<файл> cargo test --release --bin fasticreator scene_cost -- --ignored --nocapture`.
//! Запускать по одному: видеокарта у замеров общая. Сводит их `tools/core_cost.py`.
#![allow(clippy::unwrap_used)]
use super::frames::timeline_of;
use super::task::OpenMontage;
use crate::{
    editor::{EditorCommand, EditorController},
    engine::{
        plan::PlaybackPlan,
        shelves::{FootageLooks, Shelves},
    },
    model::project::Project,
};
use media_engine::render::{FrameRenderer, RenderPace};
use std::{
    sync::atomic::AtomicBool,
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
    let mut editor = EditorController::new(project.clone());
    let turned = |editor: &EditorController, number: usize| {
        let mut style = editor.document().clip(clip).unwrap().style().clone();
        style.opacity = (number % 90) as f32 + 5.0;
        EditorCommand::SetClipStyle { clip, style }
    };
    lines.push((
        "command",
        timed(200, |number| {
            let command = turned(&editor, number);
            editor.apply(command).unwrap();
        }),
    ));
    lines.push(("undo", timed(100, |_| drop(editor.undo().unwrap()))));
    // Ползунок под мышью: правка видна, а запись в истории одна.
    editor.begin_gesture().unwrap();
    lines.push((
        "drag",
        timed(300, |number| {
            let command = turned(&editor, number);
            editor.apply(command).unwrap();
        }),
    ));
    editor.commit_gesture();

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
