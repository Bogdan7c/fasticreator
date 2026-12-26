//! Проверки пути целиком: файл → декодер на видеокарте → слои → готовый кадр.
use super::*;
use crate::{error::EngineError, test_support::*, timeline::*};
use std::sync::Arc;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];
const BLACK: [u8; 3] = [0, 0, 0];

fn quadrant_clip(id: u64, style: VisualStyle) -> VisualClip {
    clip(id, VisualContent::Media(segment(quadrants(), 0.0)), style)
}

fn draw(timeline: &Timeline, at: f64) -> (RenderedFrame, Pixels) {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer.render(timeline, seconds(at), CANVAS).unwrap();
    let pixels = read_pixels(&frame);
    (frame, pixels)
}

fn draw_clean(clips: Vec<Vec<VisualClip>>, at: f64) -> Pixels {
    let (frame, pixels) = draw(&timeline(clips), at);
    assert_eq!(frame.issues, vec![]);
    pixels
}

#[test]
fn video_is_decoded_on_the_gpu_and_keeps_its_colors() {
    let (frame, pixels) = draw(
        &timeline(vec![vec![quadrant_clip(1, VisualStyle::default())]]),
        0.5,
    );
    assert_eq!(frame.issues, vec![]);
    assert!(
        frame.software_decoded.is_empty(),
        "кадр прошёл через процессор"
    );
    assert_color(pixels.at(0.25, 0.25), RED);
    assert_color(pixels.at(0.75, 0.25), GREEN);
    assert_color(pixels.at(0.25, 0.75), BLUE);
    assert_color(pixels.at(0.75, 0.75), WHITE);
}

#[test]
fn every_moment_shows_exactly_its_own_frame() {
    let content = VisualContent::Media(segment(counter(), 0.0));
    let mut long_clip = clip(1, content, VisualStyle::default());
    long_clip.range = range(0.0, 6.0);
    let timeline = timeline(vec![vec![long_clip]]);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    // Подряд, прыжок вперёд, назад, внутрь группы кадров и к самому концу.
    for index in [0u32, 1, 2, 3, 100, 99, 101, 7, 44, 45, 46, 179, 12] {
        let at = seconds((f64::from(index) + 0.5) / 30.0);
        let frame = renderer.render(&timeline, at, CANVAS).unwrap();
        assert_eq!(frame.issues, vec![]);
        let expected = counter_gray(index);
        let actual = f64::from(read_pixels(&frame).at(0.5, 0.5)[0]);
        assert!(
            (actual - expected).abs() <= 4.0,
            "кадр {index}: {actual} вместо {expected}"
        );
    }
}

#[test]
fn reversed_clip_and_freeze_frame_show_their_own_frames_from_video_memory() {
    let mut source = segment(counter(), 5.0);
    source.source_start = source.source_start.saturating_sub(MediaTime::from_ticks(1));
    source.pace = steady(-1);
    let clip_of = |source: MediaSegment| {
        let mut clip = clip(1, VisualContent::Media(source), VisualStyle::default());
        clip.range = range(0.0, 5.0);
        timeline(vec![vec![clip]])
    };
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut check = |timeline: &Timeline, shown_at: u32, expected: u32| {
        let at = seconds((f64::from(shown_at) + 0.5) / 30.0);
        let frame = renderer.render(timeline, at, CANVAS).unwrap();
        assert_eq!(frame.issues, vec![]);
        assert!(
            frame.software_decoded.is_empty(),
            "кадр прошёл через процессор"
        );
        let actual = f64::from(read_pixels(&frame).at(0.5, 0.5)[0]);
        assert!(
            (actual - counter_gray(expected)).abs() <= 4.0,
            "момент {shown_at}: {actual}, нужен кадр {expected}"
        );
    };
    let reversed = clip_of(source.clone());
    for shown_at in (0..150).step_by(3).chain([40, 41, 7]) {
        check(&reversed, shown_at, 149 - shown_at);
    }
    // Тот же клип развернули и остановили: читатель обязан это заметить.
    let mut frozen = segment(counter(), 2.0);
    check(&clip_of(frozen.clone()), 0, 60);
    frozen.pace = steady(0);
    for shown_at in [0, 70, 149] {
        check(&clip_of(frozen.clone()), shown_at, 60);
    }
}

