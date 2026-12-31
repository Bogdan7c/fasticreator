//! Служба без окна считает кадры, звук и видео — настоящим отдельным процессом, для чужой программы за локальным каналом.
//!
//! Проверка с кодером видеокарты запускается одна, своим процессом:
//! `cargo test -p fasticreator --test serve_engine -- --ignored`.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client, Error, Picture,
    protocol::{JobState, Place, VariantId},
};
use document::{
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::Project,
        settings::FrameSize,
        time::Time,
    },
    project_file::{AtomicProjectWriter, save_document},
    test_support::DirectEdits as _,
};
use serde_json::json;
use service::*;

fn main_montage() -> Place {
    Place::root(VariantId(1))
}

fn frame(client: &Client) -> Picture {
    let size = json!({ "width": 320, "height": 180 });
    let input = json!({ "at": "1s", "within": size });
    client.picture(input, main_montage()).unwrap()
}

/// Точка посередине картинки.
fn middle(picture: &Picture) -> [u8; 4] {
    let at = (picture.height / 2 * picture.width + picture.width / 2) as usize * 4;
    picture.pixels[at..at + 4].try_into().unwrap()
}

/// Прячет прямоугольник так, как это сделала бы любая программа: находит его в проекте и правит.
fn hide_the_shape(client: &Client) {
    let revision = client.situation().unwrap().revision;
    let shapes = json!({ "kind": "shape" });
    let page = client.pages("clip.list", shapes, main_montage()).next();
    let shape = page.unwrap().unwrap().items[0]["clip"].clone();
    let edit = client.edit(main_montage(), revision).command(
        "clip.set_look",
        json!({ "clip": shape, "look": { "opacity": 0.0 } }),
    );
    edit.send().unwrap();
}

#[test]
fn a_program_sees_and_hears_the_project_without_a_window() {
    let machine = Machine::new("serve-engine");
    let film = machine.film_with_a_tone();
    let helper = machine.connector(&["--level", "edit", "--diagnostics"]);
    let service = machine.serve_on_a_card(Some(&film));
    let client = service.connect(&helper).unwrap();

    let shown = frame(&client);
    assert_eq!((shown.width, shown.height), (320, 180));
    assert_eq!(shown.lease.lacking, Vec::<String>::new());
    // Номера аренд и работ каждый запуск считает со своего случайного числа, а не с единицы.
    assert!(
        shown.lease.id.0 > u64::from(u32::MAX),
        "{:?}",
        shown.lease.id
    );
    assert!(middle(&shown)[0] > 250, "{:?}", middle(&shown));
    hide_the_shape(&client);
    let bare = frame(&client);
    assert!(middle(&bare)[0] < 5, "{:?}", middle(&bare));
    assert!(bare.lease.revision > shown.lease.revision);
    assert_ne!(bare.lease.inputs, shown.lease.inputs);

    let input = json!({ "first_frame": 24_000, "frames": 4_800 });
    let sound = client.sound(input, main_montage()).unwrap();
    assert_eq!((sound.first_frame, sound.rate), (24_000, 48_000));
    assert_eq!(sound.samples.len(), 4_800 * usize::from(sound.channels));
    let loudest = sound
        .samples
        .iter()
        .fold(0.0_f32, |most, own| most.max(own.abs()));
    assert!((0.05..=1.0).contains(&loudest), "{loudest}");

    // Чёрный ящик службы отвечает тому, кому его открыли ключом запуска.
    let status = client
        .pages("diagnostics.status", json!({}), main_montage())
        .next();
    assert!(status.unwrap().unwrap().items.is_object());
    let journal = json!({ "seconds": 60 });
    let page = client
        .pages("diagnostics.journal", journal, main_montage())
        .next();
    let items = page.unwrap().unwrap().items;
    assert!(items.to_string().contains("clients.joined"), "{items}");
    assert!(service.stop().status.success());
}

/// Вывод видео ничего не пишет, пока его не разрешил владелец, и чужих папок не трогает и с разрешением.
#[test]
fn a_video_needs_a_permission_and_a_folder() {
    let machine = Machine::new("serve-refusals");
    let film = machine.film_with_a_tone();
    let folder = machine.0.file("videos");
    std::fs::create_dir(&folder).unwrap();
    let allowed = folder.to_str().unwrap();
    let modest = machine.connector(&["--level", "edit", "--folder", allowed]);
    let trusted = machine.connector(&["--level", "edit", "--folder", allowed, "--export"]);
    let service = machine.serve_on_a_card(Some(&film));
    let own = json!({ "path": folder.join("film.mp4") });
    let modest = service.connect(&modest).unwrap();
    // Спросить не у кого: окна нет.
    assert!(matches!(modest.export(own), Err(Error::Refused(_))));
    let trusted = service.connect(&trusted).unwrap();
    let outside = json!({ "path": machine.0.file("film.mp4") });
    let refused = trusted.export(outside).unwrap_err();
    assert_eq!(refused.reason(), Some("right.outside_folders"), "{refused}");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    assert!(service.stop().status.success());
}

