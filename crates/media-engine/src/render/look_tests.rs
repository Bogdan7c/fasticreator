//! Маски и режимы наложения: от описания клипа до готового кадра. Источник — фотография:
//! аппаратный декодер ей не нужен, поэтому проверки идут и на программном Vulkan.
use super::*;
use crate::{test_support::*, timeline::*};
use std::sync::Arc;

const BLACK: [u8; 3] = [0, 0, 0];
const RED: [u8; 3] = [255, 0, 0];
const CYAN: [u8; 3] = [0, 255, 255];

fn still(id: u64, color: &str, style: VisualStyle) -> VisualClip {
    clip(id, VisualContent::Media(segment(solid(color), 0.0)), style)
}

fn plain(id: u64, color: &str) -> VisualClip {
    still(id, color, VisualStyle::default())
}

fn mask(shape: MaskShape) -> Mask {
    Mask {
        shape,
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [0.0; 2],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }
}

/// Прямоугольник с острыми углами.
fn block(width: f64, height: f64) -> Mask {
    mask(MaskShape::Rectangle {
        size: [width, height],
        roundness: 0.0,
    })
}

fn circle(diameter: f64) -> Mask {
    mask(MaskShape::Ellipse {
        size: [diameter; 2],
    })
}

fn masked(mut clip: VisualClip, masks: Vec<Mask>) -> VisualClip {
    clip.masks = masks.into();
    clip
}

fn renderer() -> FrameRenderer {
    FrameRenderer::new(gpu(), RenderPace::Offline)
}