#[test]
fn layers_respect_position_rotation_crop_and_opacity() {
    let small = VisualStyle {
        scale_x: 0.5,
        scale_y: 0.5,
        offset_x: 160.0,
        offset_y: 90.0,
        ..VisualStyle::default()
    };
    let pixels = draw_clean(vec![vec![quadrant_clip(1, small)]], 0.5);
    assert_color(pixels.at(0.25, 0.25), BLACK);
    assert_color(pixels.at(0.6, 0.6), RED);
    assert_color(pixels.at(0.9, 0.9), WHITE);

    let turned = VisualStyle {
        rotation_degrees: 180.0,
        ..VisualStyle::default()
    };
    let pixels = draw_clean(vec![vec![quadrant_clip(1, turned)]], 0.5);
    assert_color(pixels.at(0.25, 0.25), WHITE);
    assert_color(pixels.at(0.75, 0.75), RED);

    let cropped = VisualStyle {
        crop: Crop {
            left: 0.5,
            ..Crop::default()
        },
        opacity: 0.5,
        ..VisualStyle::default()
    };
    let pixels = draw_clean(
        vec![
            vec![quadrant_clip(
                1,
                VisualStyle {
                    rotation_degrees: 180.0,
                    ..VisualStyle::default()
                },
            )],
            vec![quadrant_clip(2, cropped)],
        ],
        0.5,
    );
    // Слева верхний слой срезан, справа смешан пополам: зелёный с синим.
    assert_color(pixels.at(0.25, 0.25), WHITE);
    assert_color(pixels.at(0.75, 0.25), [0, 128, 128]);
}

#[test]
fn text_is_drawn_over_video_without_dark_box() {
    let title = VisualContent::Text(Box::new(TextContent {
        text: "HИH".into(),
        font: TextFont::default(),
        parts: Vec::new(),
        alignment: TextAlignment::Center,
        placement: TextPlacement::MIDDLE,
        motion: None,
        word_starts: Vec::new(),
        digits: Digits::AsDrawn,
        counting: None,
        look: TextLooks::Constant(TextLook::plain(
            80.0,
            Rgba {
                red: 255,
                green: 255,
                blue: 0,
                alpha: 255,
            },
        )),
    }));
    let pixels = draw_clean(
        vec![
            vec![quadrant_clip(1, VisualStyle::default())],
            vec![clip(2, title, VisualStyle::default())],
        ],
        0.5,
    );
    let yellow = pixels.count([255, 255, 0]);
    assert!((1000..8000).contains(&yellow), "жёлтых пикселей {yellow}");
    assert_color(pixels.at(0.05, 0.1), RED);
    assert_color(pixels.at(0.95, 0.1), GREEN);
}

/// Строка, которая не влезает в кадр, переносится: видно все слова, а не только середину.
#[test]
fn a_long_title_is_wrapped_instead_of_cut() {
    let lit = |words: usize| {
        let title = VisualContent::Text(Box::new(TextContent {
            text: ["WWWW"; 8][..words].join(" "),
            font: TextFont::default(),
            parts: Vec::new(),
            alignment: TextAlignment::Center,
            placement: TextPlacement::MIDDLE,
            motion: None,
            word_starts: Vec::new(),
            digits: Digits::AsDrawn,
            counting: None,
            look: TextLooks::Constant(TextLook::plain(
                40.0,
                Rgba {
                    red: 255,
                    green: 255,
                    blue: 255,
                    alpha: 255,
                },
            )),
        }));
        let title = clip(1, title, VisualStyle::default());
        draw_clean(vec![vec![title]], 0.5).count(WHITE) as f64
    };
    let one = lit(1);
    assert!(one > 0.0);
    let ratio = lit(8) / one;
    assert!((7.0..9.0).contains(&ratio), "слов видно: {ratio}");
}

