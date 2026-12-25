//! Картинка на булавках до самого кадра. Файлов здесь нет, поэтому проверки идут и на программном Vulkan.
#![allow(clippy::unwrap_used)]
use crate::{render::*, test_support::*, timeline::*};
use std::sync::Arc;

const BLACK: [u8; 3] = [0, 0, 0];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

#[derive(Debug)]
struct Fixed(Pinned);

impl PinsSource for Fixed {
    fn pins_at(&self, _: crate::timeline::Moment<'_>) -> Pinned {
        self.0.clone()
    }
}

/// Булавка уезжает вправо со временем.
#[derive(Debug)]
struct Sliding(f64);

impl PinsSource for Sliding {
    fn pins_at(&self, at: Moment<'_>) -> Pinned {
        Pinned {
            pins: vec![Pin {
                place: [at.at.as_secs_f64() * self.0, 0.0],
                ..Pin::at([0.0; 2])
            }],
            ..pinned([])
        }
    }
}

fn pinned<const N: usize>(pins: [Pin; N]) -> Pinned {
    Pinned {
        pins: pins.into(),
        falloff: 2.0,
        mesh: 128,
    }
}

fn moved(rest: [f64; 2], place: [f64; 2]) -> Pin {
    Pin {
        place,
        ..Pin::at(rest)
    }
}

fn plate(id: u64, [x, y]: [f64; 2], size: [f64; 2], color: [f32; 4]) -> VisualClip {
    let look = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size,
        shift: [0.0; 2],
        fill: Some(ShapeInk::Flat(color)),
        line: None,
    };
    let style = VisualStyle {
        offset_x: x,
        offset_y: y,
        ..VisualStyle::default()
    };
    clip(
        id,
        VisualContent::Shape(ShapeContent::Constant(Box::new(look))),
        style,
    )
}

fn on_pins(mut clip: VisualClip, pins: Pinned) -> VisualClip {
    clip.pins = Some(Arc::new(Fixed(pins)));
    clip
}

fn shoot(clip: VisualClip) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline(vec![vec![clip]]), seconds(0.5), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Точка кадра от его середины, в пикселях проекта.
fn point(pixels: &Pixels, [x, y]: [f64; 2]) -> [u8; 3] {
    let (width, height) = (f64::from(CANVAS.width), f64::from(CANVAS.height));
    pixels.at((x + 0.5) / width + 0.5, (y + 0.5) / height + 0.5)
}

const SEEN_RED: [u8; 3] = [255, 0, 0];
const SEEN_GREEN: [u8; 3] = [0, 255, 0];

/// Одна булавка просто двигает картинку, а нетронутые не меняют ни точки.
#[test]
fn one_pin_moves_the_whole_picture() {
    let square = || plate(1, [0.0; 2], [40.0, 40.0], RED);
    let still = shoot(square());
    let untouched = shoot(on_pins(square(), pinned([Pin::at([5.0, 5.0])])));
    for at in [[0.0, 0.0], [19.0, 0.0], [21.0, 0.0], [0.0, 19.0]] {
        assert_eq!(point(&still, at), point(&untouched, at), "{at:?}");
    }
    let pins = pinned([moved([5.0, 5.0], [55.0, 5.0])]);
    let pixels = shoot(on_pins(square(), pins));
    assert_eq!(point(&pixels, [50.0, 0.0]), SEEN_RED);
    assert_eq!(point(&pixels, [0.0, 0.0]), BLACK);
    assert_eq!(point(&pixels, [32.0, 0.0]), SEEN_RED);
    assert_eq!(point(&pixels, [28.0, 0.0]), BLACK);
}

/// Полоса приколота слева и посередине, а правый конец увели вверх: левая половина осталась, правая
/// согнулась, и за край прежней картинки её пустили.
#[test]
fn a_limb_bends_between_its_pins() {
    let strip = plate(1, [0.0; 2], [120.0, 12.0], RED);
    let pins = pinned([
        Pin::at([-55.0, 0.0]),
        Pin::at([0.0, 0.0]),
        moved([55.0, 0.0], [35.0, -45.0]),
    ]);
    let pixels = shoot(on_pins(strip, pins));
    assert_eq!(point(&pixels, [-40.0, 0.0]), SEEN_RED, "левая на месте");
    assert_eq!(point(&pixels, [35.0, -44.0]), SEEN_RED, "конец под рукой");
    assert_eq!(point(&pixels, [50.0, 0.0]), BLACK, "отсюда полоса ушла");
}