/// Видео от начала до конца: заказала чужая программа, написал отдельный процесс, прочитал посторонний `ffprobe`.
#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn a_program_exports_a_video_without_a_window() {
    let machine = Machine::new("serve-export");
    let film = machine.film_with_a_tone();
    let folder = machine.0.file("videos");
    std::fs::create_dir(&folder).unwrap();
    let allowed = folder.to_str().unwrap();
    let trusted = machine.connector(&["--level", "edit", "--folder", allowed, "--export"]);
    let service = machine.serve_on_a_card(Some(&film));
    let client = service.connect(&trusted).unwrap();
    let output = folder.join("film.mp4");
    let job = client.export(json!({ "path": output })).unwrap();
    let mut steps = 0;
    let done = client.wait_for_job(job, |_| steps += 1).unwrap();
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
    assert!(steps > 1, "хода не было видно");
    let probe = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(&output)
        .output()
        .unwrap();
    let length: f64 = String::from_utf8(probe.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!((length - 2.0).abs() < 0.1, "{length}");
    assert!(service.stop().status.success());
}

/// Узорчатый предмет едет вправо по два пикселя за кадр, а фон под ним — по одному. Три секунды, 640 на 360.
fn street() -> std::path::PathBuf {
    let pattern = |size: &str, seed: u32| {
        format!(
            "color=gray:s={size}:r=30:d=3,format=gray,noise=c0s=100:c0_seed={seed},gblur=sigma=1.6,eq=contrast=3,format=gbrp"
        )
    };
    let graph = format!(
        "{}[far];{}[near];color=black:s=640x360:r=30:d=3,format=gbrp[base];\
         [base][far]overlay=x=-200+n:y=-60:eval=frame:format=gbrp[back];\
         [back][near]overlay=x=100+2*n:y=100:eval=frame:format=gbrp,\
         scale=out_color_matrix=bt709,format=yuv420p",
        pattern("1000x500", 11),
        pattern("160x120", 5),
    );
    media_engine::test_support::media(
        "serve-street.mkv",
        &format!(
            "-filter_complex {graph} -t 3 -c:v ffv1 -g 1 \
             -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv"
        ),
    )
}

/// Окна нет, видео настоящее, и ищет настоящий трекер: программа назвала рамку на кадре файла и получила путь, который совпал с движением. Снимает это одна отмена.
#[test]
fn a_moving_object_is_found_without_a_window() {
    let machine = Machine::new("serve-street");
    let mut project = Project::new(Default::default());
    let length = Time::try_from_secs_f64(3.0).unwrap();
    let spec = MediaSourceSpec::new("street", MediaStreams::only(MediaKind::Video), length);
    let spec = spec.with_video_frame_size(FrameSize::new(640, 360).unwrap());
    let video = project
        .add_source(spec.with_path(street().to_str().unwrap()))
        .unwrap();
    let film = machine.0.file("street.fcreator");
    save_document(&project, &film, &AtomicProjectWriter::new()).unwrap();
    let helper = machine.connector(&["--level", "edit"]);
    let service = machine.serve_on_a_card(Some(&film));
    let client = service.connect(&helper).unwrap();

    // На тридцатом кадре середина предмета — 240 на 160 пикселей. Место считают от середины картинки, в долях её ширины.
    let ordered = client.order(
        "tracking.object.search",
        json!({
            "source": format!("media:{}", video.value()),
            "drawn_at": "1s",
            "outline": {
                "center": { "x": -0.125, "y": -0.03125 },
                "size": { "x": 0.25, "y": 0.1875 },
                "rotation": 0.0,
            },
            "network": { "model": "edgetam", "looks": "never" },
        }),
    );
    let job = client.wait_for_job(ordered.unwrap().job, |_| ()).unwrap();
    let JobState::Done { result } = &job.state else {
        panic!("предмета нет: {job:?}");
    };
    let object = result.as_ref().unwrap()["object"].clone();
    let pages = client.pages(
        "tracked_object.path",
        json!({ "object": object }),
        main_montage(),
    );
    let pages = pages.map(|page| page.unwrap().items.as_array().unwrap().clone());
    let points: Vec<_> = pages.flatten().collect();
    assert_eq!(points.len(), 90, "по точке на кадр, до рамки и после неё");
    for (frame, point) in points.iter().enumerate() {
        let x = point["pose"]["place"]["x"].as_f64().unwrap();
        let expected = (180.0 + 2.0 * frame as f64 - 320.0) / 640.0;
        assert!((x - expected).abs() < 0.005, "кадр {frame}: {x} {expected}");
        assert_eq!(point["trust"], "sure", "кадр {frame}");
    }
    let revision = client.situation().unwrap().revision;
    client.undo(VariantId(1), revision).unwrap();
    let mut left = client.pages("tracked_object.list", json!({}), main_montage());
    assert_eq!(left.next().unwrap().unwrap().items, json!([]));
}
