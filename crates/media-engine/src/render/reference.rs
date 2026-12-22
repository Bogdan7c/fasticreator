//! Сверка рендера с сохранённым образцом: нужна, когда меняется путь кадра, а не сама картинка.
//!
//! `FASTICUT_REFERENCE=папка cargo test -p media-engine reference -- --ignored --nocapture`
//! в первый раз записывает кадры, затем сравнивает с ними каждый пиксель.
use super::*;
use crate::{test_support::*, timeline::*};
use std::path::PathBuf;

/// Округления половинной точности могут сдвинуть цвет на одну ступень из 255.
const ROUNDING: u8 = 1;

fn detailed(size: &str) -> PathBuf {
    media(
        "detailed.mp4",
        &format!(
            "-f lavfi -i testsrc2=s={size}:r=60:d=5,format=yuv420p -c:v libx264 -crf 12 -g 60 \
-colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv"
        ),
    )
}

fn footage(id: u64, start: f64) -> VisualClip {
    let content = VisualContent::Media(segment(detailed("1280x720"), start));
    clip(id, content, VisualStyle::default())
}

fn color(red: u8, green: u8, blue: u8) -> Rgba {
    Rgba {
        red,
        green,
        blue,
        alpha: 255,
    }
}

fn lut() -> PathBuf {
    let path = std::env::temp_dir().join(format!("fasticut-reference-{}.cube", std::process::id()));
    let mut text = String::from("LUT_3D_SIZE 9\n");
    let axis = |index: usize| index as f64 / 8.0;
    for index in 0..729 {
        let (red, green, blue) = (axis(index % 9), axis(index / 9 % 9), axis(index / 81));
        text += &format!("{} {} {}\n", red.powf(0.8), green * 0.9, 1.0 - blue * 0.7);
    }
    std::fs::write(&path, text).unwrap();
    path
}

fn effects(table: PathBuf) -> Vec<(&'static str, VideoEffect)> {
    let adjust = ColorAdjust {
        contrast: 0.3,
        highlights: -0.4,
        shadows: 0.5,
        temperature: 0.4,
        tint: -0.3,
    };
    let key = VideoEffect::ChromaKey {
        color: color(0, 255, 0),
        similarity: 0.25,
        softness: 0.2,
    };
    vec![
        ("color", VideoEffect::ColorAdjust(adjust)),
        ("tint", VideoEffect::Tint { strength: 0.7 }),
        ("mono", VideoEffect::Monochrome),
        ("vignette", VideoEffect::Vignette { strength: 0.8 }),
        ("blur", VideoEffect::GaussianBlur { radius: 12.0 }),
        ("sharpen", VideoEffect::Sharpen { amount: 1.2 }),
        ("denoise", VideoEffect::Denoise { strength: 0.6 }),
        ("key", key),
        ("lut", VideoEffect::Lut { path: table }),
        ("flip-x", VideoEffect::FlipHorizontal),
        ("flip-y", VideoEffect::FlipVertical),
    ]
}

const TRANSITIONS: [TransitionKind; 11] = [
    TransitionKind::CrossDissolve,
    TransitionKind::FadeThroughBlack,
    TransitionKind::FadeThroughWhite,
    TransitionKind::WipeLeft,
    TransitionKind::WipeRight,
    TransitionKind::SlideLeft,
    TransitionKind::SlideRight,
    TransitionKind::PushUp,
    TransitionKind::CircleOpen,
    TransitionKind::ZoomIn,
    TransitionKind::Blur,
];

fn scenes(table: PathBuf) -> Vec<(String, Timeline, f64)> {
    let mut scenes = Vec::new();
    let mut add = |name: String, tracks: Vec<Vec<VisualClip>>, at: f64| {
        scenes.push((name, timeline(tracks), at));
    };
    add("plain".into(), vec![vec![footage(1, 0.0)]], 0.5);
    let all = effects(table);
    for (name, effect) in &all {
        let mut changed = footage(1, 0.0);
        changed.effects = vec![effect.clone()].into();
        add(format!("effect-{name}"), vec![vec![changed]], 0.5);
        // Тот же эффект слоем вполсилы: ещё и смешивание холстов.
        let half = VisualStyle {
            opacity: 0.5,
            ..VisualStyle::default()
        };
        let mut layer = clip(2, VisualContent::Adjustment, half);
        layer.effects = vec![effect.clone()].into();
        add(
            format!("layer-{name}"),
            vec![vec![footage(1, 0.0)], vec![layer]],
            0.5,
        );
    }
    let mut stacked = footage(1, 0.0);
    stacked.effects = Effects::Constant(all.iter().map(|(_, effect)| effect.clone()).collect());
    add("effects-all".into(), vec![vec![stacked]], 0.5);
    let placed = VisualStyle {
        scale_x: 0.6,
        scale_y: 0.4,
        offset_x: 70.0,
        offset_y: -30.0,
        rotation_degrees: 23.0,
        opacity: 0.7,
        exposure_stops: 0.6,
        saturation: 1.4,
        crop: Crop {
            left: 0.1,
            top: 0.2,
            ..Crop::default()
        },
    };
    let mut above = footage(2, 1.0);
    above.style = std::sync::Arc::new(FixedStyle(placed, 1.0));
    let title = VisualContent::Text(TextContent {
        text: "Титр поверх видео".into(),
        font_size: 44.0,
        color: color(255, 200, 40),
        alignment: TextAlignment::Center,
        placement: TextPlacement::Middle,
    });
    let title = clip(3, title, VisualStyle::default());
    add(
        "placed".into(),
        vec![vec![footage(1, 0.0)], vec![above], vec![title]],
        0.5,
    );
    for kind in TRANSITIONS {
        for at in [0.7, 1.2] {
            let (mut first, mut second) = (footage(1, 0.0), footage(2, 2.0));
            first.range = range(0.0, 1.0);
            second.range = range(1.0, 2.0);
            let mut timeline = timeline(vec![vec![first, second]]);
            timeline.visual_tracks[0].transitions = vec![Transition {
                outgoing: 1,
                incoming: 2,
                range: range(0.5, 1.5),
                kind,
            }];
            scenes.push((format!("transition-{kind:?}-{at}"), timeline, at));
        }
    }
    scenes
}

