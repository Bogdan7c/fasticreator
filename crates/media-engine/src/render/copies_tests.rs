//! Копии до самого кадра. Файлов здесь нет, поэтому проверки идут и на программном Vulkan.
#![allow(clippy::unwrap_used)]
use crate::{render::*, test_support::*, timeline::*};
use std::sync::Arc;

const BLACK: [u8; 3] = [0, 0, 0];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const SEEN_RED: [u8; 3] = [255, 0, 0];

#[derive(Debug)]
struct Fixed(CopiesLook);

impl CopiesSource for Fixed {
    fn copies_at(&self, _: Moment<'_>) -> CopiesLook {
        self.0.clone()
    }
}

/// Стена едет вправо со временем, а сам клип стоит.
#[derive(Debug)]
struct Sliding(CopiesLook, f64);

impl CopiesSource for Sliding {
    fn copies_at(&self, at: Moment<'_>) -> CopiesLook {
        let mut look = self.0.clone();
        look.each.offset[0] += at.at.as_secs_f64() * self.1;
        look
    }
}

fn grid(count: u32, columns: u32, spacing: [f64; 2]) -> CopiesLook {
    CopiesLook {
        count,
        arrangement: Arrangement::Grid { columns, spacing },
        each: CopyLook::PLAIN,
        next: CopyLook::PLAIN,
        scatter: CopyScatter::default(),
        formulas: CopyFormulas::default(),
        waves: Vec::new(),
        zones: Vec::new(),
    }
}

fn plate(size: [f64; 2], color: [f32; 4]) -> VisualClip {
    let look = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size,
        shift: [0.0; 2],
        fill: Some(ShapeInk::Flat(color)),
        line: None,
    };
    let content = VisualContent::Shape(ShapeContent::Constant(Box::new(look)));
    clip(1, content, VisualStyle::default())
}

