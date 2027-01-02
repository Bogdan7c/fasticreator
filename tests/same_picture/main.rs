//! Готовый файл показывает то же, что превью.
//!
//! Кадры и звук превью снимает чужая программа у службы без окна (`project.frame`, `project.sound`) и кладёт на диск ДО вывода.
//! Служба закрывается, и только потом другая служба выводит видео: кодирует его отдельный процесс-помощник, один на вывод.
//! Готовый файл читает программный декодер `ffmpeg`, а не код редактора.
//!
//! На настоящей карте идёт `the_finished_file_shows_what_the_preview_showed`:
//! `cargo test -p fasticreator --test same_picture -- --ignored --nocapture`. Без карты вывода нет (кодеры только у
//! видеоблока), поэтому обычный прогон проверяет саму мерку: файл-дублёр, записанный `libx264` из кадров превью, проходит,
//! а каждая порча краснеет.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod compare;
mod montage;
#[path = "../service/mod.rs"]
mod service;

use client::{
    Client,
    protocol::{JobState, Place, VariantId},
};
use compare::{Film, MOMENTS, Preview, complaints};
use montage::{Damage, FPS, FRAMES, Footage, HEIGHT, RATE, WIDTH};
use serde_json::json;
use service::*;
use std::{
    collections::BTreeMap,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn place() -> Place {
    Place::root(VariantId(1))
}

/// Кадр превью под номером `number`, три байта на точку.
fn shown_frame(client: &Client, number: u32) -> Vec<u8> {
    let input = json!({
        "at": format!("{number}/{FPS}s"),
        "within": { "width": WIDTH, "height": HEIGHT },
        // Недосчитанная стабилизация — отказ, а не молча другая картинка.
        "if_lacking": "refuse",
    });
    let picture = client.picture(input, place()).unwrap();
    assert_eq!((picture.width, picture.height), (WIDTH, HEIGHT));
    assert_eq!(picture.lease.lacking, Vec::<String>::new());
    let pixels = picture.pixels.as_chunks::<4>().0.iter();
    // Четвёртый байт — прозрачность: у кадра монтажа она всегда полная, а в файле её нет.
    pixels
        .flat_map(|[red, green, blue, _]| [*red, *green, *blue])
        .collect()
}

/// Снимает превью монтажа с порчей `damage` и кладёт снятое в папку `damage` на диск; читает уже с диска.
fn preview(machine: &Machine, footage: Footage, damage: Damage) -> Preview {
    let (project, filmed) = montage::build(machine.0.path(), footage, damage);
    let helper = machine.connector(&["--level", "edit"]);
    let service = machine.serve_on_a_card(Some(&project));
    let client = service.connect(&helper).unwrap();
    let clip = json!({ "clip": format!("clip:{}", filmed.value()) });
    let study = client.order("stabilize.study", clip).unwrap();
    let done = client.wait_for_job(study.job, |_| {}).unwrap();
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");

    let folder = machine.0.file(&format!("preview-{damage:?}"));
    std::fs::create_dir_all(&folder).unwrap();
    let around = MOMENTS.iter().flat_map(|own| [own - 1, *own, own + 1]);
    let numbers: std::collections::BTreeSet<u32> = around.collect();
    for number in &numbers {
        let frame = shown_frame(&client, *number);
        std::fs::write(folder.join(format!("{number}.rgb")), frame).unwrap();
    }
    let samples = u64::from(RATE) * u64::from(FRAMES) / u64::from(FPS);
    let input = json!({ "first_frame": 0, "frames": samples, "if_lacking": "refuse" });
    let sound = client.sound(input, place()).unwrap();
    assert_eq!((sound.rate, sound.channels), (RATE, 2));
    let bytes: Vec<u8> = sound.samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(folder.join("sound.f32"), bytes).unwrap();
    assert!(service.stop().status.success());

    let read = |name: String| std::fs::read(folder.join(name)).unwrap();
    let frames = numbers
        .iter()
        .map(|number| (*number, read(format!("{number}.rgb"))))
        .collect::<BTreeMap<_, _>>();
    let sound = floats(&read("sound.f32".to_owned()));
    Preview { frames, sound }
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    let samples = bytes.as_chunks::<4>().0.iter();
    samples.map(|sample| f32::from_le_bytes(*sample)).collect()
}

/// Читает из файла программным декодером: `arguments` говорят, что и в каком виде.
fn decoded(file: &Path, arguments: &[&str]) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(file)
        .args(arguments)
        .arg("-")
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && errors.is_empty(), "{errors}");
    output.stdout
}

