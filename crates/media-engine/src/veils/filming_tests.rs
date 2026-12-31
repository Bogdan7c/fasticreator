#![allow(clippy::unwrap_used)]
//! Клип перенимает смаз, мягкость и свет ролика. Ролик снят «камерой», у которой выдержка, резкость и
//! свет известны точно.
use super::{
    tests::{Folder, make},
    *,
};
use crate::{
    render::{FrameRenderer, RenderPace},
    test_support::*,
    time::MediaTime,
    timeline::*,
};
use std::{path::PathBuf, sync::Arc};

const WIDTH: f64 = 640.0;
const FRAMES: i32 = 120;
/// Кадр сложен из шести восьмых своего времени.
const SHUTTER: f64 = 0.75;
/// Размытие объектива в пикселях.
const SOFTNESS: f64 = 1.0;
const SIZE: [f64; 2] = [300.0, 200.0];

/// Сдвиг камеры в пикселях к моменту `time` в секундах.
fn swing(time: f64) -> f64 {
    60.0 * (3.0 * time).sin()
}

/// Середина выдержки кадра: складываются шесть отсчётов, последний из них стоит на его начале.
fn middle(frame: i32) -> f64 {
    (f64::from(frame) * 8.0 - 2.5) / 240.0
}

/// Когда виден кадр. В файле время округлено до миллисекунд, поэтому берём чуть позже.
fn moment(frame: i32) -> MediaTime {
    seconds(f64::from(frame) / 30.0 + 0.002)
}

/// Во сколько раз кадр темнее полного света.
fn light(frame: i32) -> f64 {
    0.75 + 0.25 * (f64::from(frame) * 0.08).cos()
}

fn filmed() -> PathBuf {
    let graph = format!(
        "color=gray:s=112x45:r=240:d=4,format=gray,noise=c0s=100:c0_seed=5,eq=contrast=3,\
scale=896:360:flags=neighbor,format=gbrp,gblur=sigma={SOFTNESS}:steps=4,\
crop=640:360:x=120+60*sin(3*n/240):y=0,tmix=frames=6,framestep=8,\
geq=r=r(X\\,Y)*(0.75+0.25*cos(N*0.08)):g=g(X\\,Y)*(0.75+0.25*cos(N*0.08)):b=b(X\\,Y)*(0.75+0.25*cos(N*0.08)),\
scale=out_color_matrix=bt709,format=yuv444p"
    );
    media(
        "filmed.mkv",
        &format!(
            "-filter_complex {graph} -frames:v {FRAMES} -c:v ffv1 -g 1 \
-colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv"
        ),
    )
}

/// Поверхность в пикселях от середины кадра.
fn surface(frame: i32) -> Quad {
    Quad::upright([-swing(middle(frame)), 0.0], SIZE)
}

fn veil(folder: &Folder) -> Arc<Veil> {
    let frames = (0..FRAMES).map(|frame| VeilFrame {
        from: moment(frame),
        surface: surface(frame).map(|side| side.map(|it| it / WIDTH)),
        is_sure: true,
    });
    Arc::new(Veil {
        source: filmed(),
        profile: None,
        frames: frames.collect(),
        shelf: folder.shelf(),
    })
}

#[test]
fn the_shutter_the_focus_and_the_light_are_read_from_the_picture() {
    let folder = Folder::new("filming");
    let veil = veil(&folder);
    make(&veil).unwrap();
    let open = OpenVeil::open(&veil).unwrap().unwrap();
    println!("затвор {:.2}", open.shutter);
    assert!((open.shutter - SHUTTER).abs() < 0.12, "{}", open.shutter);
    let gain = |frame: i32| {
        let gains = open.gains(open.frame_at(moment(frame)).unwrap()).unwrap();
        gains.iter().map(|cell| cell[1]).sum::<f32>() / gains.len() as f32
    };
    for frame in (5..FRAMES - 5).step_by(11) {
        let softness = open.softness(open.frame_at(moment(frame)).unwrap()) * WIDTH;
        let share = f64::from(gain(frame) / gain(0));
        let known = light(frame) / light(0);
        println!("{frame}: мягкость {softness:.2}, свет {share:.2} при {known:.2}");
        assert!(
            (softness - SOFTNESS).abs() < 0.4,
            "кадр {frame}: {softness}"
        );
        assert!(
            (share - known).abs() < 0.08,
            "кадр {frame}: {share} {known}"
        );
    }
}