fn copied(mut clip: VisualClip, look: CopiesLook) -> VisualClip {
    clip.copies = Some(Arc::new(Fixed(look)));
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

fn red_dots(pixels: &Pixels) -> usize {
    let (width, height) = (CANVAS.width as i32, CANVAS.height as i32);
    let dots = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    dots.filter(|(x, y)| {
        let at = [f64::from(x - width / 2), f64::from(y - height / 2)];
        point(pixels, at)[0] > 127
    })
    .count()
}

#[test]
fn grid_repeats_the_picture_around_the_middle() {
    let pixels = shoot(copied(plate([10.0; 2], RED), grid(6, 3, [40.0, 30.0])));
    for x in [-40.0, 0.0, 40.0] {
        for y in [-15.0, 15.0] {
            assert_eq!(point(&pixels, [x, y]), SEEN_RED, "{x} {y}");
        }
        assert_eq!(point(&pixels, [x, 0.0]), BLACK, "между строками пусто");
    }
    assert_eq!(red_dots(&pixels), 6 * 100);
}

#[test]
fn one_copy_is_the_same_clip() {
    let alone = shoot(plate([31.0, 17.0], RED));
    let copy = shoot(copied(plate([31.0, 17.0], RED), grid(1, 1, [40.0, 30.0])));
    assert_eq!(red_dots(&alone), red_dots(&copy));
    let nothing = shoot(copied(plate([31.0, 17.0], RED), grid(0, 1, [40.0; 2])));
    assert_eq!(red_dots(&nothing), 0);
}

/// Каждой ручкой копии ведёт формула: волна по номеру, чужая ручка с опозданием и случайный размер.
fn led_by_formulas() -> CopiesLook {
    use formula::{Formula, Input, Kind, Reference, Repeats, Version, Words};
    let lead = Reference {
        name: "Lead",
        kind: Kind::Number,
    };
    let told = |text: &str, own, limits, unit| {
        let words = Words {
            own,
            references: &[lead],
            repeats: Repeats::PerCopy,
        };
        let formula = Formula::new(text, &words, Version::CURRENT).unwrap();
        let lanes = formula.inputs().iter().map(|input| match input {
            Input::Index => CopyLane::Index,
            Input::Count => CopyLane::Count,
            Input::Time => CopyLane::Same(1.5),
            Input::Seed => CopyLane::Same(3.0),
            _ => CopyLane::Same(2.0),
        });
        let lanes = lanes.collect();
        // Чужая ручка растёт на сорок в секунду, а до начала клипа стоит на нуле.
        let grows = (0..=60).map(|step| (step as f32 * 0.1 - 2.0).max(0.0) * 40.0);
        let course = CopyCourse {
            from: -2.0,
            step: 0.1,
            samples: grows.collect(),
        };
        let courses = vec![course; formula.other_moments().len()];
        Some(CopyFormula {
            courses,
            formula: Arc::new(formula),
            lanes,
            limits,
            unit,
        })
    };
    let wide = [-500.0, 500.0];
    CopiesLook {
        formulas: CopyFormulas {
            offset: told("vec2(0, sin(index * 0.8) * 12)", Kind::Vector(2), wide, 1.0),
            turn: told("Lead.at(time - index * 0.17)", Kind::Number, wide, 1.0),
            size: told("70 + rand(index) * 60", Kind::Number, [0.0, 200.0], 0.01),
            opacity: told("100", Kind::Number, [0.0, 100.0], 0.01),
        },
        ..grid(12, 4, [38.0, 40.0])
    }
}

/// Где копия стоит по счёту процессора, там видеокарта её и нарисовала, и больше нигде.
#[test]
fn card_and_processor_place_copies_alike() {
    let circle = |arc_degrees, turns_along| Arrangement::Circle {
        radius: 55.0,
        start_degrees: 20.0,
        arc_degrees,
        turns_along,
    };
    let looks = [
        CopiesLook {
            arrangement: circle(360.0, true),
            ..grid(9, 1, [0.0; 2])
        },
        CopiesLook {
            arrangement: circle(-180.0, false),
            ..grid(7, 1, [0.0; 2])
        },
        CopiesLook {
            each: CopyLook {
                offset: [-3.0, 4.0],
                turn_degrees: 30.0,
                ..CopyLook::PLAIN
            },
            next: CopyLook {
                offset: [1.5, -1.0],
                turn_degrees: 11.0,
                size: 0.97,
                opacity: 1.0,
            },
            ..grid(15, 5, [33.0, 30.0])
        },
        CopiesLook {
            scatter: CopyScatter {
                offset: [7.0, 5.0],
                turn_degrees: 90.0,
                size: 0.3,
                opacity: 0.0,
                seed: 7.0,
            },
            ..grid(12, 4, [38.0, 34.0])
        },
        // Делить на три видеокарта умеет не точно: копия с начала ряда не должна уехать за его конец.
        grid(9, 3, [40.0, 30.0]),
        grid(18, 6, [26.0, 30.0]),
        grid(35, 7, [22.0, 20.0]),
    ];
    for look in looks
        .into_iter()
        .chain([led_by_formulas()])
        .chain(led_by_shapes())
        .chain(in_turn())
        .chain(in_zones())
    {
        let pixels = shoot(copied(plate([12.0, 6.0], RED), look.clone()));
        let mut area = 0.0;
        for index in 0..look.count() {
            let copy = look.copy(index);
            if copy.opacity == 0.0 {
                // Копия вне фигуры есть только по счёту.
                continue;
            }
            area += 12.0 * 6.0 * copy.size * copy.size;
            // Почти у самых углов: по ним видны и место, и поворот, и размер.
            for corner in [
                [0.0, 0.0],
                [4.2, 1.4],
                [-4.2, 1.4],
                [4.2, -1.4],
                [-4.2, -1.4],
            ] {
                let at = copy.place(corner);
                let seen = point(&pixels, at.map(|side| side - 0.5));
                assert!(seen[0] > 200, "{look:?}: копия {index} в {at:?}: {seen:?}");
            }
        }
        let dots = red_dots(&pixels) as f64;
        assert!(
            (dots - area).abs() < area * 0.06,
            "{dots} вместо {area}: {look:?}"
        );
    }
}

/// Все порядки очереди: копии подпрыгивают, поворачиваются и уменьшаются одна за другой.
fn in_turn() -> Vec<CopiesLook> {
    let poses: Vec<CopyLook> = (0..33)
        .map(|step| {
            let share = f64::from(step) / 32.0;
            CopyLook {
                offset: [6.0 * share, 8.0 * (share * 6.0).sin()],
                turn_degrees: 40.0 * share,
                size: 1.0 - 0.25 * share,
                opacity: 1.0,
            }
        })
        .collect();
    let wave = |order| CopyWave {
        order,
        poses: poses.clone().into(),
    };
    let orders = [
        CopyOrder::Forward,
        CopyOrder::Backward,
        CopyOrder::FromCenter,
        CopyOrder::ToCenter,
        CopyOrder::Random,
        CopyOrder::LeftToRight,
        CopyOrder::TopToBottom,
    ];
    let wall = || grid(15, 5, [40.0, 38.0]);
    let mut looks: Vec<CopiesLook> = orders
        .into_iter()
        .map(|order| CopiesLook {
            waves: vec![wave(order)],
            ..wall()
        })
        .collect();
    // Цепочка расходится от среднего номера, а две волны складываются.
    looks.push(CopiesLook {
        arrangement: Arrangement::Circle {
            radius: 60.0,
            start_degrees: 0.0,
            arc_degrees: 360.0,
            turns_along: false,
        },
        waves: vec![wave(CopyOrder::FromCenter), wave(CopyOrder::Random)],
        ..grid(9, 1, [0.0; 2])
    });
    looks
}

/// «От центра» — по расстоянию на картинке: у сетки углы идут последними, соседи середины — раньше них, а
/// равноудалённые копии движутся вместе.
#[test]
fn the_wave_starts_from_the_real_middle() {
    let poses: Vec<CopyLook> = [0.0, 1.0]
        .map(|opacity| CopyLook {
            opacity,
            ..CopyLook::PLAIN
        })
        .into();
    let wall = CopiesLook {
        waves: vec![CopyWave {
            order: CopyOrder::FromCenter,
            poses: poses.into(),
        }],
        ..grid(15, 5, [30.0, 30.0])
    };
    let turn = |index: u32| wall.copy(index).opacity;
    assert_eq!(turn(7), 0.0, "середина");
    let corners = [0, 4, 10, 14].map(turn);
    assert!(
        corners.iter().all(|turn| (turn - 1.0).abs() < 1e-9),
        "{corners:?}"
    );
    assert_eq!(turn(6), turn(8));
    assert!(turn(6) < turn(5) && turn(5) < turn(0));
}

fn round_zone(place: [f64; 2], reach: f64) -> CopyZone {
    CopyZone {
        outline: ZoneOutline::Ellipse,
        place,
        reach: [reach; 2],
        soft: 0.6,
        is_outside: false,
        look: CopyLook::PLAIN,
        paint: [0.0; 4],
    }
}

/// Круг, прямоугольник снаружи и обе зоны сразу; рядом с ними идёт волна и стоит разброс.
fn in_zones() -> Vec<CopiesLook> {
    let round = CopyZone {
        look: CopyLook {
            offset: [5.0, -4.0],
            turn_degrees: 35.0,
            size: 1.3,
            opacity: 1.0,
        },
        ..round_zone([30.0, -20.0], 70.0)
    };
    let around = CopyZone {
        outline: ZoneOutline::Box,
        reach: [60.0, 40.0],
        soft: 0.0,
        is_outside: true,
        look: CopyLook {
            size: 0.7,
            ..CopyLook::PLAIN
        },
        ..round
    };
    let wall = || grid(15, 5, [40.0, 38.0]);
    let mut scattered = CopiesLook {
        zones: vec![round, around],
        ..wall()
    };
    scattered.scatter.offset = [6.0, 6.0];
    scattered.waves.clone_from(&in_turn()[2].waves);
    vec![
        CopiesLook {
            zones: vec![round],
            ..wall()
        },
        CopiesLook {
            zones: vec![around],
            ..wall()
        },
        scattered,
    ]
}

/// Мягкий край затухает от своей границы до края зоны, резкий обрывается, а перевёрнутая зона действует там,
/// где обычная нет.
#[test]
fn a_zone_fades_towards_its_edge() {
    let soft = round_zone([100.0, 0.0], 50.0);
    let strength = |zone: &CopyZone, away: f64| zone.strength([100.0 + away, 0.0]);
    assert_eq!(strength(&soft, 19.0), 1.0);
    assert!((strength(&soft, 35.0) - 0.5).abs() < 1e-9);
    assert_eq!(strength(&soft, 50.0), 0.0);
    let sharp = CopyZone { soft: 0.0, ..soft };
    assert_eq!([49.0, 51.0].map(|away| strength(&sharp, away)), [1.0, 0.0]);
    let outside = CopyZone {
        is_outside: true,
        ..soft
    };
    assert_eq!([0.0, 90.0].map(|away| strength(&outside, away)), [0.0, 1.0]);
    // Зона нулевого размера — опечатка или начало анимации, а не деление на ноль.
    let point = CopyZone {
        reach: [0.0; 2],
        ..soft
    };
    assert_eq!([0.0, 1.0].map(|away| strength(&point, away)), [1.0, 0.0]);
}

/// Краска зоны на экране ровно такая, как заливка фигуры тем же цветом, а копии вне зоны прежние.
#[test]
fn a_zone_paints_its_copies() {
    let paint = [0.1, 0.55, 0.9, 1.0];
    let wall = |zones| CopiesLook {
        zones,
        ..grid(3, 3, [60.0, 0.0])
    };
    let plain = shoot(copied(plate([30.0, 30.0], paint), wall(Vec::new())));
    let zone = CopyZone {
        paint,
        ..round_zone([0.0; 2], 40.0)
    };
    let painted = shoot(copied(plate([30.0, 30.0], RED), wall(vec![zone])));
    let wanted = point(&plain, [0.0; 2]);
    let found = point(&painted, [0.0; 2]);
    let near = wanted
        .iter()
        .zip(found)
        .all(|(one, other)| one.abs_diff(other) <= 1);
    assert!(near, "{found:?} вместо {wanted:?}");
    assert_eq!(point(&painted, [60.0, 0.0]), SEEN_RED);
    assert_eq!(point(&painted, [30.0, 0.0]), BLACK, "между копиями пусто");
}

/// Копии вдоль ломаной, вокруг квадрата и внутри треугольника с дыркой.
fn led_by_shapes() -> Vec<CopiesLook> {
    let ring = |points: &[[f32; 2]]| -> Vec<[f32; 4]> {
        let next = points.iter().cycle().skip(1);
        points
            .iter()
            .zip(next)
            .map(|(one, other)| [one[0], one[1], other[0], other[1]])
            .collect()
    };
    let along = |segments, slide, count| CopiesLook {
        arrangement: Arrangement::Along {
            guide: Arc::new(Guide::new(segments).unwrap()),
            slide,
            turns_along: true,
        },
        ..grid(count, 1, [0.0; 2])
    };
    let open = vec![
        [-90.0, 40.0, -20.0, -40.0],
        [-20.0, -40.0, 30.0, 10.0],
        [30.0, 10.0, 95.0, 10.0],
    ];
    let square = ring(&[[-50.0, -40.0], [50.0, -40.0], [50.0, 40.0], [-50.0, 40.0]]);
    // Середина приходится на целую точку: иначе края копий легли бы ровно между точками кадра.
    let mut holed = ring(&[[-110.0, 71.0], [0.0, -75.0], [110.0, 71.0]]);
    holed.extend(ring(&[
        [-20.0, 10.0],
        [-20.0, 45.0],
        [20.0, 45.0],
        [20.0, 10.0],
    ]));
    let inside = Arrangement::inside(Arc::new(Guide::new(holed).unwrap()), [24.0, 18.0]);
    vec![
        along(open, 0.0, 6),
        along(square, 0.13, 7),
        CopiesLook {
            count: inside.usual_count(),
            arrangement: inside,
            ..grid(1, 1, [0.0; 2])
        },
    ]
}

/// Копии внутри фигуры не выходят за её край и не попадают в дырку, а на открытой линии первая стоит в
/// начале и последняя в конце.
#[test]
fn copies_follow_the_shape() {
    let [open, _, inside] = led_by_shapes().try_into().unwrap();
    assert_eq!(open.copy(0).offset, [-90.0, 40.0]);
    assert_eq!(open.copy(5).offset, [95.0, 10.0]);
    assert_eq!(
        open.copy(5).turn_degrees,
        0.0,
        "последний отрезок лежит прямо"
    );
    let seen = (0..inside.count()).map(|index| inside.copy(index));
    let seen: Vec<_> = seen.filter(|copy| copy.opacity > 0.0).collect();
    assert!(seen.len() > 10, "{}", seen.len());
    assert!(seen.len() < inside.count() as usize, "сетка шире фигуры");
    let in_the_hole = |[x, y]: [f64; 2]| x.abs() < 20.0 && (10.0..45.0).contains(&y);
    assert!(seen.iter().all(|copy| !in_the_hole(copy.offset)));
    assert!(Guide::new(Vec::new()).is_none());
    assert!(
        Guide::new(vec![[1.0, 1.0, 1.0, 1.0]]).is_none(),
        "линия без длины"
    );
}

/// Даже среди сотен тысяч мелких копий находятся крайние: рамка доходит до каждого угла фигуры.
#[test]
fn the_edge_of_a_filled_shape_is_found_among_many() {
    let corners = [
        [0.0_f32, -300.0],
        [350.0, -90.0],
        [260.0, 280.0],
        [-310.0, 120.0],
    ];
    let next = corners.iter().cycle().skip(1);
    let segments = corners.iter().zip(next);
    let segments = segments.map(|(one, other)| [one[0], one[1], other[0], other[1]]);
    let guide = Arc::new(Guide::new(segments.collect()).unwrap());
    let inside = Arrangement::inside(guide, [1.2, 1.2]);
    let wall = CopiesLook {
        count: inside.usual_count(),
        arrangement: inside,
        ..grid(1, 1, [0.0; 2])
    };
    assert!(wall.count() > 250_000);
    let found = wall.outposts();
    assert!(found.len() < 130, "{}", found.len());
    let places = found.into_iter().map(|index| wall.copy(index).offset);
    let bounds = places.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |known, [x, y]| {
        let [left, top, right, bottom] = known;
        [left.min(x), top.min(y), right.max(x), bottom.max(y)]
    });
    for (seen, corner) in bounds.into_iter().zip([-310.0, -300.0, 350.0, 280.0]) {
        assert!((seen - corner).abs() < 8.0, "{seen} и {corner}");
    }
}

