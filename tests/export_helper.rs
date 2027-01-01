//! Процесс экспорта целиком: настоящая программа получает задание так же, как от редактора,
//! и пишет файл. Готовый файл читает посторонняя программа `ffmpeg`.
//!
//! Проверки с видеокартой запускаются по одной, каждая своим процессом `cargo test`:
//! `cargo test -p fasticreator --test export_helper -- --ignored --exact <имя>`.
#![cfg(target_os = "linux")]

mod own_home;

use media_engine::{
    audio::GraphSettings,
    denoise::NoiseLook,
    detail::DetailLook,
    export::{IfTaken, Publishing},
    films::FilmStyle,
    smooth::SmoothLook,
    test_support::{media, quadrants},
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

const SECOND: i64 = 35_280_000;

fn folder(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("fasticreator-helper-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Файл дописан, и помощник ждёт слова редактора.
const READY: &str = "ready_to_place";

/// Чем закончился процесс, запущенный с таким текстом в stdin.
struct Helper {
    process: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Helper {
    fn start(task: &str) -> Self {
        let mut process = own_home::editor()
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

    /// Разрешает поставить готовый файл на место: без этого слова помощник ждёт.
    fn let_it_place(&mut self) {
        let input = self.input.as_mut().unwrap();
        input.write_all(b"place\n").unwrap();
    }

    /// Закрытый канал значит отмену.
    fn close(&mut self) {
        self.input = None;
    }

    /// Все оставшиеся сообщения и код выхода. Отвечает, как редактор: файл готов — ставь.
    fn finish(mut self) -> (Vec<Value>, Option<i32>) {
        let mut messages = Vec::new();
        while let Some(message) = self.next() {
            if message == READY && self.input.is_some() {
                self.let_it_place();
            }
            messages.push(message);
        }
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
#[derive(Clone, Copy)]
struct Movie {
    container: &'static str,
    codec: &'static str,
    width: usize,
    height: usize,
}

const H264_MP4: Movie = Movie {
    container: "mp4",
    codec: "h264",
    width: 1280,
    height: 720,
};

/// Слой эффектов в документе: клип без материала на своей дорожке.
fn layer(id: u64, stream: &str, seconds: i64) -> Value {
    let mut layer = clip(id, stream, 0, seconds);
    layer["content"] = json!({"kind": "adjustment"});
    layer
}

fn track(id: u64, kind: &str, clip: Value) -> Value {
    json!({
        "id": id, "kind": kind, "name": kind, "visible": true, "locked": false,
        "muted": false, "clips": [clip]
    })
}

fn task(output: &Path, video: &Path, movie: Movie) -> String {
    let tracks = json!([
        track(3, "video", clip(4, "video", 1, 2)),
        track(5, "audio", clip(6, "audio", 2, 2))
    ]);
    task_with_tracks(output, video, movie, tracks)
}

fn task_with_tracks(output: &Path, video: &Path, movie: Movie, tracks: Value) -> String {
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
    let project = json!({
        "format": "fasticreator-project", "version": 2,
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
            "tracks": tracks,
            "markers": [], "transitions": []
        }
    });
    let task = json!({
        "project": project.to_string(), "output": output,
        "publishing": Publishing::default(),
        "start_ticks": SECOND / 2, "end_ticks": SECOND / 2 + SECOND,
        "width": movie.width, "height": movie.height, "crops": false,
        "frame_rate_numerator": 30, "frame_rate_denominator": 1,
        "format": {"container": movie.container, "codec": movie.codec},
        "video_bit_rate": 8_000_000, "audio_bit_rate": 256_000,
        // Чем готовить кадры впрок: в этих роликах готовить нечего, поэтому всё по умолчанию.
        "prepared": FilmStyle::default(), "noise": NoiseLook::default(),
        "detail": DetailLook::default(), "kept_physics": null,
        // Столько ждать слова о переезде: проверка отвечает сразу.
        "word_wait": {"secs": 60, "nanos": 0},
        "sound": {"graph": GraphSettings::default(), "longest_tail": {"secs": 30, "nanos": 0}},
        "smooth": {"look": SmoothLook::default(), "shutter": 0.5},
        "recipe": {
            "follower": "", "edge": "", "detail": 0, "soft_reach": 0.0, "hair_reach": 0.0,
            "hardness": 0.0, "fix_blend": 0.0
        }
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
    let task = task(&output, Path::new("/nonexistent/clip.mp4"), H264_MP4);
    let (messages, code) = Helper::start(&task).finish();
    assert_eq!(
        messages,
        [json!({"failed": {"missing_files": ["quadrants.mp4"]}})]
    );
    assert_eq!(code, Some(1));
    assert!(names(&folder).is_empty());
    std::fs::remove_dir_all(folder).unwrap();
}

/// Место заняли, пока заказ шёл к помощнику. Чужой файл цел, до кодера дело не дошло, а причина названа словом, а не фразой.
#[test]
fn a_file_that_must_not_be_replaced_stops_the_helper() {
    let folder = folder("taken");
    let output = folder.join("film.mp4");
    std::fs::write(&output, "чужая работа").unwrap();
    let task = task(&output, &quadrants(), H264_MP4);
    let mut task: Value = serde_json::from_str(&task).unwrap();
    task["publishing"] = json!(Publishing {
        if_taken: IfTaken::Refuse,
        folder: None,
    });
    let (messages, code) = Helper::start(&format!("{task}\n")).finish();
    let refused = json!({ "failed": { "engine": { "place_taken": { "file": "film.mp4" } } } });
    assert_eq!(messages.last(), Some(&refused), "{messages:?}");
    assert_eq!(code, Some(1));
    assert_eq!(names(&folder), ["film.mp4"]);
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "чужая работа");
    std::fs::remove_dir_all(folder).unwrap();
}

/// Файл готов, и посторонняя программа видит в нём ту же картинку и тот же звук.
fn finished_file_is_right(movie: Movie) {
    let Movie {
        container,
        codec,
        width,
        height,
    } = movie;
    let folder = folder(&format!("{container}-{codec}"));
    let output = folder.join(format!("film.{container}"));
    let (messages, code) = Helper::start(&task(&output, &quadrants(), movie)).finish();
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
    let frame = width * height * 3;
    assert_eq!(frames.len(), frame * 30, "в секунде должно быть 30 кадров");
    // Каждый кадр, а не только первый: сбой кодера портит и середину файла.
    for (index, pixels) in frames.chunks_exact(frame).enumerate() {
        for (x, y, expected) in [
            (width / 4, height / 4, [255, 0, 0]),
            (width * 3 / 4, height / 4, [0, 255, 0]),
            (width / 4, height - 1, [0, 0, 255]),
            // Самый угол: кодеры добавляют чёрный край, и в файле его быть не должно.
            (width - 1, height - 1, [255, 255, 255]),
        ] {
            let at = (y * width + x) * 3;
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
    finished_file_is_right(H264_MP4);
}

/// Слой чёрно-белой картинки лежит на первой секунде, немой звуковой слой — на всём фильме.
#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn effect_layers_are_in_the_finished_file() {
    let folder = folder("layers");
    let output = folder.join("film.mp4");
    let mut gray = layer(8, "video", 1);
    gray["effects"] = json!([{
        "id": 20, "enabled": true,
        "kind": {"kind": "built_in", "effect": "monochrome", "values": {}}
    }]);
    let mut mute = layer(10, "audio", 2);
    mute["style"]["volume"] = json!(0.0);
    let tracks = json!([
        track(7, "video", gray),
        track(3, "video", clip(4, "video", 1, 2)),
        track(9, "audio", mute),
        track(5, "audio", clip(6, "audio", 2, 2))
    ]);
    let task = task_with_tracks(&output, &quadrants(), H264_MP4, tracks);
    let (messages, code) = Helper::start(&task).finish();
    assert_eq!(messages.last(), Some(&json!("finished")), "{messages:?}");
    assert_eq!(code, Some(0));

    let raw = ["-f", "rawvideo", "-pix_fmt", "rgb24"];
    let frames = ffmpeg(&[], &output, &raw);
    let frame = H264_MP4.width * H264_MP4.height * 3;
    let at = (H264_MP4.height / 4 * H264_MP4.width + H264_MP4.width / 4) * 3;
    // Экспорт начат с половины секунды: слой кончается на пятнадцатом кадре.
    for (index, pixels) in frames.chunks_exact(frame).enumerate() {
        let [red, green, blue] = [pixels[at], pixels[at + 1], pixels[at + 2]];
        let is_gray = red.abs_diff(green) <= 6 && green.abs_diff(blue) <= 6;
        assert_eq!(is_gray, index < 15, "кадр {index}: {red} {green} {blue}");
    }
    let sound = ffmpeg(&["-vn"], &output, &["-f", "s16le", "-ac", "1"]);
    let samples = sound.as_chunks::<2>().0.iter();
    let loudest = samples.map(|sample| i16::from_le_bytes(*sample).unsigned_abs());
    assert!(
        loudest.max().unwrap() < 100,
        "звуковой слой должен заглушить щелчок"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn hevc_mov_is_written_by_a_separate_process() {
    finished_file_is_right(Movie {
        container: "mov",
        codec: "hevc",
        ..H264_MP4
    });
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn hevc_mkv_is_written_by_a_separate_process() {
    finished_file_is_right(Movie {
        container: "mkv",
        codec: "hevc",
        ..H264_MP4
    });
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn av1_full_hd_has_no_black_edge() {
    finished_file_is_right(Movie {
        codec: "av1",
        width: 1920,
        height: 1080,
        ..H264_MP4
    });
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn av1_mp4_is_written_by_a_separate_process() {
    finished_file_is_right(Movie {
        container: "mp4",
        codec: "av1",
        ..H264_MP4
    });
}

/// Ролик готов, но без слова редактора на место не встаёт: право на файл могли отобрать за время записи.
#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn a_finished_film_waits_for_the_word_of_the_editor() {
    let folder = folder("word");
    let output = folder.join("film.mp4");
    std::fs::write(&output, "прежний ролик").unwrap();
    let mut helper = Helper::start(&task(&output, &quadrants(), H264_MP4));
    while helper.next().expect("помощник кончился раньше слова") != READY
    {
    }
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "прежний ролик");
    helper.close();
    let (messages, code) = helper.finish();
    assert_eq!(messages.last(), Some(&json!("cancelled")), "{messages:?}");
    assert_eq!(code, Some(0));
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "прежний ролик");
    assert_eq!(names(&folder), ["film.mp4"]);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn closed_channel_stops_the_export_and_keeps_the_previous_file() {
    let folder = folder("cancel");
    let output = folder.join("film.mp4");
    std::fs::write(&output, "прежний ролик").unwrap();
    let mut helper = Helper::start(&task(&output, &quadrants(), H264_MP4));
    // Сначала помощник называет свой временный файл: по нему убирают, если он упадёт.
    let mut said = std::iter::from_fn(|| helper.next());
    assert!(said.next().unwrap()["draft"].is_object());
    assert!(said.next().unwrap()["progress"].is_f64());
    assert_eq!(names(&folder).len(), 2, "пишется рядом с прежним файлом");
    helper.close();
    let (messages, code) = helper.finish();
    assert_eq!(messages.last(), Some(&json!("cancelled")), "{messages:?}");
    assert_eq!(code, Some(0));
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "прежний ролик");
    assert_eq!(names(&folder), ["film.mp4"]);
    std::fs::remove_dir_all(folder).unwrap();
}