/// Белая наклейка на поверхности.
fn sticker(veil: &Arc<Veil>, frame: i32, settles: bool) -> Timeline {
    let white = media(
        "veil-white.mkv",
        "-f lavfi -i color=white:s=640x360:r=30:d=1 -c:v ffv1",
    );
    let on_frame = surface(frame);
    let whole = Quad::upright([0.0, 0.0], [WIDTH, 360.0]);
    let style = VisualStyle {
        laid: Projection::between(&whole, &on_frame).unwrap(),
        veil: Some(VeilSight {
            moment: moment(frame),
            on_frame,
            hides: false,
            settles,
        }),
        ..VisualStyle::default()
    };
    let content = MediaSegment::new(Material::File(white), MediaTime::ZERO);
    let mut top = clip(1, VisualContent::Media(content), style);
    top.veil = Some(veil.clone());
    timeline(vec![vec![top]])
}

/// Сколько пикселей занимает переход от наклейки к пустоте: вдоль движения и поперёк.
fn edges(picture: &Pixels, frame: i32) -> [usize; 2] {
    let center = [WIDTH / 2.0 - swing(middle(frame)), 180.0];
    let brightest = f64::from(picture.at(center[0] / WIDTH, 0.5)[1]);
    let is_between = |at: [f64; 2]| {
        let light = f64::from(picture.at(at[0] / WIDTH, at[1] / 360.0)[1]);
        (0.04..0.96).contains(&(light / brightest))
    };
    let across = (-20..20)
        .filter(|step| is_between([center[0] + SIZE[0] / 2.0 + f64::from(*step) + 0.5, 180.0]));
    let down = (-20..20)
        .filter(|step| is_between([center[0], 180.0 + SIZE[1] / 2.0 + f64::from(*step) + 0.5]));
    [across.count(), down.count()]
}

#[test]
fn a_clip_on_the_surface_looks_filmed_with_it() {
    let folder = Folder::new("settled");
    let veil = veil(&folder);
    make(&veil).unwrap();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut shown = |frame, settles| {
        let picture = renderer
            .render(&sticker(&veil, frame, settles), MediaTime::ZERO, CANVAS)
            .unwrap();
        assert!(picture.issues.is_empty(), "{:?}", picture.issues);
        read_pixels(&picture)
    };
    // В начале камера летит быстрее всего, на шестнадцатом кадре разворачивается.
    let (fast, still) = (32, 16);
    let sharp = edges(&shown(fast, false), fast);
    let moving = edges(&shown(fast, true), fast);
    let resting = edges(&shown(still, true), still);
    println!("резкая {sharp:?}, на ходу {moving:?}, стоя {resting:?}");
    assert!(sharp[0] <= 2 && sharp[1] <= 2, "{sharp:?}");
    assert!(
        moving[0] >= moving[1] + 2,
        "смаз только вдоль движения: {moving:?}"
    );
    assert!((2..=6).contains(&resting[0]), "{resting:?}");
    assert!(resting[0].abs_diff(resting[1]) <= 1, "{resting:?}");
    // Белое темнеет ровно во столько раз, во сколько и всё вокруг.
    let bright =
        |picture: &Pixels, frame| f64::from(picture.at(0.5 - swing(middle(frame)) / WIDTH, 0.5)[1]);
    let dark = 39;
    let share = bright(&shown(dark, true), dark) / bright(&shown(20, true), 20);
    let known = light(dark) / light(20);
    assert!((share - known).abs() < 0.08, "{share} {known}");
    assert!(
        bright(&shown(dark, false), dark) > 250.0,
        "без просьбы свет не меняется"
    );
}
