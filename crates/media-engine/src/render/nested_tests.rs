//! Составные клипы: монтаж внутри клипа рисуется на своём холсте в видеопамяти. Почти всё
//! проверяется фотографиями, поэтому идёт и на программном Vulkan.
use super::*;
use crate::{error::EngineError, test_support::*, timeline::*};
use std::sync::Arc;

const BLACK: [u8; 3] = [0, 0, 0];
const RED: [u8; 3] = [255, 0, 0];
const CYAN: [u8; 3] = [0, 255, 255];

fn plain(id: u64, color: &str) -> VisualClip {
    let content = VisualContent::Media(segment(solid(color), 0.0));
    clip(id, content, VisualStyle::default())
}

/// Цветной прямоугольник в середине кадра шириной `share` от него.
fn patch(id: u64, color: &str, share: f64) -> VisualClip {
    let mut clip = plain(id, color);
    clip.style = Arc::new(FixedStyle(scaled(share), 1.0));
    clip
}

fn scaled(share: f64) -> VisualStyle {
    VisualStyle {
        scale_x: share,
        scale_y: share,
        ..VisualStyle::default()
    }
}

/// Монтаж длиной `length`, показанный одним клипом с самого начала.
fn compound(id: u64, tracks: Vec<Vec<VisualClip>>, length: f64) -> VisualClip {
    let mut inner = timeline(tracks);
    inner.duration = seconds(length);
    let segment = MediaSegment {
        material: Material::Montage(Arc::new(inner)),
        source_start: MediaTime::ZERO,
        speed: PlaybackSpeed::NORMAL,
    };
    clip(id, VisualContent::Media(segment), VisualStyle::default())
}

fn segment_of(clip: &mut VisualClip) -> &mut MediaSegment {
    let VisualContent::Media(segment) = &mut clip.content else {
        panic!("у клипа нет материала")
    };
    segment
}

/// Красная секунда, затем голубая.
fn red_then_cyan() -> Vec<Vec<VisualClip>> {
    let mut red = plain(11, "FF0000");
    red.range = range(0.0, 1.0);
    let mut cyan = plain(12, "00FFFF");
    cyan.range = range(1.0, 2.0);
    vec![vec![red, cyan]]
}

fn renderer() -> FrameRenderer {
    FrameRenderer::new(gpu(), RenderPace::Offline)
}