#[test]
fn effects_change_the_picture_as_named() {
    let with = |effect: VideoEffect| {
        let mut clip = quadrant_clip(1, VisualStyle::default());
        clip.effects = vec![effect].into();
        draw_clean(vec![vec![clip]], 0.5)
    };
    assert_color(with(effect("flip_horizontal", &[])).at(0.25, 0.25), GREEN);
    assert_color(with(effect("flip_vertical", &[])).at(0.25, 0.25), BLUE);
    let gray = with(effect("monochrome", &[])).at(0.25, 0.25);
    assert!(
        gray[0] == gray[1] && gray[1] == gray[2] && gray[0] > 20,
        "{gray:?}"
    );
    let keyed = with(effect(
        "chroma_key",
        &[("hue", 120.0), ("similarity", 20.0), ("softness", 10.0)],
    ));
    assert_color(keyed.at(0.75, 0.25), BLACK);
    assert_color(keyed.at(0.25, 0.25), RED);
    let blurred = with(effect("gaussian_blur", &[("radius", 40.0)]));
    let edge = blurred.at(0.5, 0.25);
    assert!(edge[0] > 90 && edge[1] > 90, "граница не размыта: {edge:?}");
    let vignette = with(effect("vignette", &[("strength", 100.0)]));
    assert!(vignette.at(0.99, 0.99)[0] < 120);
    assert_color(vignette.at(0.55, 0.55), WHITE);
}

/// Сила тонировки растёт вместе со временем клипа.
#[derive(Debug)]
struct RisingVignette;

impl EffectSource<MaskedEffect> for RisingVignette {
    fn effects_at(&self, at: Moment<'_>) -> Vec<MaskedEffect> {
        let strength = at.at.as_secs_f64().clamp(0.0, 1.0);
        vec![effect("vignette", &[("strength", (strength * 100.0) as f32)]).into()]
    }
}

/// Анимированный эффект в каждый момент выглядит как постоянный с тем же значением:
/// и на клипе, и на слое.
#[test]
fn an_animated_effect_follows_the_moment() {
    let picture = || quadrant_clip(1, VisualStyle::default());
    let on_clip = |effects: Effects<MaskedEffect>| {
        let mut clip = picture();
        clip.effects = effects;
        vec![vec![clip]]
    };
    let on_layer = |effects: Effects<MaskedEffect>| {
        let mut above = layer(2, Vec::new(), 1.0);
        above.effects = effects;
        vec![vec![picture()], vec![above]]
    };
    let corner = |tracks, at| draw_clean(tracks, at).at(0.99, 0.99)[0];
    for tracks in [&on_clip as &dyn Fn(_) -> _, &on_layer] {
        let shown = [0.1, 0.5, 0.9].map(|at| {
            let moving = corner(tracks(Effects::Animated(Arc::new(RisingVignette))), at);
            let strength = MediaTime::from_secs_f64(at).as_secs_f64();
            let still = corner(
                tracks(
                    vec![effect(
                        "vignette",
                        &[("strength", (strength * 100.0) as f32)],
                    )]
                    .into(),
                ),
                at,
            );
            assert_eq!(moving, still);
            moving
        });
        assert!(shown[0] > shown[1] && shown[1] > shown[2], "{shown:?}");
    }
}

fn layer(id: u64, effects: Vec<VideoEffect>, opacity: f64) -> VisualClip {
    let style = VisualStyle {
        opacity,
        ..VisualStyle::default()
    };
    let mut layer = clip(id, VisualContent::Adjustment, style);
    layer.effects = effects.into();
    layer
}

