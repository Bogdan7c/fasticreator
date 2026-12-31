//! Фигуры от чисел до готового кадра. Файлов здесь нет, поэтому проверки идут и на программном Vulkan.
#![allow(clippy::unwrap_used)]
use crate::{render::*, test_support::*, timeline::*};
use property::{Gradient, GradientStop};
use std::sync::Arc;

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

fn seen([red, green, blue, _]: [f32; 4]) -> [u8; 3] {
    [red, green, blue].map(|part| (part * 255.0).round() as u8)
}

const BLACK: [u8; 3] = [0, 0, 0];

fn plate(size: [f64; 2], color: [f32; 4]) -> ShapeLook {
    ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size,
        shift: [0.0; 2],
        fill: Some(ShapeInk::Flat(color)),
        line: None,
    }
}

fn outlined(look: ShapeLook, width: f64, side: LineSide, color: [f32; 4]) -> ShapeLook {
    let line = ShapeLine {
        width,
        side,
        ..ShapeLine::default()
    };
    ShapeLook {
        line: Some((line, LineInk::Flat(color))),
        ..look
    }
}

fn shape(look: ShapeLook, style: VisualStyle) -> VisualClip {
    let content = ShapeContent::Constant(Box::new(look));
    clip(1, VisualContent::Shape(content), style)
}

fn draw(clip: VisualClip) -> Pixels {
    shoot(&timeline(vec![vec![clip]]))
}

