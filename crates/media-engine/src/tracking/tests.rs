#![allow(clippy::unwrap_used)]
//! Трекинг на файлах с заранее известным движением: от чтения файла до готового пути.
use super::*;
use crate::{
    error::EngineError,
    test_support::{gpu, media, range, seconds},
};
use std::time::{Duration, Instant};

pub(super) const WIDTH: f64 = 640.0;
pub(super) const HEIGHT: f64 = 360.0;
pub(super) const FRAME: f64 = 1.0 / 30.0;

/// Чем сжат файл. Без потерь его декодирует процессор, и проверка идёт на любой видеокарте;
/// H.264 читается прямо из декодера видеокарты.
#[derive(Clone, Copy)]
enum Codec {
    Lossless,
    Hardware,
}

pub(super) fn moving(name: &str, object: &str, x: &str, y: &str, over: &str) -> PathBuf {
    moving_as(Codec::Lossless, name, object, x, y, over)
}

/// Узорчатый предмет едет по другому узору, который едет иначе. `object` — что сделать с
/// предметом до наложения, `x` и `y` — левый верхний угол предмета от номера кадра `n`.
fn moving_as(codec: Codec, name: &str, object: &str, x: &str, y: &str, over: &str) -> PathBuf {
    let pattern = |size: &str, seed: u32| {
        format!(
            "color=gray:s={size}:r=30:d=3,format=gray,noise=c0s=100:c0_seed={seed},gblur=sigma=1.6,\
eq=contrast=3,format=gbrp"
        )
    };
    let codec = match codec {
        Codec::Lossless => "-c:v ffv1 -g 1",
        Codec::Hardware => "-c:v libx264 -crf 10 -g 24 -bf 2",
    };
    let graph = format!(
        "{}[far];{}{object}[near];color=black:s=640x360:r=30:d=3,format=gbrp[base];\
[base][far]overlay=x=-200+n:y=-60:eval=frame:format=gbrp[back];\
[back][near]overlay=x={x}:y={y}:eval=frame:format=gbrp{over},scale=out_color_matrix=bt709,format=yuv420p",
        pattern("1000x500", 11),
        pattern("160x120", 5),
    );
    media(
        name,
        &format!(
            "-filter_complex {graph} -t 3 {codec} \
-colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv"
        ),
    )
}

pub(super) fn order(file: PathBuf, at: f64, center: [f64; 2], size: [f64; 2]) -> TrackOrder {
    TrackOrder {
        file,
        profile: None,
        at: seconds(at),
        outline: Outline {
            center: [
                (center[0] - WIDTH / 2.0) / WIDTH,
                (center[1] - HEIGHT / 2.0) / WIDTH,
            ],
            size: size.map(|side| side / WIDTH),
            rotation_degrees: 0.0,
        },
        span: range(0.0, 3.0),
        recognition: None,
    }
}

/// Очередь нейросетей одна на все проверки, как в программе.
pub(super) fn neural() -> Neural {
    static NEURAL: std::sync::LazyLock<Neural> =
        std::sync::LazyLock::new(|| Neural::start(gpu(), || {}).unwrap());
    NEURAL.clone()
}

/// Весь путь по порядку времени: номер кадра и положение.
fn path(order: &TrackOrder) -> Vec<(i32, Sighting)> {
    let mut seen = Vec::new();
    let mut last = 0.0;
    track(
        &gpu(),
        &neural(),
        order,
        &|| true,
        &mut |sighting, share| {
            assert!(share >= last, "доля работы не убывает");
            last = share;
            seen.push((
                (sighting.from.as_secs_f64() / FRAME).round() as i32,
                sighting,
            ));
        },
    )
    .unwrap();
    seen.sort_by_key(|(number, _)| *number);
    seen
}

pub(super) fn pixels(sighting: &Sighting) -> [f64; 2] {
    [
        sighting.center[0] * WIDTH + WIDTH / 2.0,
        sighting.center[1] * WIDTH + HEIGHT / 2.0,
    ]
}