/// Слой меняет всё, что под ним, и не трогает того, что лежит выше.
#[test]
fn adjustment_layer_changes_everything_beneath_it() {
    let small = |id, offset_x| {
        let style = VisualStyle {
            scale_x: 0.25,
            scale_y: 0.25,
            offset_x,
            ..VisualStyle::default()
        };
        quadrant_clip(id, style)
    };
    let pixels = draw_clean(
        vec![
            vec![quadrant_clip(1, VisualStyle::default())],
            vec![small(2, -220.0)],
            vec![layer(3, vec![effect("monochrome", &[])], 1.0)],
            vec![small(4, 220.0)],
        ],
        0.5,
    );
    let is_gray = |[red, green, blue]: [u8; 3]| red == green && green == blue;
    // Нижний клип и маленький над ним: центр левого — x = 320 − 220.
    assert!(is_gray(pixels.at(0.25, 0.1)), "нижний клип");
    assert!(
        is_gray(pixels.at(100.0 / 640.0 - 0.05, 0.45)),
        "клип под слоем"
    );
    assert_color(pixels.at(540.0 / 640.0 - 0.05, 0.45), RED);
}

#[test]
fn adjustment_layer_lasts_only_its_own_time_and_leaves_gaps_black() {
    let mut late = layer(2, vec![effect("flip_horizontal", &[])], 1.0);
    late.range = range(0.5, 1.0);
    let mut below = quadrant_clip(1, VisualStyle::default());
    below.range = range(0.0, 0.8);
    let timeline = timeline(vec![vec![below], vec![late]]);
    assert_color(draw(&timeline, 0.4).1.at(0.25, 0.25), RED);
    assert_color(draw(&timeline, 0.6).1.at(0.25, 0.25), GREEN);
    assert!(draw(&timeline, 0.9).1.brightest() < 8);
}

/// Непрозрачность слоя — сила эффекта, а не прозрачность картинки под ним.
#[test]
fn half_opaque_adjustment_layer_is_half_as_strong() {
    let below = quadrant_clip(1, VisualStyle::default());
    let flipped = |opacity| {
        let layer = layer(2, vec![effect("flip_horizontal", &[])], opacity);
        draw_clean(vec![vec![below.clone()], vec![layer]], 0.5).at(0.25, 0.25)
    };
    assert_color(flipped(0.5), [128, 128, 0]);
    assert_color(flipped(0.0), RED);
    let empty = draw_clean(vec![vec![below.clone()], vec![layer(2, vec![], 0.5)]], 0.5);
    assert_color(empty.at(0.25, 0.25), RED);
}

#[test]
fn transition_mixes_both_clips_and_ends_on_the_incoming_one() {
    let mut first = quadrant_clip(1, VisualStyle::default());
    first.range = range(0.0, 1.0);
    let mut second = quadrant_clip(
        2,
        VisualStyle {
            rotation_degrees: 180.0,
            ..VisualStyle::default()
        },
    );
    second.range = range(1.0, 2.0);
    let mut timeline = timeline(vec![vec![first, second]]);
    let named = |name| vec![transition(name, &[], range(0.5, 1.5))];
    timeline.visual_tracks[0].transitions = named("cross_dissolve");
    assert_color(draw(&timeline, 0.4).1.at(0.25, 0.25), RED);
    // Середина перехода: красный пополам с белым.
    assert_color(draw(&timeline, 1.0).1.at(0.25, 0.25), [255, 128, 128]);
    assert_color(draw(&timeline, 1.6).1.at(0.25, 0.25), WHITE);
    timeline.visual_tracks[0].transitions = named("fade_black");
    assert!(draw(&timeline, 1.0).1.brightest() < 8);
    timeline.visual_tracks[0].transitions = named("wipe");
    let wipe = draw(&timeline, 1.0).1;
    assert_color(wipe.at(0.25, 0.25), RED);
    assert_color(wipe.at(0.75, 0.25), BLUE);
}

#[test]
fn missing_file_is_reported_and_other_layers_stay() {
    let lost = std::path::PathBuf::from("/nonexistent/lost.mp4");
    let timeline = timeline(vec![
        vec![quadrant_clip(1, VisualStyle::default())],
        vec![clip(
            2,
            VisualContent::Media(segment(lost.clone(), 0.0)),
            VisualStyle::default(),
        )],
    ]);
    let (frame, pixels) = draw(&timeline, 0.5);
    assert_eq!(
        frame.issues,
        vec![LayerIssue {
            clip: 2,
            error: EngineError::SourceMissing(lost)
        }]
    );
    assert_color(pixels.at(0.25, 0.25), RED);
}