fn shoot(tracks: Vec<Vec<VisualClip>>, at: f64) -> Pixels {
    let mut renderer = renderer();
    let frame = renderer.render(&timeline(tracks), seconds(at), CANVAS);
    let frame = frame.unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn middle(tracks: Vec<Vec<VisualClip>>, at: f64) -> [u8; 3] {
    shoot(tracks, at).at(0.5, 0.5)
}

/// Свернули слои в клип — в кадре ничего не изменилось, даже на полупрозрачных местах.
#[test]
fn a_compound_looks_exactly_like_its_layers() {
    let layers = || {
        let mut glass = patch(2, "00FFFF", 0.5);
        glass.style = Arc::new(FixedStyle(
            VisualStyle {
                opacity: 0.4,
                rotation_degrees: 20.0,
                ..scaled(0.5)
            },
            1.0,
        ));
        vec![vec![patch(1, "FF0000", 0.7)], vec![glass]]
    };
    let flat = shoot(layers(), 0.5).tight();
    for tracks in [
        vec![vec![compound(9, layers(), 2.0)]],
        // И составной внутри составного.
        vec![vec![compound(
            8,
            vec![vec![compound(9, layers(), 2.0)]],
            2.0,
        )]],
    ] {
        let nested = shoot(tracks, 0.5).tight();
        let worst = flat.iter().zip(&nested).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(worst <= Some(1), "расхождение {worst:?}");
    }
}

#[test]
fn empty_places_of_a_compound_are_transparent() {
    let tracks = || {
        vec![
            vec![plain(1, "00FFFF")],
            vec![compound(9, vec![vec![patch(2, "FF0000", 0.5)]], 2.0)],
        ]
    };
    let pixels = shoot(tracks(), 0.5);
    assert_eq!(pixels.at(0.5, 0.5), RED);
    assert_eq!(pixels.at(0.1, 0.1), CYAN);
}

/// Клип целиком прозрачен наполовину: нижний слой внутри не просвечивает сквозь верхний.
#[test]
fn opacity_and_effects_act_on_the_whole_compound() {
    let inside = || vec![vec![plain(1, "00FFFF")], vec![patch(2, "FF0000", 0.5)]];
    let mut faint = compound(9, inside(), 2.0);
    faint.style = Arc::new(FixedStyle(
        VisualStyle {
            opacity: 0.5,
            ..VisualStyle::default()
        },
        1.0,
    ));
    assert_color(middle(vec![vec![faint]], 0.5), [128, 0, 0]);

    let mut gray = compound(9, inside(), 2.0);
    gray.effects = vec![MaskedEffect::from(VideoEffect::Monochrome)].into();
    let [red, green, blue] = middle(vec![vec![gray]], 0.5);
    assert!(red == green && green == blue && red > 0);
}

/// Слой эффектов внутри не достаёт до того, что лежит под составным клипом.
#[test]
fn an_adjustment_inside_stays_inside() {
    let mut adjustment = clip(3, VisualContent::Adjustment, VisualStyle::default());
    adjustment.effects = vec![MaskedEffect::from(VideoEffect::Monochrome)].into();
    let inside = vec![vec![patch(2, "FF0000", 0.5)], vec![adjustment]];
    let pixels = shoot(
        vec![vec![plain(1, "00FFFF")], vec![compound(9, inside, 2.0)]],
        0.5,
    );
    assert_eq!(pixels.at(0.1, 0.1), CYAN);
    let [red, green, blue] = pixels.at(0.5, 0.5);
    assert!(red == green && green == blue);
}

#[test]
fn trim_speed_reverse_and_freeze_reach_the_inside() {
    let shown = |start: f64, numerator: i64, at: f64| {
        let mut clip = compound(9, red_then_cyan(), 2.0);
        *segment_of(&mut clip) = MediaSegment {
            source_start: seconds(start),
            speed: PlaybackSpeed {
                numerator,
                denominator: 1,
            },
            ..segment_of(&mut clip).clone()
        };
        middle(vec![vec![clip]], at)
    };
    assert_eq!(shown(0.0, 1, 0.9), RED);
    assert_eq!(shown(0.0, 1, 1.1), CYAN);
    assert_eq!(shown(0.5, 1, 0.6), CYAN, "подрезан с начала");
    assert_eq!(shown(0.0, 2, 0.6), CYAN, "вдвое быстрее");
    assert_eq!(shown(1.99, -1, 0.5), CYAN, "назад");
    assert_eq!(shown(1.99, -1, 1.5), RED, "назад");
    assert_eq!(shown(1.5, 0, 0.1), CYAN, "стоп-кадр");
    assert_eq!(shown(1.5, 0, 1.9), CYAN, "стоп-кадр");
}

/// Переход заглядывает за край содержимого: там стоит крайний кадр, а не пустота.
#[test]
fn a_transition_holds_the_last_frame_of_a_compound() {
    let mut first = compound(1, vec![vec![plain(11, "FF0000")]], 1.0);
    first.range = range(0.0, 1.0);
    let mut second = plain(2, "FF0000");
    second.range = range(1.0, 2.0);
    let mut montage = timeline(vec![vec![first, second]]);
    montage.visual_tracks[0].transitions = vec![Transition {
        outgoing: 1,
        incoming: 2,
        range: range(0.5, 1.5),
        kind: TransitionKind::CrossDissolve,
    }];
    for at in [0.6, 1.0, 1.4] {
        let frame = renderer().render(&montage, seconds(at), CANVAS).unwrap();
        assert_color(read_pixels(&frame).at(0.5, 0.5), RED);
    }
}

/// Увеличенный составной клип рисуется крупнее, а не растягивается: край остаётся резким.
#[test]
fn an_enlarged_compound_stays_sharp() {
    let mut big = compound(9, vec![vec![patch(1, "FF0000", 0.25)]], 2.0);
    big.style = Arc::new(FixedStyle(scaled(2.0), 1.0));
    let pixels = shoot(vec![vec![big]], 0.5);
    let row = (0..CANVAS.width).map(|x| {
        let [red, ..] = pixels.at((f64::from(x) + 0.5) / f64::from(CANVAS.width), 0.5);
        red
    });
    let blurred = row.filter(|red| (8..247).contains(red)).count();
    assert!(blurred <= 2, "размытых точек на краях: {blurred}");
}

/// Файл внутри пропал: кадр собран без него, а сбой назван по клипу открытого монтажа.
#[test]
fn a_broken_file_inside_is_reported_by_the_outer_clip() {
    let broken = clip(
        5,
        VisualContent::Media(segment("/nowhere/clip.mp4".into(), 0.0)),
        VisualStyle::default(),
    );
    let inside = vec![vec![broken], vec![patch(2, "FF0000", 0.5)]];
    let montage = timeline(vec![vec![compound(9, inside, 2.0)]]);
    let frame = renderer().render(&montage, seconds(0.5), CANVAS).unwrap();
    assert!(
        matches!(
            &frame.issues[..],
            [LayerIssue {
                clip: 9,
                error: EngineError::SourceMissing(_)
            }]
        ),
        "{:?}",
        frame.issues
    );
    let pixels = read_pixels(&frame);
    assert_eq!(pixels.at(0.5, 0.5), RED);
    assert_eq!(pixels.at(0.1, 0.1), BLACK);
}

/// Две копии одного клипа показывают разные места одного файла, а открытые заранее файлы
/// внутри дожидаются своей склейки.
#[test]
fn copies_of_a_compound_read_a_file_each_in_its_own_place() {
    let film = || {
        let mut film = clip(
            11,
            VisualContent::Media(segment(counter(), 0.0)),
            VisualStyle::default(),
        );
        film.range = range(0.0, 6.0);
        vec![vec![film]]
    };
    let half = |id: u64, left: f64, start: f64| {
        let mut half = compound(id, film(), 6.0);
        segment_of(&mut half).source_start = seconds(start);
        half.style = Arc::new(FixedStyle(
            VisualStyle {
                crop: Crop {
                    left,
                    right: 0.5 - left,
                    ..Crop::default()
                },
                ..VisualStyle::default()
            },
            1.0,
        ));
        half
    };
    let montage = timeline(vec![vec![half(1, 0.0, 0.0)], vec![half(2, 0.5, 2.0)]]);
    let mut renderer = renderer();
    renderer.prepare(&montage, MediaTime::ZERO);
    assert_eq!(renderer.readers.len(), 2);
    for index in 0..8 {
        let at = MediaTime::from_secs_f64((f64::from(index) + 0.5) / 30.0);
        let frame = renderer.render(&montage, at, CANVAS).unwrap();
        assert_eq!(frame.issues, vec![]);
        let pixels = read_pixels(&frame);
        for (x, number) in [(0.25, index), (0.75, index + 60)] {
            let gray = counter_gray(number).round() as u8;
            assert_color(pixels.at(x, 0.5), [gray; 3]);
        }
    }
    assert_eq!(renderer.readers.len(), 2);
}