#[test]
fn object_is_followed_both_ways_to_a_fraction_of_a_pixel() {
    let file = moving(
        "track-slide.mkv",
        "",
        "trunc(240+150*sin(n/20))",
        "trunc(110+60*sin(n/11))",
        "",
    );
    let place = |frame: i32| {
        // Наложение в FFmpeg считает кадры с единицы.
        let n = f64::from(frame + 1);
        [
            (240.0 + 150.0 * (n / 20.0).sin()).trunc() + 80.0,
            (110.0 + 60.0 * (n / 11.0).sin()).trunc() + 60.0,
        ]
    };
    let path = path(&order(file, 40.5 * FRAME, place(40), [160.0, 120.0]));
    let frames: Vec<i32> = path.iter().map(|(frame, _)| *frame).collect();
    assert_eq!(frames, (0..90).collect::<Vec<_>>(), "каждый кадр один раз");
    for (frame, sighting) in &path {
        let (found, known) = (pixels(sighting), place(*frame));
        let miss = (found[0] - known[0]).hypot(found[1] - known[1]);
        assert!(miss < 0.3, "кадр {frame}: промах {miss:.2}, {sighting:?}");
        assert!((sighting.scale - 1.0).abs() < 0.005, "{sighting:?}");
        assert!(sighting.rotation_degrees.abs() < 0.3, "{sighting:?}");
        assert_eq!(sighting.trust, Trust::Sure, "кадр {frame}");
    }
}

#[test]
fn growth_and_turn_are_measured() {
    // Предмет за три секунды вырастает в 1,9 раза и поворачивается на 45 градусов.
    let file = moving(
        "track-turn.mkv",
        ",format=gbrap,pad=260:260:50:70:color=black@0,rotate=a=n*0.5*PI/180:c=none:ow=260:oh=260,\
scale=w=2*trunc((260+260*n/100)/2):h=2*trunc((260+260*n/100)/2):eval=frame",
        "320-w/2",
        "180-h/2",
        "",
    );
    let path = path(&order(file, 0.0, [320.0, 180.0], [150.0, 110.0]));
    assert_eq!(path.len(), 90);
    for (frame, sighting) in &path {
        let n = f64::from(*frame);
        let grown = 2.0 * ((260.0 + 260.0 * n / 100.0) / 2.0).trunc() / 260.0;
        assert_eq!(sighting.trust, Trust::Sure, "кадр {frame}");
        assert!(
            (sighting.scale / grown - 1.0).abs() < 0.015,
            "кадр {frame}: {sighting:?}, ждали {grown}"
        );
        assert!(
            (sighting.rotation_degrees - n * 0.5).abs() < 0.8,
            "кадр {frame}: {sighting:?}"
        );
        let found = pixels(sighting);
        assert!(
            (found[0] - 320.0).hypot(found[1] - 180.0) < 1.5,
            "{sighting:?}"
        );
    }
}

#[test]
fn hidden_object_is_reported_and_found_again() {
    // Чёрный столб закрывает предмет целиком примерно на треть секунды.
    let file = moving(
        "track-hidden.mkv",
        "",
        "40+4*n",
        "120",
        ",drawbox=x=280:y=0:w=200:h=360:color=black:t=fill",
    );
    let place = |frame: i32| [f64::from(40 + 4 * frame) + 80.0, 180.0];
    let path = path(&order(file, 0.0, place(0), [160.0, 120.0]));
    let trust = |frame: i32| path[frame as usize].1.trust;
    assert_eq!(trust(20), Trust::Sure);
    // Кадры 62..68: от предмета не видно ничего.
    assert!((63..68).all(|frame| trust(frame) == Trust::Hidden));
    for (frame, sighting) in &path {
        if sighting.trust == Trust::Sure {
            let (found, known) = (pixels(sighting), place(*frame));
            let miss = (found[0] - known[0]).hypot(found[1] - known[1]);
            assert!(miss < 2.0, "кадр {frame}: уверенный промах {miss:.2}");
        }
    }
}

