//! Сверка рендера с сохранённым образцом: нужна, когда меняется путь кадра, а не сама картинка.
//!
//! `FASTICREATOR_REFERENCE=папка cargo test -p media-engine reference -- --ignored --nocapture`
//! в первый раз записывает кадры, затем сравнивает с ними каждый пиксель.
use super::*;
use crate::{test_support::*, timeline::*};
use ::color::{Lut, LutInput};
use std::{path::PathBuf, sync::Arc};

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

fn lut() -> Arc<Lut> {
    let mut text = String::from("LUT_3D_SIZE 9\n");
    let axis = |index: usize| index as f64 / 8.0;
    for index in 0..729 {
        let (red, green, blue) = (axis(index % 9), axis(index / 9 % 9), axis(index / 81));
        text += &format!("{} {} {}\n", red.powf(0.8), green * 0.9, 1.0 - blue * 0.7);
    }
    Arc::new(Lut::from_cube_file("reference".into(), &text).unwrap())
}

fn effects(table: Arc<Lut>) -> Vec<(&'static str, VideoEffect)> {
    let adjust = effect(
        "correction",
        &[("contrast", 30.0), ("temperature", 40.0), ("tint", -30.0)],
    );
    let key = effect(
        "chroma_key",
        &[("hue", 120.0), ("similarity", 25.0), ("softness", 20.0)],
    );
    vec![
        ("color", adjust),
        ("tint", effect("tint", &[("strength", 70.0)])),
        ("mono", effect("monochrome", &[])),
        ("vignette", effect("vignette", &[("strength", 80.0)])),
        ("blur", effect("gaussian_blur", &[("radius", 12.0)])),
        ("sharpen", effect("sharpen", &[("strength", 120.0)])),
        ("denoise", effect("denoise", &[("strength", 60.0)])),
        ("key", key),
        (
            "lut",
            VideoEffect::Lut {
                table,
                input: LutInput::Screen,
                strength: 1.0,
            },
        ),
        ("flip-x", effect("flip_horizontal", &[])),
        ("flip-y", effect("flip_vertical", &[])),
    ]
}

/// Имя образца, переход каталога и ручки, с которыми он выглядит как прежний.
type NamedTransition = (&'static str, &'static str, &'static [(&'static str, f32)]);

/// Имя образца, переход и его ручки. Образцы сняты ещё со старого шейдера перехода.
const TRANSITIONS: [NamedTransition; 8] = [
    ("CrossDissolve", "cross_dissolve", &[]),
    ("FadeThroughBlack", "fade_black", &[]),
    ("FadeThroughWhite", "fade_white", &[]),
    ("WipeLeft", "wipe", &[]),
    ("WipeRight", "wipe", &[("angle", 180.0)]),
    ("SlideLeft", "slide", &[]),
    ("ZoomIn", "zoom_in", &[]),
    // Двадцатая часть ширины кадра.
    ("Blur", "blur", &[("radius", CANVAS.width as f32 * 0.05)]),
];

fn scenes(table: Arc<Lut>) -> Vec<(String, Timeline, f64)> {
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
    stacked.effects = all
        .iter()
        .map(|(_, effect)| effect.clone())
        .collect::<Vec<_>>()
        .into();
    add("effects-all".into(), vec![vec![stacked]], 0.5);
    let placed = VisualStyle {
        scale_x: 0.6,
        scale_y: 0.4,
        offset_x: 70.0,
        offset_y: -30.0,
        rotation_degrees: 23.0,
        opacity: 0.7,
        crop: Crop {
            left: 0.1,
            top: 0.2,
            ..Crop::default()
        },
        ..VisualStyle::default()
    };
    let mut above = footage(2, 1.0);
    above.style = std::sync::Arc::new(FixedStyle(placed, 1.0));
    let bright = effect("correction", &[("exposure", 0.6), ("saturation", 40.0)]);
    above.effects = vec![bright].into();
    let title = VisualContent::Text(Box::new(TextContent {
        text: "Титр поверх видео".into(),
        font: TextFont::default(),
        parts: Vec::new(),
        motion: None,
        word_starts: Vec::new(),
        digits: Digits::AsDrawn,
        counting: None,
        look: TextLooks::Constant(TextLook::plain(44.0, color(255, 200, 40))),
        alignment: TextAlignment::Center,
        placement: TextPlacement::MIDDLE,
    }));
    let title = clip(3, title, VisualStyle::default());
    add(
        "placed".into(),
        vec![vec![footage(1, 0.0)], vec![above], vec![title]],
        0.5,
    );
    for (scene, name, knobs) in TRANSITIONS {
        for at in [0.7, 1.2] {
            let (mut first, mut second) = (footage(1, 0.0), footage(2, 2.0));
            first.range = range(0.0, 1.0);
            second.range = range(1.0, 2.0);
            let mut timeline = timeline(vec![vec![first, second]]);
            timeline.visual_tracks[0].transitions = vec![transition(name, knobs, range(0.5, 1.5))];
            scenes.push((format!("transition-{scene}-{at}"), timeline, at));
        }
    }
    scenes
}

