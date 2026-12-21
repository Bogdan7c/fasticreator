//! Процесс экспорта целиком: настоящая программа получает задание так же, как от редактора,
//! и пишет файл. Готовый файл читает посторонняя программа `ffmpeg`.
//!
//! Проверки с видеокартой запускаются по одной, каждая своим процессом `cargo test`:
//! `cargo test -p fasticut --test export_helper -- --ignored --exact <имя>`.
#![cfg(target_os = "linux")]

use media_engine::test_support::{media, quadrants};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

const SECOND: i64 = 35_280_000;

fn folder(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("fasticut-helper-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Чем закончился процесс, запущенный с таким текстом в stdin.
struct Helper {
    process: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Helper {
    fn start(task: &str) -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_fasticut"))
            .arg("--export-helper")
            // Помощнику окно не нужно, и сеанс рабочего стола он не ищет.
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = process.stdin.take().unwrap();
        input.write_all(task.as_bytes()).unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        Self {
            process,
            input: Some(input),
            output,
        }
    }

    fn next(&mut self) -> Option<Value> {
        let mut line = String::new();
        (self.output.read_line(&mut line).unwrap() > 0)
            .then(|| serde_json::from_str(&line).unwrap())
    }

    /// Закрытый канал значит отмену.
    fn close(&mut self) {
        self.input = None;
    }

    /// Все оставшиеся сообщения и код выхода.
    fn finish(mut self) -> (Vec<Value>, Option<i32>) {
        let messages = std::iter::from_fn(|| self.next()).collect();
        (messages, self.process.wait().unwrap().code())
    }
}

/// Одинаковые для всех клипов поля: проверяется экспорт, а не свойства.
fn clip(id: u64, stream: &str, source: u64, seconds: i64) -> Value {
    let still = json!({"interpolation": "linear", "keys": []});
    json!({
        "id": id, "name": "clip", "content": {"kind": "media", "source": source},
        "stream": stream,
        "timeline": {"start_ticks": 0, "end_ticks": seconds * SECOND},
        "source_start_ticks": 0, "speed": {"numerator": 1, "denominator": 1},
        "style": {
            "scale": 100.0, "scale_y": 100.0, "pos_x": 0.0, "pos_y": 0.0, "rotation": 0.0,
            "opacity": 100.0, "uniform_scale": true, "crop_left": 0.0, "crop_right": 0.0,
            "crop_top": 0.0, "crop_bottom": 0.0, "volume": 100.0, "exposure": 0.0,
            "saturation": 0.0, "blend": true, "stabilize": false, "denoise": false,
            "auto_reframe": false, "animation": null
        },
        "keyframes": {
            "position_x": still, "position_y": still, "scale": still, "rotation": still,
            "opacity": still, "volume": still
        },
        "effects": [], "link": null
    })
}

/// Цветные четверти и щелчок на первой секунде; экспортируется отрезок с 0.5 с.
fn task(output: &Path, video: &Path, container: &str, codec: &str, seconds: i64) -> String {
    let click = media(
        "helper-click.wav",
        "-f lavfi -i aevalsrc=if(between(t\\,1\\,1.05)\\,0.8*sin(2*PI*1000*t)):s=48000:d=2 -ac 2 -c:a pcm_f32le",
    );
    let source = |id: u64, name: &str, kind: &str, path: &Path| {
        json!({
            "id": id, "name": name, "kind": kind,
            "streams": {"video": kind == "video", "audio": kind == "audio"},
            "duration_ticks": 2 * SECOND, "frame_size": null, "path": path
        })
    };
    let track = |id: u64, kind: &str, clip: Value| {
        json!({
            "id": id, "kind": kind, "name": kind, "visible": true, "locked": false,
            "muted": false, "clips": [clip]
        })
    };
    let project = json!({
        "format": "fasticut-project", "version": 1,
        "project": {
            "settings": {
                "frame_size": {"width": 1280, "height": 720},
                "frame_rate": {"numerator": 30, "denominator": 1},
                "audio": {"sample_rate_hz": 48000, "channels": 2}, "preview_quality": "full"
            },
            "sources": [
                source(1, "quadrants.mp4", "video", video),
                source(2, "click.wav", "audio", &click)
            ],
            "tracks": [
                track(3, "video", clip(4, "video", 1, 2)),
                track(5, "audio", clip(6, "audio", 2, 2))
            ],
            "markers": [], "transitions": []
        }
    });
    let task = json!({
        "project": project.to_string(), "output": output,
        "start_ticks": SECOND / 2, "end_ticks": SECOND / 2 + seconds * SECOND,
        "width": 1280, "height": 720,
        "frame_rate_numerator": 30, "frame_rate_denominator": 1,
        "format": {"container": container, "codec": codec},
        "video_bit_rate": 8_000_000, "audio_bit_rate": 256_000
    });
    format!("{task}\n")
}

fn names(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn ffmpeg(before: &[&str], file: &Path, after: &[&str]) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror"])
        .args(before)
        .arg("-i")
        .arg(file)
        .args(after)
        .arg("-")
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn closed_channel_and_broken_task_end_with_a_clear_answer() {
    let mut silent = Helper::start("");
    silent.close();
    assert_eq!(silent.finish(), (vec![json!("cancelled")], Some(0)));
    let (messages, code) = Helper::start("не задание\n").finish();
    assert_eq!(code, Some(1));
    let [message] = &messages[..] else {
        panic!("{messages:?}");
    };
    assert!(message["failed"].as_str().unwrap().contains("task"));
}

#[test]
fn missing_source_is_named_and_nothing_is_written() {
    let folder = folder("missing");
    let output = folder.join("film.mp4");
    let task = task(
        &output,
        Path::new("/nonexistent/clip.mp4"),
        "mp4",
        "h264",
        1,
    );
    let (messages, code) = Helper::start(&task).finish();
    assert_eq!(
        messages,
        [json!({"failed": "Missing files: quadrants.mp4"})]
    );
    assert_eq!(code, Some(1));
    assert!(names(&folder).is_empty());
    std::fs::remove_dir_all(folder).unwrap();
}

/// Файл готов, и посторонняя программа видит в нём ту же картинку и тот же звук.
fn finished_file_is_right(container: &str, codec: &str) {
    let folder = folder(&format!("{container}-{codec}"));
    let output = folder.join(format!("film.{container}"));
    let (messages, code) =
        Helper::start(&task(&output, &quadrants(), container, codec, 1)).finish();
    assert_eq!(messages.last(), Some(&json!("finished")), "{messages:?}");
    assert_eq!(code, Some(0));
    let progress: Vec<f64> = messages
        .iter()
        .filter_map(|message| message["progress"].as_f64())
        .collect();
    assert!(progress.len() > 3 && progress.is_sorted(), "{progress:?}");
    assert_eq!(names(&folder), [format!("film.{container}")]);

    let raw = ["-f", "rawvideo", "-pix_fmt", "rgb24"];
    let frames = ffmpeg(&[], &output, &raw);
    let frame = 1280 * 720 * 3;
    assert_eq!(frames.len(), frame * 30, "в секунде должно быть 30 кадров");
    // Каждый кадр, а не только первый: сбой кодера портит и середину файла.
    for (index, pixels) in frames.chunks_exact(frame).enumerate() {
        for (x, y, expected) in [
            (320, 180, [255, 0, 0]),
            (960, 180, [0, 255, 0]),
            (320, 540, [0, 0, 255]),
            (960, 540, [255, 255, 255]),
        ] {
            let at = (y * 1280 + x) * 3;
            let color = &pixels[at..at + 3];
            let close = color
                .iter()
                .zip(expected)
                .all(|(&actual, wanted)| actual.abs_diff(wanted) <= 12);
            assert!(close, "кадр {index}, точка {x}×{y}: {color:?}");
        }
    }
    let sound = ffmpeg(
        &["-vn"],
        &output,
        &["-f", "s16le", "-ac", "1", "-ar", "48000"],
    );
    let onset = sound
        .as_chunks::<2>()
        .0
        .iter()
        .position(|sample| i16::from_le_bytes(*sample).unsigned_abs() > 9_000)
        .unwrap() as f64
        / 48_000.0;
    assert!((onset - 0.5).abs() < 0.005, "щелчок в {onset} с");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn h264_mp4_is_written_by_a_separate_process() {
    finished_file_is_right("mp4", "h264");
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn hevc_mov_is_written_by_a_separate_process() {
    finished_file_is_right("mov", "hevc");
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn hevc_mkv_is_written_by_a_separate_process() {
    finished_file_is_right("mkv", "hevc");
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn closed_channel_stops_the_export_and_keeps_the_previous_file() {
    let folder = folder("cancel");
    let output = folder.join("film.mp4");
    std::fs::write(&output, "прежний ролик").unwrap();
    let mut helper = Helper::start(&task(&output, &quadrants(), "mp4", "h264", 1));
    assert!(helper.next().unwrap()["progress"].is_f64());
    helper.close();
    let (messages, code) = helper.finish();
    assert_eq!(messages.last(), Some(&json!("cancelled")), "{messages:?}");
    assert_eq!(code, Some(0));
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "прежний ролик");
    assert_eq!(names(&folder), ["film.mp4"]);
    std::fs::remove_dir_all(folder).unwrap();
}