#[test]
fn phone_rotation_mark_and_transparent_images_are_respected() {
    let source = quadrants();
    let turned = media(
        "turned.mp4",
        &format!("-display_rotation 90 -i {} -c copy", source.display()),
    );
    let (frame, pixels) = draw(
        &timeline(vec![vec![clip(
            1,
            VisualContent::Media(segment(turned, 0.0)),
            VisualStyle::default(),
        )]]),
        0.5,
    );
    assert_eq!(frame.issues, vec![]);
    // Поворот на 90° против часовой: зелёная четверть уходит влево вверх, по бокам — поля.
    assert_color(pixels.at(0.42, 0.25), GREEN);
    assert_color(pixels.at(0.58, 0.25), WHITE);
    assert_color(pixels.at(0.1, 0.5), BLACK);

    let image = media(
        "half.png",
        "-f lavfi -i color=blue@0.5:s=64x36,format=rgba -frames:v 1 -update 1",
    );
    let pixels = draw_clean(
        vec![
            vec![quadrant_clip(1, VisualStyle::default())],
            vec![clip(
                2,
                VisualContent::Media(segment(image, 0.0)),
                VisualStyle::default(),
            )],
        ],
        1.5,
    );
    assert_color(pixels.at(0.25, 0.25), [128, 0, 128]);
}

#[test]
fn hdr_video_becomes_neutral_and_not_clipped() {
    let hdr = media(
        "hdr.mp4",
        "-f lavfi -i color=gray:s=640x360:r=30:d=1,format=yuv420p10le,geq=lum=64+876*X/W:cb=512:cr=512 \
-c:v libx265 -x265-params log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc \
-color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc -color_range tv",
    );
    let (frame, pixels) = draw(
        &timeline(vec![vec![clip(
            1,
            VisualContent::Media(segment(hdr, 0.0)),
            VisualStyle::default(),
        )]]),
        0.5,
    );
    assert_eq!(frame.issues, vec![]);
    assert!(
        frame.software_decoded.is_empty(),
        "HDR прошёл через процессор"
    );
    let mut previous = 0;
    for step in 1..8 {
        let color = pixels.at(f64::from(step) / 10.0, 0.5);
        assert!(
            color[0].abs_diff(color[2]) <= 3,
            "серый окрасился: {color:?}"
        );
        assert!(color[0] > previous, "яркость не растёт: {color:?}");
        previous = color[0];
    }
    // Белый лист HDR (58% сигнала PQ) остаётся ярким, но не выбитым.
    let white = pixels.at(0.58, 0.5)[0];
    assert!((200..250).contains(&white), "{white}");
}

/// Ручной замер: FASTICREATOR_BENCH_VIDEO=файл cargo test -p media-engine --release -- --ignored bench
#[test]
#[ignore = "замер скорости на своём файле"]
fn bench_two_animated_layers() {
    let path =
        std::path::PathBuf::from(std::env::var_os("FASTICREATOR_BENCH_VIDEO").expect("нужен файл"));
    let style = VisualStyle {
        scale_x: 0.5,
        scale_y: 0.5,
        rotation_degrees: 12.0,
        opacity: 0.8,
        ..VisualStyle::default()
    };
    let make = |id, style| {
        let mut layer = clip(id, VisualContent::Media(segment(path.clone(), 0.0)), style);
        layer.range = range(0.0, 1000.0);
        layer.effects = vec![effect("gaussian_blur", &[("radius", 8.0)])].into();
        layer
    };
    let mut timeline = timeline(vec![
        vec![make(1, VisualStyle::default())],
        vec![make(2, style)],
    ]);
    timeline.canvas = PixelSize {
        width: 1920,
        height: 1080,
    };
    timeline.material_frame = timeline.canvas;
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    renderer
        .render(&timeline, seconds(0.0), timeline.canvas)
        .unwrap();
    const FRAMES: u32 = 180;
    let started = std::time::Instant::now();
    for index in 1..=FRAMES {
        let frame = renderer
            .render(&timeline, seconds(f64::from(index) / 60.0), timeline.canvas)
            .unwrap();
        assert_eq!(frame.issues, vec![]);
        // Экспорт и превью ждут каждый кадр, поэтому замер тоже ждёт.
        finish_gpu_work();
    }
    println!(
        "{:.0} кадров/с",
        f64::from(FRAMES) / started.elapsed().as_secs_f64()
    );
}

