//! Слой, уложенный в перспективе: его края, его картинка, маски и титр стоят там, где плоскость.
//! Источники — фотография и текст, поэтому проверки идут и на программном Vulkan.
use super::*;
use crate::{test_support::*, timeline::*};
use projection::{Projection, Quad};
use std::sync::Arc;

const BLACK: [u8; 3] = [0, 0, 0];
const RED: [u8; 3] = [255, 0, 0];

/// Правый край кадра ушёл вдаль и сжался больше чем вдвое.
fn tilted() -> Projection {
    let frame = Quad::upright([0.0, 0.0], [640.0, 360.0]);
    let away = [
        [-300.0, -160.0],
        [200.0, -60.0],
        [210.0, 70.0],
        [-290.0, 150.0],
    ];
    Projection::between(&frame, &Quad(away)).unwrap()
}

fn laid() -> VisualStyle {
    VisualStyle {
        laid: tilted(),
        ..VisualStyle::default()
    }
}

fn red(style: VisualStyle) -> VisualClip {
    clip(
        1,
        VisualContent::Media(segment(solid("FF0000"), 0.0)),
        style,
    )
}

/// Полоса клипа от середины вправо, во всю высоту.
fn right_half(anchor: MaskAnchor) -> Mask {
    Mask {
        shape: MaskShape::Rectangle {
            size: [320.0, 400.0],
            roundness: 0.0,
        },
        operation: MaskOperation::Add,
        anchor,
        center: [160.0, 0.0],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }
}

fn draw(clip: VisualClip) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let timeline = timeline(vec![vec![clip]]);
    let frame = renderer.render(&timeline, seconds(0.5), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Что видно там, куда в кадре попадает точка слоя.
fn seen(pixels: &Pixels, x: f64, y: f64) -> [u8; 3] {
    let [x, y] = tilted().apply([x, y]).unwrap();
    pixels.at(x / 640.0 + 0.5, y / 360.0 + 0.5)
}

#[test]
fn the_edges_of_a_laid_layer_follow_the_plane() {
    let pixels = draw(red(laid()));
    for (x, y) in [
        (310.0, 160.0),
        (-310.0, 160.0),
        (310.0, -160.0),
        (0.0, 170.0),
    ] {
        assert_color(seen(&pixels, x, y), RED);
    }
    for (x, y) in [(330.0, 160.0), (-330.0, 0.0), (310.0, -200.0), (0.0, 190.0)] {
        assert_color(seen(&pixels, x, y), BLACK);
    }
}

/// Картинка внутри слоя сжимается к дальнему краю, а не растягивается поровну по треугольникам.
#[test]
fn the_picture_inside_is_in_perspective_too() {
    let mut clip = red(laid());
    clip.effects = Effects::Constant(vec![MaskedEffect {
        effect: effect("monochrome", &[]),
        masks: vec![right_half(MaskAnchor::Clip)],
        origin: None,
    }]);
    let pixels = draw(clip);
    for y in [-120.0, 0.0, 120.0] {
        assert_color(seen(&pixels, -8.0, y), RED);
        let gray = seen(&pixels, 8.0, y);
        assert!(gray[0] == gray[1] && gray[0] > 0, "{y}: {gray:?}");
    }
    // Без деления на глубину граница прошла бы здесь, левее настоящей.
    let middle = tilted().apply([0.0, 0.0]).unwrap();
    assert!(middle[0] > -45.0 + 30.0, "{middle:?}");
}

#[test]
fn a_mask_of_the_clip_lies_with_it_and_a_mask_of_the_frame_does_not() {
    let look = |anchor| {
        let mut clip = red(laid());
        clip.masks = vec![right_half(anchor)].into();
        draw(clip)
    };
    let glued = look(MaskAnchor::Clip);
    for y in [-120.0, 0.0, 120.0] {
        assert_color(seen(&glued, -4.0, y), BLACK);
        assert_color(seen(&glued, 4.0, y), RED);
    }
    let standing = look(MaskAnchor::Frame);
    assert_color(standing.at(0.49, 0.5), BLACK);
    assert_color(standing.at(0.51, 0.5), RED);
}

/// Контуру нужна ещё и грубая карта расстояний: на наклонённой плоскости она не должна врать.
#[test]
fn a_drawn_contour_keeps_its_shape_on_the_plane() {
    let corner = |x, y| ContourPoint {
        position: [x, y],
        handle_in: [0.0; 2],
        handle_out: [0.0; 2],
    };
    let mut clip = red(laid());
    clip.masks = vec![Mask {
        shape: MaskShape::Contour(vec![
            corner(-200.0, -100.0),
            corner(250.0, -100.0),
            corner(250.0, 100.0),
            corner(-200.0, 100.0),
        ]),
        center: [0.0; 2],
        ..right_half(MaskAnchor::Clip)
    }]
    .into();
    let pixels = draw(clip);
    for (x, y) in [(-194.0, -94.0), (240.0, -92.0), (240.0, 92.0), (0.0, 0.0)] {
        assert_color(seen(&pixels, x, y), RED);
    }
    for (x, y) in [(-206.0, 0.0), (260.0, 0.0), (0.0, 108.0), (240.0, -110.0)] {
        assert_color(seen(&pixels, x, y), BLACK);
    }
}

#[test]
fn a_layer_seen_past_its_horizon_shows_only_its_near_part() {
    // Плоскость уходит за спину камеры: дальняя часть клипа не должна вывернуться на экран.
    let behind = Projection::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-0.005, 0.0, 1.0]]);
    let mut clip = red(laid());
    clip.style = Arc::new(FixedStyle(
        VisualStyle {
            laid: behind,
            ..VisualStyle::default()
        },
        1.0,
    ));
    let pixels = draw(clip);
    // Левый край клипа: -320 / 2,6 = -123.
    assert_color(pixels.at(0.5 - 115.0 / 640.0, 0.5), RED);
    assert_color(pixels.at(0.5 - 135.0 / 640.0, 0.5), BLACK);
    assert_color(pixels.at(0.98, 0.5), RED);
}