/// Последняя копия стоит в конце линии при любом их числе: неточное деление не перебрасывает её в начало.
#[test]
fn the_last_copy_stays_at_the_end_of_the_line() {
    let line = Arc::new(Guide::new(vec![[-100.0, 0.0, 100.0, 0.0]]).unwrap());
    for count in 2..60 {
        let look = CopiesLook {
            arrangement: Arrangement::Along {
                guide: Arc::clone(&line),
                slide: 0.0,
                turns_along: false,
            },
            ..grid(count, 1, [0.0; 2])
        };
        let pixels = shoot(copied(plate([2.0, 6.0], RED), look));
        let seen = point(&pixels, [99.5, -0.5]);
        assert!(seen[0] > 200, "{count} копий: {seen:?}");
    }
}

/// Пределы ручки действуют и на формулу: копия не вырастает во весь мир от опечатки.
#[test]
fn formula_stays_within_the_limits_of_its_knob() {
    let look = led_by_formulas();
    let turns = (0..12).map(|index| look.copy(index).turn_degrees);
    let turns: Vec<f64> = turns.collect();
    assert!((turns[0] - 60.0).abs() < 1e-3, "{turns:?}");
    assert!((turns[3] - (1.5 - 0.51) * 40.0).abs() < 1e-2, "{turns:?}");
    assert_eq!(turns[11], 0.0, "до начала чужая ручка стояла");
    let mut wild = look;
    if let Some(size) = &mut wild.formulas.size {
        size.limits = [0.0, 80.0];
    }
    assert!((0..12).all(|index| wild.copy(index).size <= 0.8 + 1e-6));
}

