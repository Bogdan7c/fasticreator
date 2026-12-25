//! Детали графики, которые клип снаружи перекрашивает и рисует по частям. Файлов здесь нет, поэтому всё
//! идёт и на программном Vulkan.
use super::*;
use crate::{test_support::*, timeline::*};
use std::{collections::BTreeMap, sync::Arc};

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const LEFT: u64 = 1;
const RIGHT: u64 = 2;

/// Ответ снаружи, один на всё время.
#[derive(Debug)]
struct Fixed(PartsLook);

impl PartsSource for Fixed {
    fn parts_at(&self, _: crate::timeline::Moment<'_>) -> PartsLook {
        self.0.clone()
    }
}

/// Красный квадрат в четверть ширины кадра.
fn square(id: u64, side: f64) -> VisualClip {
    let size = f64::from(CANVAS.width) / 4.0;
    let look = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size: [size, size],
        shift: [side * size, 0.0],
        fill: Some(ShapeInk::Flat(RED)),
        line: None,
    };
    let content = VisualContent::Shape(ShapeContent::Constant(Box::new(look)));
    clip(id, content, VisualStyle::default())
}

/// Середины левого и правого квадрата.
const PLACES: [f64; 2] = [0.25, 0.75];

fn graphic(id: u64, inside: Vec<Vec<VisualClip>>, parts: PartsLook) -> VisualClip {
    let mut inner = timeline(inside);
    inner.duration = seconds(2.0);
    let mut segment = MediaSegment::new(Material::Montage(Arc::new(inner)), MediaTime::ZERO);
    segment.parts = Some(Arc::new(Fixed(parts)));
    clip(id, VisualContent::Media(segment), VisualStyle::default())
}

fn squares() -> Vec<Vec<VisualClip>> {
    vec![vec![square(LEFT, -1.0)], vec![square(RIGHT, 1.0)]]
}

fn shoot(clip: VisualClip) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline(vec![vec![clip]]), seconds(0.5), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn colors(pixels: &Pixels) -> [[u8; 3]; 2] {
    PLACES.map(|across| pixels.at(across, 0.5))
}

fn repaint(from: [u8; 3], to: [f32; 4]) -> PartsLook {
    PartsLook {
        repaints: vec![Repaint { from, to }],
        ..PartsLook::default()
    }
}

/// Цвет меняется у всех деталей сразу, а чужой не трогают.
#[test]
fn a_repaint_changes_every_part_of_that_color() {
    let green = repaint([255, 0, 0], [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(
        colors(&shoot(graphic(9, squares(), green))),
        [[0, 255, 0]; 2]
    );
    let other = repaint([254, 0, 0], [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(
        colors(&shoot(graphic(9, squares(), other))),
        [[255, 0, 0]; 2]
    );
}

/// Графика внутри графики: сначала красит внутренняя, потом внешняя.
#[test]
fn an_outer_repaint_sees_the_inner_one() {
    let inner = graphic(5, squares(), repaint([255, 0, 0], [0.0, 1.0, 0.0, 1.0]));
    let blue = repaint([0, 255, 0], [0.0, 0.0, 1.0, 1.0]);
    let pixels = shoot(graphic(9, vec![vec![inner]], blue));
    assert_eq!(colors(&pixels), [[0, 0, 255]; 2]);
}

/// Одна деталь нарисована линией, вторая ещё не начата.
#[test]
fn parts_are_sketched_one_by_one() {
    let sketch = |line: f64| Sketch {
        line,
        fill: 0.0,
        pen: Some(12.0),
        passed: line * 0.6,
    };
    let parts = PartsLook {
        sketches: BTreeMap::from([(LEFT, sketch(1.0)), (RIGHT, sketch(0.0))]),
        ..PartsLook::default()
    };
    let pixels = shoot(graphic(9, squares(), parts));
    assert_eq!(colors(&pixels), [[0; 3]; 2], "заливки ещё нет");
    // Левый край левого квадрата — на восьмой доле кадра; линия лежит внутри него.
    let inside = 4.0 / f64::from(CANVAS.width);
    assert!(pixels.at(0.125 + inside, 0.5)[0] > 200, "линия есть");
    assert!(pixels.at(0.625 + inside, 0.5)[0] < 20, "вторая не начата");
}

/// Прорисовка внешней графики достаётся всему, что лежит во вложенной.
#[test]
fn a_nested_graphic_is_one_part() {
    let half = Sketch {
        fill: 0.5,
        ..Sketch::WHOLE
    };
    let inner = graphic(5, squares(), PartsLook::default());
    let parts = PartsLook {
        sketches: BTreeMap::from([(5, half)]),
        ..PartsLook::default()
    };
    let pixels = shoot(graphic(9, vec![vec![inner]], parts));
    for [red, green, blue] in colors(&pixels) {
        assert!(
            (120..=136).contains(&red) && green == 0 && blue == 0,
            "{red}"
        );
    }
}

/// Стоит там, куда показывают часы монтажа снаружи: за секунду проходит половину кадра.
#[derive(Debug)]
struct ByOuterClock;

impl StyleSource for ByOuterClock {
    fn visual_at(&self, at: Moment<'_>) -> VisualStyle {
        let outside = at.outside().map_or(0.0, |outer| outer.at.as_secs_f64());
        VisualStyle {
            offset_x: outside * f64::from(CANVAS.width) / 2.0,
            ..VisualStyle::default()
        }
    }

    fn gain_at(&self, _: MediaTime) -> f32 {
        1.0
    }
}

/// Содержимое графики стоит на одном кадре, а то, что у детали меняют снаружи, продолжает идти.
#[test]
fn a_part_knows_the_time_outside_even_when_its_own_stands() {
    let mut part = square(LEFT, -1.0);
    part.style = Arc::new(ByOuterClock);
    let mut clip = graphic(9, vec![vec![part]], PartsLook::default());
    let VisualContent::Media(segment) = &mut clip.content else {
        panic!("графика — это монтаж в клипе")
    };
    segment.pace = steady(0);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let montage = timeline(vec![vec![clip]]);
    let mut seen = |at: f64| {
        let frame = renderer.render(&montage, seconds(at), CANVAS).unwrap();
        colors(&read_pixels(&frame)).map(|color| color == [255, 0, 0])
    };
    assert_eq!(seen(0.0), [true, false]);
    assert_eq!(seen(1.0), [false, true]);
}