fn shoot(timeline: &Timeline) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer.render(timeline, seconds(0.5), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Точка кадра от его середины; половинки — серединa пикселя.
fn point(pixels: &Pixels, x: f64, y: f64) -> [u8; 3] {
    let (width, height) = (f64::from(CANVAS.width), f64::from(CANVAS.height));
    pixels.at((x + width / 2.0) / width, (y + height / 2.0) / height)
}

/// Край попадает точно в пиксель: внутри полный цвет, рядом чистый фон.
#[test]
fn a_plate_ends_exactly_where_it_should() {
    let pixels = draw(shape(plate([200.0, 100.0], RED), VisualStyle::default()));
    for (x, y) in [(0.5, 0.5), (99.5, 49.5), (-99.5, -49.5)] {
        assert_color(point(&pixels, x, y), seen(RED));
    }
    for (x, y) in [(100.5, 0.5), (0.5, 50.5), (-100.5, 0.5), (0.5, -50.5)] {
        assert_color(point(&pixels, x, y), BLACK);
    }
    let ring = ShapeLook {
        figure: ShapeFigure::Ellipse {
            hole: 0.5,
            start_degrees: 0.0,
            sweep_degrees: 360.0,
        },
        ..plate([200.0, 200.0], RED)
    };
    let pixels = draw(shape(ring, VisualStyle::default()));
    assert_color(point(&pixels, 0.5, 0.5), BLACK);
    assert_color(point(&pixels, 75.5, 0.5), seen(RED));
    assert_color(point(&pixels, 90.5, 90.5), BLACK);
}

/// Фигура бывает больше кадра и стоит где угодно: картинкой с кадр она бы обрезалась.
#[test]
fn a_shape_larger_than_the_frame_is_whole() {
    let huge = plate([3000.0, 40.0], RED);
    let moved = VisualStyle {
        offset_x: 1150.0,
        ..VisualStyle::default()
    };
    let pixels = draw(shape(huge, moved));
    let left = -f64::from(CANVAS.width) / 2.0 + 0.5;
    assert_color(point(&pixels, left, 0.5), seen(RED));
    assert_color(point(&pixels, 0.5, 0.5), seen(RED));
    let far = ShapeLook {
        shift: [900.0, 0.0],
        ..plate([100.0, 100.0], RED)
    };
    let back = VisualStyle {
        offset_x: -900.0,
        ..VisualStyle::default()
    };
    assert_color(point(&draw(shape(far, back)), 0.5, 0.5), seen(RED));
}

/// Под внутренней обводкой на краю нет каймы цвета заливки, а у наружной нет щели.
#[test]
fn nothing_shows_between_the_fill_and_its_line() {
    // Край посреди пикселя: половину его занимает фигура.
    let half = plate([201.0, 101.0], RED);
    let inside = outlined(half.clone(), 10.0, LineSide::Inside, BLUE);
    let pixels = draw(shape(inside, VisualStyle::default()));
    let edge = point(&pixels, 100.5, 0.5);
    assert!(edge[0] < 6, "красная кайма: {edge:?}");
    assert!((100..156).contains(&edge[2]), "{edge:?}");
    assert_color(point(&pixels, 95.5, 0.5), seen(BLUE));
    assert_color(point(&pixels, 85.5, 0.5), seen(RED));

    let white = outlined(plate([201.0, 101.0], WHITE), 10.0, LineSide::Outside, WHITE);
    let pixels = draw(shape(white, VisualStyle::default()));
    for x in [99.5, 100.5, 101.5] {
        let seam = point(&pixels, x, 0.5);
        assert!(seam[0] > 250, "щель у {x}: {seam:?}");
    }
}

/// Сквозь полупрозрачную обводку видна заливка, которая под ней лежит.
#[test]
fn a_thin_line_lets_its_fill_through() {
    let glass = [0.0, 0.0, 1.0, 0.5];
    let look = outlined(plate([200.0, 100.0], RED), 20.0, LineSide::Inside, glass);
    let pixels = draw(shape(look, VisualStyle::default()));
    assert_color(point(&pixels, 90.5, 0.5), [128, 0, 128]);
    let hollow = ShapeLook {
        fill: None,
        ..outlined(plate([200.0, 100.0], RED), 20.0, LineSide::Inside, BLUE)
    };
    let pixels = draw(shape(hollow, VisualStyle::default()));
    assert_color(point(&pixels, 0.5, 0.5), BLACK);
    assert_color(point(&pixels, 90.5, 0.5), seen(BLUE));
}

/// Клип растянут втрое, а обводка на экране прежняя: об этом просят числом `stretch`.
#[test]
fn a_line_keeps_its_width_on_a_stretched_clip() {
    let mut look = outlined(plate([60.0, 60.0], RED), 12.0, LineSide::Inside, BLUE);
    if let Some((line, _)) = &mut look.line {
        line.stretch = [3.0, 1.0];
    }
    let wide = VisualStyle {
        scale_x: 3.0,
        ..VisualStyle::default()
    };
    let pixels = draw(shape(look, wide));
    assert_color(point(&pixels, 80.5, 0.5), seen(BLUE));
    assert_color(point(&pixels, 76.5, 0.5), seen(RED));
    assert_color(point(&pixels, 0.5, 20.5), seen(BLUE));
    assert_color(point(&pixels, 0.5, 16.5), seen(RED));
}

#[test]
fn a_gradient_starts_and_ends_at_the_edges() {
    let stop = |at, color| GradientStop { at, color };
    let colors = Gradient::new(vec![
        stop(0.0, RED),
        stop(0.5, RED),
        stop(0.5, BLUE),
        stop(1.0, WHITE),
    ])
    .unwrap();
    let ink = |course, angle_degrees| ShapeInk::Gradient {
        colors: colors.clone(),
        course,
        angle_degrees,
    };
    let look = |fill| ShapeLook {
        fill: Some(fill),
        ..plate([200.0, 100.0], RED)
    };
    let across = draw(shape(
        look(ink(GradientCourse::Straight, 0.0)),
        VisualStyle::default(),
    ));
    assert_color(point(&across, -99.5, 0.5), seen(RED));
    assert_color(point(&across, -2.5, 0.5), seen(RED));
    assert_color(point(&across, 2.5, 0.5), [6, 6, 255]);
    assert_color(point(&across, 99.5, 0.5), [254, 254, 255]);
    let down = draw(shape(
        look(ink(GradientCourse::Straight, 90.0)),
        VisualStyle::default(),
    ));
    assert_color(point(&down, 0.5, -49.5), seen(RED));
    assert_color(point(&down, 0.5, 49.5), [252, 252, 255]);
    let round = draw(shape(
        look(ink(GradientCourse::Round, 0.0)),
        VisualStyle::default(),
    ));
    assert_color(point(&round, 0.5, 0.5), seen(RED));
    assert_color(point(&round, 99.5, 0.5), [253, 253, 255]);
}

/// Фигуру приблизили в двадцать раз: край остался краем, а не размытой картинкой.
#[test]
fn an_enlarged_shape_stays_sharp() {
    let near = VisualStyle {
        scale_x: 20.0,
        scale_y: 20.0,
        ..VisualStyle::default()
    };
    let pixels = draw(shape(plate([10.0, 5.0], RED), near));
    assert_color(point(&pixels, 98.5, 0.5), seen(RED));
    assert_color(point(&pixels, 101.5, 0.5), BLACK);
}

/// Размытие выходит далеко за край маленькой фигуры и не обрывается прямоугольником.
#[test]
fn an_effect_has_room_around_a_small_shape() {
    let mut small = shape(plate([40.0, 40.0], WHITE), VisualStyle::default());
    small.effects = Effects::Constant(vec![MaskedEffect {
        effect: effect("gaussian_blur", &[("radius", 40.0)]),
        masks: Vec::new(),
        origin: None,
    }]);
    let pixels = draw(small);
    let far = |x| point(&pixels, x, 0.5)[0];
    assert!(far(40.5) > 8, "размытие не вышло за край: {}", far(40.5));
    assert!(far(40.5) > far(60.5));
}

#[derive(Debug)]
struct Growing;

impl ShapeSource for Growing {
    /// Правый край проезжает за открытый затвор сто пикселей, левый стоит.
    fn look_at(&self, at: Moment<'_>) -> ShapeLook {
        let since = at.at.as_secs_f64() - 0.5;
        let width = 200.0 + since * 100.0 * 30.0 / 0.5;
        ShapeLook {
            shift: [(width - 200.0) / 2.0, 0.0],
            ..plate([width, 60.0], WHITE)
        }
    }
}

/// Столбик, который растёт под музыку, смазан с растущего края и резкий со стоящего.
#[test]
fn a_growing_shape_is_blurred_only_where_it_moves() {
    let content = VisualContent::Shape(ShapeContent::Animated(Arc::new(Growing)));
    let mut bar = clip(1, content, VisualStyle::default());
    bar.shutter = Some(LayerShutter {
        share: 0.5,
        most_samples: MOST_SAMPLES,
    });
    let pixels = draw(bar);
    assert_color(point(&pixels, -98.5, 0.5), seen(WHITE));
    assert_color(point(&pixels, -101.5, 0.5), BLACK);
    let trail: Vec<u8> = [55.5, 80.5, 100.5, 120.5, 145.5]
        .into_iter()
        .map(|x| point(&pixels, x, 0.5)[0])
        .collect();
    assert!(trail.is_sorted_by(|left, right| left > right), "{trail:?}");
}

/// Та же фигура внутри составного клипа выглядит так же.
#[test]
fn a_shape_looks_the_same_inside_a_compound_clip() {
    let look = outlined(plate([120.0, 80.0], RED), 9.0, LineSide::Middle, BLUE);
    let alone = timeline(vec![vec![shape(look, VisualStyle::default())]]);
    let inside = MediaSegment::new(Material::Montage(Arc::new(alone.clone())), MediaTime::ZERO);
    let nested = clip(7, VisualContent::Media(inside), VisualStyle::default());
    let nested = shoot(&timeline(vec![vec![nested]]));
    assert!(likeness(&shoot(&alone), &nested) > 60.0);
}

/// Дуга со стрелкой, цвет вдоль неё меняется от красного к синему.
fn colored_arc(bend: f64) -> ShapeLook {
    let track = ShapeTrack::arc([-120.0, 0.0], [120.0, 0.0], [0.0, bend]);
    let line = ShapeLine {
        width: 12.0,
        ..ShapeLine::default()
    };
    let stop = |at, color| GradientStop { at, color };
    let colors = Gradient::new(vec![stop(0.0, RED), stop(1.0, BLUE)]).unwrap();
    ShapeLook {
        figure: ShapeFigure::Track(track),
        size: [240.0, 1.0],
        fill: None,
        line: Some((line, LineInk::Along(colors))),
        ..plate([0.0; 2], RED)
    }
}

/// Градиент идёт вдоль линии: и на прямой, и на дуге цвет в середине пути — средний.
#[test]
fn colors_flow_along_the_line() {
    for bend in [0.0, -60.0] {
        let pixels = draw(shape(colored_arc(bend), VisualStyle::default()));
        let [red, _, blue] = point(&pixels, 0.5, bend + 0.5);
        assert!((i32::from(red) - 128).abs() < 12, "{bend}: {red}");
        assert!((i32::from(blue) - 128).abs() < 12, "{bend}: {blue}");
        let start = point(&pixels, -117.5, if bend == 0.0 { 0.5 } else { -5.5 });
        assert!(start[0] > 230 && start[2] < 25, "{bend}: {start:?}");
        let end = point(&pixels, 117.5, if bend == 0.0 { 0.5 } else { -5.5 });
        assert!(end[2] > 230 && end[0] < 25, "{bend}: {end:?}");
    }
}

/// Стрелка до видеокарты доходит целиком, а на нуле прорисовки кадр пуст.
#[test]
fn an_arrow_is_drawn_part_by_part() {
    let arrow = |to: f64| {
        let mut look = colored_arc(0.0);
        let Some((line, ink)) = &mut look.line else {
            panic!("линия есть");
        };
        line.tips = [LineTip::None, LineTip::Triangle];
        line.drawn = [0.0, to];
        *ink = LineInk::Flat(WHITE);
        draw(shape(look, VisualStyle::default()))
    };
    let whole = arrow(1.0);
    assert_color(point(&whole, 0.5, 0.5), seen(WHITE));
    assert_color(point(&whole, 82.5, 16.5), seen(WHITE));
    assert_color(point(&whole, 40.5, 16.5), BLACK);
    let half = arrow(0.5);
    assert_color(point(&half, 30.5, 0.5), BLACK);
    assert_color(point(&half, -37.5, 16.5), seen(WHITE));
    let nothing = arrow(0.0);
    assert_color(point(&nothing, -119.5, 0.5), BLACK);
}

/// Неподвижный контур считают один раз: ни новый цвет, ни новое место, ни прозрачность его не меняют.
/// А новый размер — меняет, и старый контур при этом забыт.
#[test]
fn a_still_outline_is_traced_once() {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut draw = |looks: Vec<(ShapeLook, f64)>| {
        let clips = looks.into_iter().map(|(look, offset_x)| {
            let style = VisualStyle {
                offset_x,
                ..VisualStyle::default()
            };
            vec![shape(look, style)]
        });
        let scene = timeline(clips.collect());
        renderer.render(&scene, seconds(0.5), CANVAS).unwrap();
        renderer.outlines.traced
    };
    let two = |color| {
        let plate = |side| plate([side, 40.0], color);
        vec![(plate(80.0), -20.0), (plate(60.0), 30.0)]
    };
    assert_eq!(draw(two(RED)), 2);
    assert_eq!(draw(two(RED)), 2);
    assert_eq!(draw(two(BLUE)), 2, "другой цвет");
    let mut moved = two(BLUE);
    moved[1].1 = -35.0;
    moved.reverse();
    assert_eq!(draw(moved), 2, "другое место и порядок");
    let grown = plate([90.0, 40.0], RED);
    assert_eq!(draw(vec![(grown, 0.0)]), 3);
    assert_eq!(draw(two(RED)), 5, "ненужное забыто");
}

/// Сколько стоят сто фигур в кадре 1080p. Запускать без проверки Vulkan: `FASTICREATOR_GPU_CHECK=0`.
#[test]
#[ignore = "замер скорости"]
fn price_of_a_hundred_shapes() {
    let size = PixelSize {
        width: 1920,
        height: 1080,
    };
    for count in [1_usize, 100] {
        let star = |index: usize| {
            let look = ShapeLook {
                figure: ShapeFigure::Star {
                    tips: 5,
                    waist: 0.45,
                    tip_rounding: 8.0,
                    notch_rounding: 4.0,
                },
                ..outlined(plate([260.0; 2], RED), 8.0, LineSide::Middle, WHITE)
            };
            let style = VisualStyle {
                offset_x: (index % 13) as f64 * 130.0 - 800.0,
                offset_y: (index / 13) as f64 * 110.0 - 400.0,
                ..VisualStyle::default()
            };
            vec![shape(look, style)]
        };
        let mut scene = timeline((0..count).map(star).collect());
        scene.canvas = size;
        scene.material_frame = scene.canvas;
        let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
        let mut took = Vec::new();
        for _ in 0..12 {
            let start = std::time::Instant::now();
            let frame = renderer.render(&scene, seconds(0.5), size).unwrap();
            let sent = start.elapsed();
            read_pixels(&frame);
            took.push((start.elapsed(), sent));
        }
        took.sort();
        println!("{count}: {:?}", took[6]);
    }
}