#[test]
fn each_next_copy_fades_and_shrinks() {
    let look = CopiesLook {
        next: CopyLook {
            size: 0.5,
            opacity: 0.5,
            ..CopyLook::PLAIN
        },
        ..grid(3, 3, [50.0, 0.0])
    };
    let pixels = shoot(copied(plate([20.0; 2], RED), look));
    let level = |x: f64| point(&pixels, [x, 0.0])[0];
    assert_eq!(level(-50.0), 255);
    assert!((120..136).contains(&level(0.0)), "{}", level(0.0));
    assert!((56..72).contains(&level(50.0)), "{}", level(50.0));
    assert_eq!(level(-42.0), 255);
    assert_eq!(level(8.0), 0, "вторая вдвое меньше");
}

/// Прозрачность клипа — прозрачность всей стены: там, где копии перекрылись, она не плотнее.
#[test]
fn clip_opacity_covers_the_wall_as_a_whole() {
    let mut wall = copied(plate([20.0; 2], RED), grid(2, 2, [10.0, 0.0]));
    let style = VisualStyle {
        opacity: 0.5,
        ..VisualStyle::default()
    };
    wall.style = Arc::new(FixedStyle(style, 1.0));
    let pixels = shoot(wall);
    assert_eq!(point(&pixels, [0.0, 0.0]), point(&pixels, [-12.0, 0.0]));
}