#[test]
fn object_turning_to_the_camera_is_not_lost() {
    // Правый край предмета приближается, а левый остаётся на месте: точки едут уже не вместе, но
    // предмет всё время на виду.
    let file = moving(
        "track-perspective.mkv",
        ",scale=320:240,perspective=x0=0:y0=0:x1=W:y1=H*0.0042*on:x2=0:y2=H:x3=W:y3=H*(1-0.0042*on)\
:sense=source:eval=frame",
        "160+trunc(n/3)",
        "60",
        "",
    );
    let path = path(&order(file, 0.0, [320.0, 180.0], [300.0, 220.0]));
    assert_eq!(path.len(), 90);
    for (frame, sighting) in &path {
        let n = f64::from(*frame);
        // Во сколько раз правый край ближе левого: туда же, к дальнему краю, сползает середина.
        let nearer = 1.0 - 2.0 * 0.0042 * n;
        let known = [160.0 + n / 3.0 + 320.0 * nearer / (1.0 + nearer), 180.0];
        let found = pixels(sighting);
        let miss = (found[0] - known[0]).hypot(found[1] - known[1]);
        assert_ne!(sighting.trust, Trust::Hidden, "кадр {frame}: {sighting:?}");
        // Дальше края расходятся вдвое, и одним размером с поворотом такое уже не описать.
        if *frame < 50 {
            assert!(miss < 35.0, "кадр {frame}: промах {miss:.1}");
        }
    }
}

#[test]
fn frames_from_the_hardware_decoder_are_followed() {
    let file = moving_as(
        Codec::Hardware,
        "track-hardware.mp4",
        "",
        "100+2*n",
        "100",
        "",
    );
    let place = |frame: i32| [f64::from(100 + 2 * (frame + 1)) + 80.0, 160.0];
    let path = path(&order(file, 30.5 * FRAME, place(30), [160.0, 120.0]));
    assert_eq!(path.len(), 90);
    for (frame, sighting) in &path {
        let (found, known) = (pixels(sighting), place(*frame));
        let miss = (found[0] - known[0]).hypot(found[1] - known[1]);
        assert!(miss < 0.4, "кадр {frame}: промах {miss:.2}, {sighting:?}");
    }
}

#[test]
fn plain_surface_gives_nothing_to_hold_on_to() {
    let file = crate::test_support::solid("406080");
    let order = order(file, 0.0, [160.0, 90.0], [100.0, 60.0]);
    let outcome = track(&gpu(), &neural(), &order, &|| true, &mut |_, _| ());
    assert_eq!(outcome, Err(EngineError::NothingToTrack));
    let missing = TrackOrder {
        file: "/нет/такого.mp4".into(),
        ..order
    };
    let outcome = track(&gpu(), &neural(), &missing, &|| true, &mut |_, _| ());
    assert!(
        matches!(outcome, Err(EngineError::SourceMissing(_))),
        "{outcome:?}"
    );
}

#[test]
fn worker_reports_on_the_way_and_can_be_stopped() {
    let file = moving("track-worker.mkv", "", "100+2*n", "100", "");
    let order = order(file, 1.0, [100.0 + 60.0 + 80.0, 160.0], [160.0, 120.0]);
    let tracker = Tracker::start(gpu(), neural(), || {}).unwrap();
    assert_eq!(tracker.progress(7), None);
    tracker.order(7, order.clone());
    tracker.order(8, order);
    let wait = |number, is_ready: &dyn Fn(&TrackingProgress) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let progress = tracker.progress(number).unwrap();
            if is_ready(&progress) {
                return progress;
            }
            let failed = matches!(progress.outcome, Some(Err(_)));
            assert!(!failed, "{:?}", progress.outcome);
            assert!(Instant::now() < deadline, "{:?}", progress.share);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let partial = wait(7, &|progress| progress.sightings.len() > 5);
    assert!(partial.share < 1.0);
    // Первый заказ больше не нужен: второй начинается, не дожидаясь его конца.
    tracker.forget(7);
    let done = wait(8, &|progress| progress.outcome.is_some());
    assert_eq!(tracker.progress(7), None);
    assert_eq!(done.outcome, Some(Ok(())));
    assert_eq!(done.sightings.len(), 90);
    let in_order = done
        .sightings
        .windows(2)
        .all(|pair| pair[0].from < pair[1].from);
    assert!(in_order, "кадры до и после рамки сложены по времени");
}