/// Две полосы рядом, соединены только слева, как рука и тело. Нижнюю уводят вниз: верхняя, приколотая
/// далеко, остаётся прямой, хотя по воздуху до ушедшей булавки рукой подать.
#[test]
fn a_part_across_the_gap_stays() {
    let montage = {
        let upper = plate(11, [0.0, -10.0], [120.0, 10.0], RED);
        let lower = plate(12, [0.0, 10.0], [120.0, 10.0], GREEN);
        let bridge = plate(13, [-55.0, 0.0], [10.0, 30.0], RED);
        timeline(vec![vec![upper], vec![lower], vec![bridge]])
    };
    let segment = MediaSegment::new(Material::Montage(Arc::new(montage)), MediaTime::ZERO);
    let body = clip(1, VisualContent::Media(segment), VisualStyle::default());
    let pins = pinned([
        Pin::at([-55.0, 0.0]),
        Pin::at([-20.0, -10.0]),
        moved([55.0, 10.0], [40.0, 45.0]),
    ]);
    let pixels = shoot(on_pins(body, pins));
    assert_eq!(point(&pixels, [40.0, 45.0]), SEEN_GREEN);
    for x in [-30.0, 0.0, 30.0] {
        assert_eq!(point(&pixels, [x, -10.0]), SEEN_RED, "верхняя у {x}");
    }
}

/// Поворот и размер одной булавки действуют вокруг неё.
#[test]
fn a_pin_turns_and_grows_the_picture() {
    let strip = || plate(1, [0.0; 2], [60.0, 8.0], RED);
    let turned = Pin {
        turn_degrees: 90.0,
        ..Pin::at([0.0; 2])
    };
    let pixels = shoot(on_pins(strip(), pinned([turned])));
    assert_eq!(point(&pixels, [0.0, 25.0]), SEEN_RED);
    assert_eq!(point(&pixels, [25.0, 0.0]), BLACK);
    let larger = Pin {
        size: 2.0,
        ..Pin::at([0.0; 2])
    };
    let pixels = shoot(on_pins(strip(), pinned([larger])));
    assert_eq!(point(&pixels, [55.0, 0.0]), SEEN_RED);
    assert_eq!(point(&pixels, [0.0, 5.0]), SEEN_RED);
}

/// Клип крупнее, повёрнут и сдвинут: булавка по-прежнему уводит свою точку туда, куда велели.
#[test]
fn pins_ride_with_the_clip() {
    let mut square = plate(1, [0.0; 2], [20.0, 20.0], RED);
    square.style = Arc::new(FixedStyle(
        VisualStyle {
            scale_x: 2.0,
            scale_y: 2.0,
            rotation_degrees: 90.0,
            offset_x: 10.0,
            ..VisualStyle::default()
        },
        1.0,
    ));
    let pins = pinned([moved([0.0; 2], [20.0, 0.0])]);
    let pixels = shoot(on_pins(square, pins));
    // Двадцать вправо у клипа — это сорок вниз на экране.
    assert_eq!(point(&pixels, [10.0, 40.0]), SEEN_RED);
    assert_eq!(point(&pixels, [10.0, 0.0]), BLACK);
}

/// Булавка едет, и картинка за ней смазана, как любой другой слой.
#[test]
fn a_moving_pin_leaves_a_blur() {
    let mut square = plate(1, [0.0; 2], [20.0, 20.0], [1.0; 4]);
    square.pins = Some(Arc::new(Sliding(60.0 * 10.0)));
    square.shutter = Some(LayerShutter {
        share: 1.0,
        most_samples: 64,
    });
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut montage = timeline(vec![vec![square]]);
    montage.frame_rate.numerator = 30;
    let frame = renderer.render(&montage, seconds(0.1), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    let pixels = read_pixels(&frame);
    let [middle, edge, outside] = [60.0, 70.0, 95.0].map(|x| point(&pixels, [x, 0.0])[0]);
    assert_eq!((middle, outside), (255, 0));
    assert!((100..=230).contains(&edge), "край размыт: {edge}");
}

/// Рука приколота в плече и в кисти, тело — на груди. Кисть уводят на четверть оборота вокруг плеча: рука
/// поворачивается целиком и не худеет, хотя грудь ближе к плечу, чем кисть, а тело стоит.
#[test]
fn a_pin_between_two_parts_is_a_joint() {
    let montage = {
        let body = plate(11, [-70.0, 40.0], [60.0, 120.0], GREEN);
        let arm = plate(12, [20.0, -10.0], [140.0, 20.0], RED);
        timeline(vec![vec![body], vec![arm]])
    };
    let segment = MediaSegment::new(Material::Montage(Arc::new(montage)), MediaTime::ZERO);
    let figure = clip(1, VisualContent::Media(segment), VisualStyle::default());
    let shoulder = [-45.0, -10.0];
    let pins = pinned([
        Pin::at([-70.0, 80.0]),
        Pin::at([-80.0, 0.0]),
        Pin::at(shoulder),
        moved([85.0, -10.0], [-45.0, -140.0]),
    ]);
    let pixels = shoot(on_pins(figure, pins));
    assert_eq!(point(&pixels, [-85.0, 85.0]), SEEN_GREEN, "тело на месте");
    // Середина поднятой руки и почти самые её края.
    for aside in [-7.0, 0.0, 7.0] {
        let seen = point(&pixels, [-45.0 + aside, -75.0]);
        assert_eq!(seen, SEEN_RED, "на {aside} от середины");
    }
    assert_eq!(point(&pixels, [20.0, -10.0]), BLACK, "отсюда рука ушла");
}