/// Масштаб и поворот клипа — у всей стены вместе с промежутками.
#[test]
fn clip_transform_moves_the_whole_wall() {
    let mut wall = copied(plate([10.0; 2], RED), grid(2, 2, [40.0, 0.0]));
    let style = VisualStyle {
        rotation_degrees: 90.0,
        scale_x: 1.5,
        scale_y: 1.5,
        ..VisualStyle::default()
    };
    wall.style = Arc::new(FixedStyle(style, 1.0));
    let pixels = shoot(wall);
    assert_eq!(point(&pixels, [0.0, 30.0]), SEEN_RED);
    assert_eq!(point(&pixels, [0.0, -30.0]), SEEN_RED);
    assert_eq!(point(&pixels, [30.0, 0.0]), BLACK);
}

/// Большая копия мелкой фигуры остаётся чёткой: её край не шире пикселя.
#[test]
fn large_copy_keeps_a_sharp_edge() {
    let look = CopiesLook {
        each: CopyLook {
            size: 8.0,
            ..CopyLook::PLAIN
        },
        ..grid(1, 1, [0.0; 2])
    };
    let pixels = shoot(copied(plate([8.0; 2], RED), look));
    assert_eq!(point(&pixels, [30.0, 0.0]), SEEN_RED);
    assert_eq!(point(&pixels, [33.0, 0.0]), BLACK);
}