fn shoot(renderer: &mut FrameRenderer, timeline: &Timeline, at: f64) -> Pixels {
    let frame = renderer.render(timeline, seconds(at), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn draw(tracks: Vec<Vec<VisualClip>>) -> Pixels {
    shoot(&mut renderer(), &timeline(tracks), 0.5)
}

/// Точка кадра от его середины, в пикселях проекта.
fn point(pixels: &Pixels, x: f64, y: f64) -> [u8; 3] {
    let [width, height] = [CANVAS.width, CANVAS.height].map(f64::from);
    pixels.at(x / width + 0.5, y / height + 0.5)
}

#[test]
fn every_shape_shows_its_inside_and_hides_the_rest() {
    let corner = |x, y| ContourPoint {
        position: [x, y],
        handle_in: [0.0; 2],
        handle_out: [0.0; 2],
    };
    let rounded = mask(MaskShape::Rectangle {
        size: [200.0, 100.0],
        roundness: 1.0,
    });
    // Буква «Г»: у вогнутого угла видно, что внутренность определяется верно.
    let bent = mask(MaskShape::Contour(vec![
        corner(-100.0, -100.0),
        corner(100.0, -100.0),
        corner(100.0, -40.0),
        corner(-40.0, -40.0),
        corner(-40.0, 100.0),
        corner(-100.0, 100.0),
    ]));
    let cases = [
        (
            "круг",
            circle(100.0),
            [(0.0, 45.0), (-45.0, 0.0)],
            [(40.0, 40.0), (0.0, 55.0)],
        ),
        (
            "прямоугольник",
            block(200.0, 100.0),
            [(95.0, 45.0), (0.0, 0.0)],
            [(105.0, 0.0), (0.0, 55.0)],
        ),
        (
            "скруглённый",
            rounded,
            [(95.0, 0.0), (0.0, 45.0)],
            [(95.0, 45.0), (-95.0, -45.0)],
        ),
        (
            "линия",
            mask(MaskShape::Line),
            [(0.0, -10.0), (300.0, -170.0)],
            [(0.0, 10.0), (-300.0, 170.0)],
        ),
        (
            "контур",
            bent,
            [(90.0, -90.0), (-90.0, 90.0)],
            [(90.0, 90.0), (0.0, 0.0)],
        ),
    ];
    for (name, mask, inside, outside) in cases {
        let pixels = draw(vec![vec![masked(plain(1, "FF0000"), vec![mask])]]);
        for (x, y) in inside {
            assert_eq!(point(&pixels, x, y), RED, "{name}: внутри {x} {y}");
        }
        for (x, y) in outside {
            assert_eq!(point(&pixels, x, y), BLACK, "{name}: снаружи {x} {y}");
        }
    }
}

/// Изгиб уходит от прямой между точками туда, куда тянут ручки.
#[test]
fn contour_handles_bend_its_sides() {
    let side = |x: f64, y: f64, bend: f64| ContourPoint {
        position: [x, y],
        handle_in: [0.0, -bend],
        handle_out: [0.0, bend],
    };
    let shape = |bend| {
        mask(MaskShape::Contour(vec![
            side(80.0, 0.0, bend),
            side(-80.0, 0.0, -bend),
            side(0.0, -60.0, 0.0),
        ]))
    };
    let below = |bend| {
        let pixels = draw(vec![vec![masked(plain(1, "FF0000"), vec![shape(bend)])]]);
        point(&pixels, 0.0, 40.0)
    };
    assert_eq!(below(0.0), BLACK);
    assert_eq!(below(80.0), RED);
}

/// Грубая карта вдали от края не видна: острый зубец той же формы, что и многоугольник, который
/// посчитан здесь же, без видеокарты.
#[test]
fn a_sharp_contour_is_exact_everywhere() {
    let corners: Vec<[f64; 2]> = (0..14)
        .map(|index| {
            let (sin, cos) = (f64::from(index) / 14.0 * std::f64::consts::TAU).sin_cos();
            let radius = if index % 2 == 0 { 170.0 } else { 40.0 };
            [cos * radius, sin * radius]
        })
        .collect();
    let points = corners.iter().map(|position| ContourPoint {
        position: *position,
        handle_in: [0.0; 2],
        handle_out: [0.0; 2],
    });
    let star = mask(MaskShape::Contour(points.collect()));
    let pixels = draw(vec![vec![masked(plain(1, "FF0000"), vec![star])]]);
    let sides = || corners.iter().zip(corners.iter().cycle().skip(1));
    let mut checked = 0;
    for (x, y) in (-90..90).flat_map(|y| (-160..160).map(move |x| (x, y))) {
        let (x, y) = (f64::from(x) * 2.0 + 0.5, f64::from(y) * 2.0 + 0.5);
        let mut inside = false;
        let mut nearest = f64::MAX;
        for (from, to) in sides() {
            let along = [to[0] - from[0], to[1] - from[1]];
            let away = [x - from[0], y - from[1]];
            let share = (away[0] * along[0] + away[1] * along[1])
                / (along[0] * along[0] + along[1] * along[1]);
            let share = share.clamp(0.0, 1.0);
            let gap = (away[0] - along[0] * share).hypot(away[1] - along[1] * share);
            nearest = nearest.min(gap);
            if (from[1] > y) != (to[1] > y) && x < from[0] + along[0] * away[1] / along[1] {
                inside = !inside;
            }
        }
        // На самом краю точка закрыта частично.
        if nearest > 1.0 {
            let expected = if inside { RED } else { BLACK };
            assert_eq!(point(&pixels, x, y), expected, "{x} {y}");
            checked += 1;
        }
    }
    assert!(checked > 50_000, "{checked}");
}

#[test]
fn masks_add_subtract_and_invert_in_their_order() {
    let hole = Mask {
        operation: MaskOperation::Subtract,
        ..circle(60.0)
    };
    let look = |masks| draw(vec![vec![masked(plain(1, "FF0000"), masks)]]);
    let ring = look(vec![block(200.0, 100.0), hole.clone()]);
    assert_eq!(point(&ring, 0.0, 0.0), BLACK);
    assert_eq!(point(&ring, 80.0, 0.0), RED);
    assert_eq!(point(&ring, 150.0, 0.0), BLACK);
    // Одно вычитание режет целый кадр, а в конце списка сложение закрывает дыру обратно.
    let cut = look(vec![hole.clone()]);
    assert_eq!(point(&cut, 0.0, 0.0), BLACK);
    assert_eq!(point(&cut, 300.0, 170.0), RED);
    let closed = look(vec![hole, circle(60.0)]);
    assert_eq!(point(&closed, 0.0, 0.0), RED);
    let outside = Mask {
        inverted: true,
        ..circle(60.0)
    };
    let inverted = look(vec![outside]);
    assert_eq!(point(&inverted, 0.0, 0.0), BLACK);
    assert_eq!(point(&inverted, 100.0, 0.0), RED);
}

/// Предмет скрылся, и фигура маски гаснет вместе с ним: ничего лишнего она не открывает.
#[test]
fn a_mask_whose_figure_is_gone_covers_nothing() {
    let look = |operation, inverted, presence| {
        let figure = Mask {
            operation,
            inverted,
            presence,
            ..block(200.0, 200.0)
        };
        let pixels = draw(vec![vec![masked(plain(1, "FF0000"), vec![figure])]]);
        [0.0, 200.0].map(|x| i32::from(point(&pixels, x, 0.0)[0]))
    };
    assert_eq!(look(MaskOperation::Add, false, 0.0), [0, 0]);
    assert_eq!(look(MaskOperation::Intersect, false, 0.0), [0, 0]);
    // Без фигуры «всё, кроме неё» — это весь кадр, и вырезать тоже нечего.
    assert_eq!(look(MaskOperation::Add, true, 0.0), [255, 255]);
    assert_eq!(look(MaskOperation::Subtract, false, 0.0), [255, 255]);
    let [middle, outside] = look(MaskOperation::Add, false, 0.5);
    assert!(
        (middle - 128).abs() <= 1 && outside == 0,
        "{middle} {outside}"
    );
}

#[test]
fn feather_expansion_and_opacity_change_the_edge() {
    let red = |mask: Mask, x: f64| {
        let pixels = draw(vec![vec![masked(plain(1, "FF0000"), vec![mask])]]);
        i32::from(point(&pixels, x, 0.0)[0])
    };
    let soft = Mask {
        feather: 40.0,
        ..block(200.0, 200.0)
    };
    // Край остаётся посередине мягкой полосы.
    assert!((red(soft.clone(), 100.0) - 128).abs() < 8);
    assert!(red(soft.clone(), 90.0) > 160 && red(soft.clone(), 110.0) < 96);
    assert_eq!((red(soft.clone(), 75.0), red(soft, 125.0)), (255, 0));
    let wide = Mask {
        expansion: 30.0,
        ..block(200.0, 200.0)
    };
    assert_eq!((red(wide.clone(), 125.0), red(wide, 135.0)), (255, 0));
    let half = Mask {
        opacity: 0.5,
        ..block(200.0, 200.0)
    };
    assert!((red(half, 0.0) - 128).abs() <= 1);
}

/// Приклеенная маска едет, растёт и поворачивается с клипом, а стоящая в кадре — нет.
#[test]
fn a_mask_follows_its_clip_or_stays_in_the_frame() {
    let style = VisualStyle {
        scale_x: 2.0,
        scale_y: 2.0,
        offset_x: 100.0,
        rotation_degrees: 90.0,
        ..VisualStyle::default()
    };
    let look = |anchor| {
        let mask = Mask {
            anchor,
            ..block(100.0, 20.0)
        };
        draw(vec![vec![masked(still(1, "FF0000", style), vec![mask])]])
    };
    // Полоса 100×20 стала вертикальной 40×200 с серединой в (100, 0).
    let glued = look(MaskAnchor::Clip);
    assert_eq!(point(&glued, 100.0, 90.0), RED);
    assert_eq!(point(&glued, 100.0, 110.0), BLACK);
    assert_eq!(point(&glued, 40.0, 0.0), BLACK);
    let standing = look(MaskAnchor::Frame);
    assert_eq!(point(&standing, 40.0, 0.0), RED);
    assert_eq!(point(&standing, 100.0, 90.0), BLACK);
}

/// Маска эффекта ограничивает эффект, а не клип, и стоит там же, где стояла бы маска клипа.
#[test]
fn an_effect_works_only_inside_its_mask() {
    let style = VisualStyle {
        scale_x: 0.5,
        scale_y: 0.5,
        offset_x: 80.0,
        ..VisualStyle::default()
    };
    for (anchor, inside, outside) in [
        (MaskAnchor::Clip, 80.0, 0.0),
        (MaskAnchor::Frame, 0.0, 80.0),
    ] {
        let mut clip = still(1, "FF0000", style);
        let mask = Mask {
            anchor,
            ..block(80.0, 80.0)
        };
        clip.effects = Effects::Constant(vec![MaskedEffect {
            effect: effect("monochrome", &[]),
            masks: vec![mask],
            origin: None,
        }]);
        let pixels = draw(vec![vec![clip]]);
        let gray = point(&pixels, inside, 0.0);
        assert!(gray[0] == gray[1] && gray[0] > 0, "{anchor:?}: {gray:?}");
        assert_color(point(&pixels, outside, 0.0), RED);
    }
}

/// Размытию нужны соседние точки: под маской оно смешивается с нетронутой картинкой.
#[test]
fn a_masked_blur_leaves_the_rest_sharp() {
    let mut edge = plain(2, "FFFFFF");
    edge.style = Arc::new(FixedStyle(
        VisualStyle {
            crop: Crop {
                left: 0.5,
                ..Crop::default()
            },
            ..VisualStyle::default()
        },
        1.0,
    ));
    let mut layer = clip(3, VisualContent::Adjustment, VisualStyle::default());
    layer.effects = Effects::Constant(vec![MaskedEffect {
        effect: effect("gaussian_blur", &[("radius", 30.0)]),
        masks: vec![mask(MaskShape::Line)],
        origin: None,
    }]);
    let pixels = draw(vec![vec![plain(1, "000000")], vec![edge], vec![layer]]);
    let (above, below) = (point(&pixels, -5.0, -100.0), point(&pixels, -5.0, 100.0));
    assert!(above[0] > 40, "сверху размыто: {above:?}");
    assert_eq!(below, BLACK);
}

#[test]
fn an_adjustment_layer_is_limited_by_its_own_mask() {
    let mut layer = clip(2, VisualContent::Adjustment, VisualStyle::default());
    layer.effects = vec![effect("monochrome", &[])].into();
    let pixels = draw(vec![
        vec![plain(1, "FF0000")],
        vec![masked(layer, vec![circle(100.0)])],
    ]);
    let gray = point(&pixels, 0.0, 0.0);
    assert!(gray[0] == gray[1] && gray[0] > 0);
    assert_eq!(point(&pixels, 100.0, 0.0), RED);
}

/// Контур, который ещё рисуют, и маска нулевой силы клип не прячут.
#[test]
fn an_unfinished_contour_changes_nothing() {
    let dot = ContourPoint {
        position: [0.0; 2],
        handle_in: [0.0; 2],
        handle_out: [0.0; 2],
    };
    let absent = Mask {
        opacity: 0.0,
        ..circle(10.0)
    };
    for mask in [mask(MaskShape::Contour(vec![dot; 2])), absent] {
        let pixels = draw(vec![vec![masked(plain(1, "FF0000"), vec![mask])]]);
        assert_eq!(point(&pixels, 200.0, 100.0), RED);
    }
}

#[derive(Debug)]
struct SlidingMask;

impl EffectSource<Mask> for SlidingMask {
    fn effects_at(&self, at: Moment<'_>) -> Vec<Mask> {
        vec![Mask {
            center: [at.at.as_secs_f64() * 100.0, 0.0],
            ..block(40.0, 40.0)
        }]
    }
}

/// Неподвижная маска берётся из запаса, движущаяся рисуется заново: кадры обязаны быть верными
/// в обоих случаях, в том числе после смены одной на другую.
#[test]
fn remembered_masks_never_show_an_old_shape() {
    let mut renderer = renderer();
    let scene = |masks: Effects<Mask>| {
        let mut clip = plain(1, "FF0000");
        clip.masks = masks;
        timeline(vec![vec![clip]])
    };
    let standing = scene(vec![block(40.0, 40.0)].into());
    let moving = scene(Effects::Animated(Arc::new(SlidingMask)));
    for _ in 0..4 {
        let pixels = shoot(&mut renderer, &standing, 0.5);
        assert_eq!(point(&pixels, 0.0, 0.0), RED);
        assert_eq!(point(&pixels, 50.0, 0.0), BLACK);
    }
    for at in [0.0, 0.5, 0.5, 0.5, 1.5] {
        let pixels = shoot(&mut renderer, &moving, at);
        assert_eq!(point(&pixels, at * 100.0, 0.0), RED, "{at}");
        assert_eq!(point(&pixels, at * 100.0 + 30.0, 0.0), BLACK, "{at}");
    }
}

/// Формулы режимов на одной паре цветов; числа посчитаны отдельно от шейдера.
#[test]
fn every_blend_mode_gives_its_own_colour() {
    // Снизу 0,2 / 0,6 / 0,8, сверху 0,4 / 0,4 / 0,8.
    let (below, above) = ("3399CC", "6666CC");
    let expected = [
        (BlendMode::Normal, [102, 102, 204]),
        (BlendMode::Darken, [51, 102, 204]),
        (BlendMode::Multiply, [20, 61, 163]),
        (BlendMode::ColorBurn, [0, 0, 191]),
        (BlendMode::Lighten, [102, 153, 204]),
        (BlendMode::Screen, [133, 194, 245]),
        (BlendMode::Add, [153, 255, 255]),
        (BlendMode::ColorDodge, [85, 255, 255]),
        (BlendMode::Overlay, [41, 133, 235]),
        (BlendMode::SoftLight, [43, 141, 218]),
        (BlendMode::HardLight, [41, 122, 235]),
        (BlendMode::Difference, [51, 51, 0]),
    ];
    let mut renderer = renderer();
    for (mode, color) in expected {
        let mut top = plain(2, above);
        top.blend = mode;
        let scene = timeline(vec![vec![plain(1, below)], vec![top]]);
        let pixels = shoot(&mut renderer, &scene, 0.5);
        let actual = point(&pixels, 0.0, 0.0);
        let close = actual.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 2);
        assert!(close, "{mode:?}: {actual:?} вместо {color:?}");
    }
}

/// Режим действует только там, где слой виден, и не трогает пустоту вокруг нижнего клипа.
#[test]
fn blending_respects_the_mask_the_opacity_and_empty_places() {
    let small = VisualStyle {
        scale_x: 0.5,
        scale_y: 0.5,
        ..VisualStyle::default()
    };
    let mut top = masked(plain(2, "00FFFF"), vec![block(400.0, 100.0)]);
    top.blend = BlendMode::Multiply;
    let pixels = draw(vec![vec![still(1, "FF0000", small)], vec![top]]);
    assert_eq!(point(&pixels, 0.0, 0.0), BLACK, "красный на голубой");
    assert_eq!(point(&pixels, 0.0, 70.0), RED, "вне маски");
    assert_eq!(point(&pixels, 180.0, 0.0), CYAN, "под слоем пусто");
    let mut half = still(
        2,
        "00FFFF",
        VisualStyle {
            opacity: 0.5,
            ..VisualStyle::default()
        },
    );
    half.blend = BlendMode::Multiply;
    let pixels = draw(vec![vec![plain(1, "FF0000")], vec![half]]);
    assert_color(point(&pixels, 0.0, 0.0), [128, 0, 0]);
}

/// Слой эффектов с режимом: обработанная картинка смешивается с собой до обработки.
#[test]
fn an_adjustment_layer_blends_with_what_it_changed() {
    let mut layer = clip(2, VisualContent::Adjustment, VisualStyle::default());
    layer.effects = vec![effect("monochrome", &[])].into();
    layer.blend = BlendMode::Multiply;
    let pixels = draw(vec![vec![plain(1, "FF0000")], vec![layer]]);
    // Красный даёт серый 0,2126; умноженный на красный, он остаётся красным.
    assert_color(point(&pixels, 0.0, 0.0), [54, 0, 0]);
}

/// На переходе между клипами с разными режимами цвет не прыгает ни в начале, ни в конце.
#[test]
fn a_transition_moves_smoothly_between_blend_modes() {
    let (mut first, mut second) = (plain(2, "00FFFF"), plain(3, "00FFFF"));
    first.blend = BlendMode::Multiply;
    first.range = range(0.0, 1.0);
    second.range = range(1.0, 2.0);
    let mut scene = timeline(vec![vec![plain(1, "FF0000")], vec![first, second]]);
    scene.visual_tracks[1].transitions = vec![Transition {
        sides: Sides::Both {
            outgoing: 2,
            incoming: 3,
        },
        ..transition("cross_dissolve", &[], range(0.5, 1.5))
    }];
    let mut renderer = renderer();
    let mut green = |at| i32::from(point(&shoot(&mut renderer, &scene, at), 0.0, 0.0)[1]);
    assert_eq!((green(0.4), green(1.6)), (0, 255));
    assert!(green(0.501) < 6 && green(1.499) > 249);
    assert!((green(1.0) - 128).abs() < 8);
}