#[test]
#[ignore = "сверка с сохранённым образцом"]
fn reference_frames_match() {
    let folder = PathBuf::from(std::env::var_os("FASTICREATOR_REFERENCE").expect("нужна папка"));
    std::fs::create_dir_all(&folder).unwrap();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut differences = Vec::new();
    let (mut written, mut compared) = (0, 0);
    for (name, timeline, at) in scenes(lut()) {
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
    println!("записано {written}, сверено {compared}");
    assert!(differences.is_empty(), "{differences:#?}");
}

fn mask(shape: MaskShape) -> Mask {
    Mask {
        shape,
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [0.0; 2],
        rotation_degrees: 0.0,
        feather: 40.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }
}

fn circle(inverted: bool) -> Mask {
    Mask {
        inverted,
        ..mask(MaskShape::Ellipse {
            size: [1600.0, 1600.0],
        })
    }
}

/// Самый тяжёлый контур: шейдер занят всеми отрезками, какие в него помещаются.
fn contour(shift: f64) -> Mask {
    let points = (0..32).map(|index| {
        let (sin, cos) = (f64::from(index) / 32.0 * std::f64::consts::TAU).sin_cos();
        let radius = if index % 2 == 0 { 900.0 } else { 600.0 };
        ContourPoint {
            position: [cos * radius, sin * radius],
            handle_in: [sin * 60.0, -cos * 60.0],
            handle_out: [-sin * 60.0, cos * 60.0],
        }
    });
    Mask {
        center: [shift, 0.0],
        ..mask(MaskShape::Contour(points.collect()))
    }
}

/// Маска, которая каждый кадр стоит на новом месте.
#[derive(Debug)]
struct Moving(fn(f64) -> Mask);

impl EffectSource<Mask> for Moving {
    fn effects_at(&self, at: Moment<'_>) -> Vec<Mask> {
        let shift = at.at.as_secs_f64() * 100.0;
        vec![Mask {
            center: [shift, 0.0],
            ..(self.0)(shift)
        }]
    }
}

/// Тяжёлый титр: две строки с тенью, свечением и обводкой. Движущийся меняет вид каждый кадр:
/// все буквы разом крутятся, а размер растёт, поэтому готовой картинки у него не бывает.
fn rich_title(moves: bool) -> VisualClip {
    #[derive(Debug)]
    struct Spin;
    impl TextMotionSource for Spin {
        fn poses_at(&self, at: Moment<'_>, count: &TextCount) -> Vec<UnitPoses> {
            let pose = TextPose {
                offset: [0.0, 0.0],
                scale: 1.0,
                stretch: 1.0,
                about: None,
                rotation_degrees: at.at.as_secs_f64() * 90.0,
                blur: 0.0,
                opacity: 1.0,
            };
            vec![UnitPoses {
                unit: TextUnit::Letter,
                poses: vec![pose; count.of(TextUnit::Letter)],
            }]
        }

        fn most_blur(&self, _: crate::timeline::Moment<'_>) -> f64 {
            0.0
        }
    }
    #[derive(Debug)]
    struct Growth;
    impl TextLookSource for Growth {
        fn look_at(&self, at: Moment<'_>) -> TextLook {
            rich_look(180.0 + at.at.as_secs_f64() * 10.0)
        }
    }
    fn rich_look(size: f64) -> TextLook {
        let ink = color(255, 122, 26);
        TextLook {
            outline: Some(TextOutline {
                color: ink,
                width: 6.0,
            }),
            glow: Some(TextGlow {
                color: ink,
                radius: 40.0,
            }),
            shadow: Some(TextShadow {
                color: color(0, 0, 0),
                offset: [8.0, 8.0],
                blur: 20.0,
            }),
            ..TextLook::plain(size, color(255, 255, 255))
        }
    }
    let content = TextContent {
        text: "Большой яркий титр\nв две длинные строки".into(),
        font: TextFont::default(),
        parts: Vec::new(),
        alignment: TextAlignment::Center,
        placement: TextPlacement::MIDDLE,
        look: if moves {
            TextLooks::Animated(std::sync::Arc::new(Growth))
        } else {
            TextLooks::Constant(rich_look(180.0))
        },
        motion: moves.then(|| std::sync::Arc::new(Spin) as std::sync::Arc<dyn TextMotionSource>),
        word_starts: Vec::new(),
        digits: Digits::AsDrawn,
        counting: None,
    };
    let mut title = clip(
        9,
        VisualContent::Text(Box::new(content)),
        VisualStyle::default(),
    );
    title.range = range(0.0, 4.0);
    title
}

/// Скорость сборки кадра. Печатает среднее время и худший кадр. `FASTICREATOR_SPEED=контур`
/// оставляет только замеры с таким словом в названии.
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
    let grade = [
        effect("correction", &[("contrast", 20.0)]),
        effect("tint", &[("strength", 30.0)]),
        effect("vignette", &[("strength", 50.0)]),
    ];
    let colour = |count: usize| grade.iter().cycle().take(count).cloned().collect();
    let soft = vec![effect("gaussian_blur", &[("radius", 8.0)])];
    let only = std::env::var("FASTICREATOR_SPEED").unwrap_or_default();
    const HD: &str = "1920x1080";
    const UHD: &str = "3840x2160";
    let single = |effects| vec![vec![layer(1, UHD, 0.0, 1.0, effects)]];
    let with_masks = |masks: Effects<Mask>| {
        let mut clip = layer(1, UHD, 0.0, 1.0, vec![]);
        clip.masks = masks;
        vec![vec![clip]]
    };
    let mut blended = single(vec![]);
    blended[0][0].blend = BlendMode::Multiply;
    let mut soft_inside = single(vec![]);
    soft_inside[0][0].effects = Effects::Constant(vec![MaskedEffect {
        effect: effect("gaussian_blur", &[("radius", 8.0)]),
        masks: vec![circle(true)],
        origin: None,
    }]);
    let titled = |title| vec![vec![layer(1, UHD, 0.0, 1.0, vec![])], vec![title]];
    for (name, size, tracks) in [
        ("4K, титр стоит", UHD, titled(rich_title(false))),
        ("4K, титр движется по буквам", UHD, titled(rich_title(true))),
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
        ("4K, режим Multiply", UHD, blended),
        (
            "4K, маска-круг",
            UHD,
            with_masks(vec![circle(false)].into()),
        ),
        (
            "4K, контур стоит",
            UHD,
            with_masks(vec![contour(0.0)].into()),
        ),
        (
            "4K, контур движется",
            UHD,
            with_masks(Effects::Animated(std::sync::Arc::new(Moving(contour)))),
        ),
        (
            "4K, маска-круг движется",
            UHD,
            with_masks(Effects::Animated(std::sync::Arc::new(Moving(|_| {
                circle(false)
            })))),
        ),
        ("4K, размытие под маской", UHD, soft_inside),
    ] {
        if !name.contains(&only) {
            continue;
        }
        let (width, height) = if size == HD {
            (1920, 1080)
        } else {
            (3840, 2160)
        };
        let mut timeline = timeline(tracks);
        timeline.canvas = PixelSize { width, height };
        timeline.material_frame = timeline.canvas;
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