#[test]
fn moving_wall_is_blurred() {
    let slide = |shutter| {
        let mut wall = plate([10.0; 2], RED);
        wall.copies = Some(Arc::new(Sliding(grid(2, 2, [80.0, 0.0]), 600.0)));
        wall.shutter = shutter;
        wall
    };
    let shutter = LayerShutter {
        share: 1.0,
        most_samples: 32,
    };
    let (sharp, blurred) = (shoot(slide(None)), shoot(slide(Some(shutter))));
    let reddest = |pixels: &Pixels| {
        let row = -(CANVAS.width as i32) / 2..CANVAS.width as i32 / 2;
        row.filter(|x| point(pixels, [f64::from(*x), 0.0])[0] > 10)
            .count()
    };
    assert!(
        reddest(&blurred) > reddest(&sharp) + 10,
        "{} против {}",
        reddest(&blurred),
        reddest(&sharp)
    );
}

#[test]
fn a_few_copies_tell_where_the_wall_ends() {
    let look = grid(10_007, 100, [3.0, 3.0]);
    let outposts = look.outposts();
    assert!(outposts.len() < 128, "{}", outposts.len());
    let reach = |indices: &mut dyn Iterator<Item = u32>| {
        indices.fold([0.0f64; 2], |reach, index| {
            let [x, y] = look.copy(index).offset;
            [reach[0].max(x.abs()), reach[1].max(y.abs())]
        })
    };
    let few = reach(&mut outposts.into_iter());
    assert_eq!(few, reach(&mut (0..look.count())));
    assert_eq!(grid(0, 1, [0.0; 2]).outposts(), Vec::<u32>::new());
}

/// Своя маска клипа режет картинку до копирования: у каждой копии видна та же половина.
#[test]
fn own_mask_is_repeated_with_the_picture() {
    let half = Mask {
        shape: MaskShape::Rectangle {
            size: [20.0, 40.0],
            roundness: 0.0,
        },
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [10.0, 0.0],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    };
    let mut wall = copied(plate([20.0; 2], RED), grid(3, 3, [60.0, 0.0]));
    wall.masks = Effects::Constant(vec![half]);
    let pixels = shoot(wall);
    for middle in [-60.0, 0.0, 60.0] {
        assert_eq!(point(&pixels, [middle + 5.0, 0.0]), SEEN_RED, "{middle}");
        assert_eq!(point(&pixels, [middle - 5.0, 0.0]), BLACK, "{middle}");
    }
}

#[derive(Debug)]
struct Pulled;

impl PinsSource for Pulled {
    fn pins_at(&self, _: Moment<'_>) -> Pinned {
        Pinned {
            pins: vec![Pin {
                place: [15.0, 0.0],
                ..Pin::at([0.0; 2])
            }],
            falloff: 2.0,
            mesh: 64,
        }
    }
}