/// Правка шейдера видна в следующем кадре, а ошибка в нём не портит работающую картинку.
#[test]
fn shader_edited_on_disk_changes_the_picture_and_a_mistake_does_not_break_it() {
    let folder = std::env::temp_dir().join(format!("fasticreator-reload-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("output.wgsl");
    let original = include_str!("shaders/output.wgsl");
    // Время правки задаём сами: часы файловой системы могут не успеть сдвинуться.
    let save = |text: &str, minute: u64| {
        std::fs::write(&file, text).unwrap();
        let saved = std::time::SystemTime::now() + std::time::Duration::from_secs(minute * 60);
        let file = std::fs::File::options().write(true).open(&file).unwrap();
        file.set_modified(saved).unwrap();
    };
    save(original, 0);
    let timeline = timeline(vec![vec![quadrant_clip(1, VisualStyle::default())]]);
    let mut renderer = FrameRenderer::with_shaders(
        gpu(),
        RenderPace::Offline,
        gpu::ShaderOrigin::Folder(folder.clone()),
    );
    let corner = |renderer: &mut FrameRenderer| {
        let frame = renderer.render(&timeline, seconds(0.5), CANVAS).unwrap();
        read_pixels(&frame).at(0.25, 0.25)
    };
    assert_color(corner(&mut renderer), RED);
    renderer.reload_shaders();
    let swapped = original.replace(
        "-> @location(0) vec4f { return canvas(input.uv); }",
        "-> @location(0) vec4f { return canvas(input.uv).bgra; }",
    );
    assert_ne!(swapped, original);
    save(&swapped, 1);
    let wait_for_reload = |renderer: &mut FrameRenderer| {
        std::thread::sleep(std::time::Duration::from_millis(300));
        renderer.reload_shaders()
    };
    assert!(wait_for_reload(&mut renderer));
    assert_color(corner(&mut renderer), BLUE);
    save("это не шейдер", 2);
    assert!(!wait_for_reload(&mut renderer));
    assert_color(corner(&mut renderer), BLUE);
    save(original, 3);
    assert!(wait_for_reload(&mut renderer));
    assert_color(corner(&mut renderer), RED);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Один и тот же монтаж кадр за кадром не занимает новую видеопамять.
#[test]
fn canvases_are_reused_between_frames() {
    let own = gpu::Gpu::headless(gpu::Validation::Strict).unwrap();
    let mut blurred = quadrant_clip(1, VisualStyle::default());
    blurred.effects = vec![
        effect("gaussian_blur", &[("radius", 10.0)]),
        effect("tint", &[("strength", 50.0)]),
        effect("vignette", &[("strength", 50.0)]),
    ]
    .into();
    let timeline = timeline(vec![vec![blurred]]);
    let mut renderer = FrameRenderer::new(own.clone(), RenderPace::Offline);
    let mut used = Vec::new();
    for index in 0..10u32 {
        let at = seconds(f64::from(index) / 30.0);
        assert_eq!(
            renderer.render(&timeline, at, CANVAS).unwrap().issues,
            vec![]
        );
        used.push(own.memory().used(gpu::Purpose::Canvas));
    }
    assert_eq!(used[0], used[9], "{used:?}");
    // Холст 640x360 по 8 байт: шесть проходов обходятся тремя холстами.
    assert!(used[0] <= 3 * 2_100_000, "{used:?}");
    assert!(own.memory().used(gpu::Purpose::Decoder) > 0);
    renderer.close_sources();
    own.wait_idle(std::time::Duration::from_secs(20)).unwrap();
    assert_eq!(own.memory().used(gpu::Purpose::Canvas), 0);
    assert_eq!(own.memory().used(gpu::Purpose::Decoder), 0);
    assert_eq!(own.complaints(), Vec::<String>::new());
}

/// Вертикальная версия монтажа: материал меряют прежним кадром, поэтому обрезка и вложенный монтаж
/// показывают ту же часть картинки.
#[test]
fn footage_keeps_its_measure_in_another_frame() {
    let tall = PixelSize {
        width: CANVAS.height,
        height: CANVAS.width,
    };
    let grown = f64::from(tall.height) / f64::from(CANVAS.height);
    let filling = VisualStyle {
        scale_x: grown,
        scale_y: grown,
        ..VisualStyle::default()
    };
    let shoot = |clip: VisualClip| {
        let mut timeline = timeline(vec![vec![clip]]);
        timeline.canvas = tall;
        let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
        let frame = renderer.render(&timeline, seconds(0.5), tall).unwrap();
        assert_eq!(frame.issues, vec![]);
        read_pixels(&frame)
    };
    let plain = shoot(quadrant_clip(1, filling));
    for (x, y, color) in [(0.1, 0.02, RED), (0.9, 0.02, GREEN), (0.1, 0.98, BLUE)] {
        assert_color(plain.at(x, y), color);
    }
    let mut cropped = filling;
    cropped.crop.left = 0.5;
    let cropped = shoot(quadrant_clip(1, cropped));
    assert_color(cropped.at(0.25, 0.25), [0, 0, 0]);
    assert_color(cropped.at(0.75, 0.25), GREEN);

    let inner = timeline(vec![vec![quadrant_clip(2, VisualStyle::default())]]);
    let inner = MediaSegment::new(Material::Montage(Arc::new(inner)), MediaTime::ZERO);
    let nested = shoot(clip(1, VisualContent::Media(inner), filling));
    assert!(likeness(&plain, &nested) > 0.99);
}

/// Файл других пропорций картинку не сплющивает: по краям полосы или обрезанное лишнее.
#[test]
fn a_file_of_another_shape_is_never_squashed() {
    use crate::reshape::SpareSpace;
    let square = PixelSize {
        width: CANVAS.width,
        height: CANVAS.width,
    };
    let shoot = |spare| {
        // Слой за краем кадра в полосы не заглядывает.
        let aside = VisualStyle {
            offset_y: f64::from(CANVAS.height),
            ..VisualStyle::default()
        };
        let clips = vec![
            vec![quadrant_clip(1, VisualStyle::default())],
            vec![quadrant_clip(2, aside)],
        ];
        let timeline = timeline(clips).in_shape_of(square, spare);
        let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
        let frame = renderer.render(&timeline, seconds(0.5), square).unwrap();
        assert_eq!(frame.issues, vec![]);
        read_pixels(&frame)
    };
    let bars = shoot(SpareSpace::Bars);
    // Кадр 640×360 стоит посередине квадрата: сверху и снизу по 140 точек.
    for (y, color) in [(0.1, [0, 0, 0]), (0.25, RED), (0.7, BLUE), (0.9, [0, 0, 0])] {
        assert_color(bars.at(0.25, y), color);
    }
    let cut = shoot(SpareSpace::Crop);
    for (x, y, color) in [(0.05, 0.05, RED), (0.95, 0.05, GREEN), (0.05, 0.95, BLUE)] {
        assert_color(cut.at(x, y), color);
    }
    let same = timeline(vec![]).in_shape_of(
        PixelSize {
            width: 1280,
            height: 720,
        },
        SpareSpace::Bars,
    );
    assert!(
        same.visual_tracks.is_empty(),
        "те же пропорции монтаж не меняют"
    );
}