#[test]
#[ignore = "сверка с сохранённым образцом"]
fn reference_frames_match() {
    let folder = PathBuf::from(std::env::var_os("FASTICUT_REFERENCE").expect("нужна папка"));
    std::fs::create_dir_all(&folder).unwrap();
    let table = lut();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut differences = Vec::new();
    let (mut written, mut compared) = (0, 0);
    for (name, timeline, at) in scenes(table.clone()) {
        let frame = renderer.render(&timeline, seconds(at), CANVAS).unwrap();
        assert_eq!(frame.issues, vec![], "{name}");
        let pixels = read_pixels(&frame).tight();
        let path = folder.join(format!("{name}.rgba"));
        let Ok(expected) = std::fs::read(&path) else {
            std::fs::write(&path, pixels).unwrap();
            written += 1;
            continue;
        };
        compared += 1;
        assert_eq!(expected.len(), pixels.len(), "{name}");
        let gaps = || expected.iter().zip(&pixels).map(|(a, b)| a.abs_diff(*b));
        let largest = gaps().max().unwrap_or(0);
        if largest > ROUNDING {
            let count = gaps().filter(|gap| *gap > ROUNDING).count();
            differences.push(format!("{name}: до {largest}, байтов {count}"));
        }
    }
    std::fs::remove_file(table).unwrap();
    println!("записано {written}, сверено {compared}");
    assert!(differences.is_empty(), "{differences:#?}");
}

/// Скорость сборки кадра. Печатает среднее время и худший кадр.
#[test]
#[ignore = "замер скорости"]
fn reference_speed() {
    let layer = |id, size: &str, start, opacity, effects: Vec<VideoEffect>| {
        let content = VisualContent::Media(segment(detailed(size), start));
        let style = VisualStyle {
            opacity,
            ..VisualStyle::default()
        };
        let mut clip = clip(id, content, style);
        clip.range = range(0.0, 4.0);
        clip.effects = effects.into();
        clip
    };
    let adjust = ColorAdjust {
        contrast: 0.2,
        ..ColorAdjust::default()
    };
    let grade = [
        VideoEffect::ColorAdjust(adjust),
        VideoEffect::Tint { strength: 0.3 },
        VideoEffect::Vignette { strength: 0.5 },
    ];
    let colour = |count: usize| grade.iter().cycle().take(count).cloned().collect();
    let soft = vec![VideoEffect::GaussianBlur { radius: 8.0 }];
    const HD: &str = "1920x1080";
    const UHD: &str = "3840x2160";
    let single = |effects| vec![vec![layer(1, UHD, 0.0, 1.0, effects)]];
    for (name, size, tracks) in [
        ("один слой", HD, vec![vec![layer(1, HD, 0.0, 1.0, vec![])]]),
        (
            "два слоя с эффектами",
            HD,
            vec![
                vec![layer(1, HD, 0.0, 1.0, colour(3))],
                vec![layer(2, HD, 0.5, 0.6, soft)],
            ],
        ),
        ("4K без эффектов", UHD, single(colour(0))),
        ("4K, 1 эффект цвета", UHD, single(colour(1))),
        ("4K, 3 эффекта цвета", UHD, single(colour(3))),
        ("4K, 6 эффектов цвета", UHD, single(colour(6))),
    ] {
        let (width, height) = if size == HD {
            (1920, 1080)
        } else {
            (3840, 2160)
        };
        let mut timeline = timeline(tracks);
        timeline.canvas = PixelSize { width, height };
        let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
        let mut times = Vec::new();
        for index in 0..200u32 {
            let started = std::time::Instant::now();
            let at = seconds(f64::from(index) / 60.0);
            let frame = renderer.render(&timeline, at, timeline.canvas).unwrap();
            assert_eq!(frame.issues, vec![]);
            finish_gpu_work();
            // Первые кадры открывают файлы и собирают шейдеры.
            if index >= 20 {
                times.push(started.elapsed().as_secs_f64() * 1000.0);
            }
        }
        times.sort_by(f64::total_cmp);
        let average = times.iter().sum::<f64>() / times.len() as f64;
        println!(
            "{name}: в среднем {average:.2} мс, 99% кадров быстрее {:.2} мс",
            times[times.len() * 99 / 100]
        );
    }
}