/// Булавка гнёт картинку, и копируется уже согнутая: она вышла за свой прежний край и не обрезана.
#[test]
fn bent_picture_is_repeated() {
    let mut wall = copied(plate([20.0; 2], RED), grid(2, 2, [100.0, 0.0]));
    wall.pins = Some(Arc::new(Pulled));
    let pixels = shoot(wall);
    for middle in [-50.0, 50.0] {
        assert_eq!(point(&pixels, [middle + 23.0, 0.0]), SEEN_RED, "{middle}");
        assert_eq!(point(&pixels, [middle, 0.0]), BLACK, "{middle}");
    }
    assert!((red_dots(&pixels) as i32 - 800).abs() < 50);
}

/// Во что обходятся копии: время подготовки кадра на процессоре и время видеокарты. Запуск:
/// `cargo test --release -p media-engine --lib copies_cost -- --ignored --nocapture`.
#[test]
#[ignore = "замер, а не проверка"]
fn copies_cost() {
    use crate::time::MediaTime;
    use std::time::Instant;
    const FULL: PixelSize = PixelSize {
        width: 1920,
        height: 1080,
    };
    const WARM_UP: u32 = 10;
    const MEASURED: u32 = 120;
    /// Кадры идут в темпе показа. Без него короткие кадры считал бы разогретый процессор, а длинные —
    /// остывший, и числа было бы не сравнить.
    const PACE: std::time::Duration = std::time::Duration::from_micros(16_667);
    /// Сколько процессор действительно работал: сон в ожидании видеокарты сюда не входит.
    fn worked() -> f64 {
        let told = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
        told.split(' ').next().unwrap().parse::<f64>().unwrap() / 1e6
    }
    let gpu = gpu();
    gpu.set_profiling(true);
    let run = |name: &str, side: f64, look: CopiesLook| {
        let wall = timeline(vec![vec![copied(plate([side, side], RED), look)]]);
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        let mut spent = Vec::new();
        let mut before = 0.0;
        for number in 0..WARM_UP + MEASURED {
            let at = MediaTime::from_secs_f64(f64::from(number) / 60.0);
            if number == WARM_UP {
                before = worked();
            }
            let start = Instant::now();
            let frame = renderer.render(&wall, at, FULL).unwrap();
            spent.push(start.elapsed().as_secs_f64() * 1e3);
            assert_eq!(frame.issues, vec![]);
            finish_gpu_work();
            std::thread::sleep(PACE.saturating_sub(start.elapsed()));
        }
        // Первые кадры собирают шейдеры и заводят память.
        let first = spent[0];
        // Ядро считает работу потока крупными кусками, поэтому делим сумму за все кадры.
        let busy = (worked() - before) / f64::from(MEASURED);
        let mut settled = spent.split_off(WARM_UP as usize);
        settled.sort_by(f64::total_cmp);
        let timings = gpu.take_timings();
        let mut card: Vec<f64> = timings
            .iter()
            .flat_map(|timing| &timing.spans)
            .filter(|span| span.label.starts_with("Cop"))
            .map(|span| span.milliseconds)
            .collect();
        card.sort_by(f64::total_cmp);
        let pieces = timings.iter().map(|timing| {
            let labels = timing.spans.iter().map(|span| &span.label);
            labels.filter(|label| label.starts_with("Cop")).count()
        });
        println!(
            "{name:>34}: процессор работал {:.3} мс, прошло {:.3} (первый кадр {first:.1}), копии на видеокарте {:.2} мс, отрезков {}",
            busy,
            settled[settled.len() / 2],
            card.get(card.len() / 2).copied().unwrap_or_default(),
            pieces.max().unwrap_or_default(),
        );
    };
    let many = |count: u32| {
        let columns = f64::from(count).sqrt().ceil() as u32;
        let step = 640.0 / f64::from(columns);
        grid(count, columns, [step, step * 0.5625])
    };
    for count in [1_000, 100_000, 300_000, 1_000_000] {
        run(&format!("{count} копий"), 4.0, many(count));
    }
    // Копий мало, а видеокарта занята так же долго: столько процессору стоит само соседство с ней.
    run("150 больших копий", 700.0, many(150));
    for count in [100_000, 300_000] {
        let formulas = led_by_formulas().formulas;
        let look = CopiesLook {
            formulas,
            ..many(count)
        };
        run(&format!("{count} копий, четыре формулы"), 4.0, look);
    }
}