fn film(file: &Path) -> Film {
    let frames = decoded(
        file,
        &[
            "-map",
            "0:v:0",
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
        ],
    );
    let size = (WIDTH * HEIGHT * 3) as usize;
    let sound = decoded(
        file,
        &["-map", "0:a:0", "-f", "f32le", "-ac", "2", "-ar", "48000"],
    );
    Film {
        frames: frames.chunks(size).map(<[u8]>::to_vec).collect(),
        sound: floats(&sound),
    }
}

/// Каждая порча обязана краснеть, и именно тем, что испорчено.
fn every_damage_is_red(machine: &Machine, footage: Footage, written: &Film) {
    for (damage, named) in [
        (Damage::NoMask, "картинка"),
        (Damage::OtherColor, "картинка"),
        (Damage::LouderStart, "звук"),
    ] {
        let found = complaints(&preview(machine, footage, damage), written);
        assert!(
            found.iter().any(|line| line.starts_with(named)),
            "порча {damage:?} не замечена: {found:?}"
        );
    }
}

/// Сдвиг на кадр и на десятую секунды — порча самого файла, превью для неё прежнее.
fn shifts_are_red(shown: &Preview, written: Film) {
    let mut late = written;
    late.frames.remove(0);
    late.sound.drain(..RATE as usize / 10 * 2);
    let found = complaints(shown, &late);
    for named in ["момент", "звук: сдвиг"] {
        assert!(
            found.iter().any(|line| line.starts_with(named)),
            "сдвиг не замечен ({named}): {found:?}"
        );
    }
}

/// Пишет файл из кадров превью без редактора. Кадры между снятыми повторяют соседний: о них не судят.
fn stand_in(shown: &Preview, folder: &Path) -> PathBuf {
    let sound = folder.join("stand-in.f32");
    let bytes: Vec<u8> = shown.sound.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(&sound, bytes).unwrap();
    let path = folder.join("stand-in.mp4");
    let size = format!("{WIDTH}x{HEIGHT}");
    let mut writer = Command::new("ffmpeg")
        .args([
            "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &size,
        ])
        .args(["-r", &FPS.to_string(), "-i", "-"])
        .args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i"])
        .arg(&sound)
        .args([
            "-vf",
            "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
        ])
        .args([
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
        ])
        // Тот же средний поток, что у вывода «High» для такого кадра: мерку проверяют на потерях того же порядка.
        .args([
            "-c:v", "libx264", "-b:v", "2073600", "-c:a", "aac", "-b:a", "256k",
        ])
        .arg(&path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = writer.stdin.take().unwrap();
    let mut last = shown.frames.values().next().unwrap();
    for number in 0..FRAMES {
        last = shown.frames.get(&number).unwrap_or(last);
        pipe.write_all(last).unwrap();
    }
    drop(pipe);
    assert!(writer.wait().unwrap().success());
    path
}

#[test]
fn the_measure_passes_a_true_copy_and_catches_every_damage() {
    let machine = Machine::new("same-measure");
    let footage = Footage::ProcessorOnly;
    let shown = preview(&machine, footage, Damage::Intact);
    let copy = stand_in(&shown, machine.0.path());
    let found = complaints(&shown, &film(&copy));
    assert!(found.is_empty(), "{found:#?}");
    every_damage_is_red(&machine, footage, &film(&copy));
    shifts_are_red(&shown, film(&copy));
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn the_finished_file_shows_what_the_preview_showed() {
    let machine = Machine::new("same-export");
    let footage = Footage::Camera;
    let shown = preview(&machine, footage, Damage::Intact);

    let folder = machine.0.file("videos");
    std::fs::create_dir(&folder).unwrap();
    let allowed = folder.to_str().unwrap();
    let trusted = machine.connector(&["--level", "edit", "--folder", allowed, "--export"]);
    let (project, _) = montage::build(machine.0.path(), footage, Damage::Intact);
    let service = machine.serve_on_a_card(Some(&project));
    let client = service.connect(&trusted).unwrap();
    let output = folder.join("film.mp4");
    // Лучшее, что предлагает вывод: без потерь он не пишет.
    let order = json!({ "path": output, "codec": "h264", "quality": "high" });
    let job = client.export(order).unwrap();
    let done = client.wait_for_job(job, |_| {}).unwrap();
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
    assert!(service.stop().status.success());

    let found = complaints(&shown, &film(&output));
    assert!(found.is_empty(), "{found:#?}");
    every_damage_is_red(&machine, footage, &film(&output));
    shifts_are_red(&shown, film(&output));
}
