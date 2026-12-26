//! Клипы, которые ведёт физика, до самого кадра. Проверки идут и на программном Vulkan.
#![allow(clippy::unwrap_used)]
use crate::{render::*, test_support::*, time::MediaTime, timeline::*};
use std::sync::Arc;

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLACK: [u8; 3] = [0, 0, 0];
const SEEN_RED: [u8; 3] = [255, 0, 0];

/// Физика начинается с полсекунды.
#[derive(Debug)]
struct Fallen(FallLook, f64);

impl FallSource for Fallen {
    fn fall_at(&self, at: Moment<'_>) -> Option<Fall> {
        (at.at >= MediaTime::from_secs_f64(0.5)).then(|| Fall {
            look: self.0.clone(),
            pace: self.1,
        })
    }
}

/// Сетка, места которой известны: у каждого узелка своё тело.
#[derive(Clone)]
struct Knots {
    columns: usize,
    window: [[f32; 2]; 2],
    places: Vec<[f32; 3]>,
    torn: Vec<usize>,
}

/// Сетка пять на пять на прямоугольнике от середины клипа. `place` ставит каждый узелок.
fn mesh(half: [f32; 2], place: impl Fn([f32; 2]) -> [f32; 3]) -> Knots {
    let knots = (0..25).map(|number| {
        let part = [number % 5, number / 5].map(|side| side as f32 / 2.0 - 1.0);
        place([part[0] * half[0], part[1] * half[1]])
    });
    Knots {
        columns: 5,
        window: [[-half[0], -half[1]], half],
        places: knots.collect(),
        torn: Vec::new(),
    }
}

/// Единица расчёта — десять пикселей, а начало сдвинуто: так видно, что перевод не забыт.
const UNITS: BodyUnits = BodyUnits {
    pixels: 10.0,
    shift: [0.0, 30.0],
};

/// Точка кадра в единицах расчёта.
fn counted([x, y]: [f32; 2]) -> [f32; 2] {
    [x / UNITS.pixels, (y - UNITS.shift[1]) / UNITS.pixels]
}

fn posture(plan: &SkeletonPlan, before: &[[f32; 4]], after: &[[f32; 4]], part: f32) -> Posture {
    let gpu = gpu();
    Posture {
        skeleton: Arc::new(Skeleton::new(&gpu, plan).unwrap()),
        before: BodyRecords::of(&gpu, before).unwrap(),
        after: BodyRecords::of(&gpu, after).unwrap(),
        step: 2,
        part,
        units: UNITS,
        leads: Vec::new(),
        print: 0,
    }
}

/// Поза, в которой сетки уже стоят на своих местах.
fn standing(meshes: &[Option<Knots>]) -> Posture {
    let mut records = Vec::new();
    let mut plans = Vec::new();
    for knots in meshes {
        let Some(knots) = knots else {
            plans.push(None);
            continue;
        };
        let first = records.len();
        let bearer = |number| Bearer {
            body: first + number,
            rest: [0.0; 3],
            released: 0,
        };
        let places = (0..knots.places.len()).map(|number| MeshPlace::Knot {
            bearer: bearer(number),
            spot: [0.0; 2],
        });
        let tears = knots.torn.iter().map(|gap| Tear {
            body: first + gap,
            tie: 3,
            gap: *gap,
        });
        plans.push(Some(Mesh {
            columns: knots.columns,
            window: knots.window,
            places: places.collect(),
            beyond: Vec::new(),
            tears: tears.collect(),
        }));
        for (number, [x, y, near]) in knots.places.iter().enumerate() {
            let [x, y] = counted([*x, *y]);
            let torn = if knots.torn.contains(&number) {
                8.0
            } else {
                1.0
            };
            records.push([x, y, near / UNITS.pixels, torn]);
        }
    }
    posture(&SkeletonPlan::Bent(plans), &records, &records, 0.0)
}

fn plate(size: [f64; 2]) -> VisualClip {
    let look = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size,
        shift: [0.0; 2],
        fill: Some(ShapeInk::Flat(RED)),
        line: None,
    };
    let content = VisualContent::Shape(ShapeContent::Constant(Box::new(look)));
    clip(1, content, VisualStyle::default())
}

fn crumpled(clip: VisualClip, pieces: Vec<Knots>, shading: f32) -> VisualClip {
    let pieces: Vec<_> = pieces.into_iter().map(Some).collect();
    let posture = standing(&pieces);
    fallen(clip, FallLook::Bent { posture, shading }, 0.0)
}

fn fallen(mut clip: VisualClip, look: FallLook, pace: f64) -> VisualClip {
    clip.fall = Some(Arc::new(Fallen(look, pace)));
    clip
}

fn shoot_at(clip: VisualClip, at: f64) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let montage = timeline(vec![vec![clip]]);
    let frame = renderer.render(&montage, seconds(at), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Точка кадра от его середины, в пикселях проекта.
fn point(pixels: &Pixels, [x, y]: [f64; 2]) -> [u8; 3] {
    let (width, height) = (f64::from(CANVAS.width), f64::from(CANVAS.height));
    pixels.at((x + 0.5) / width + 0.5, (y + 0.5) / height + 0.5)
}

/// Прямая сетка ничего не меняет, а сдвинутая ставит картинку, куда велит, мимо места самого клипа.
#[test]
fn a_flat_mesh_is_the_same_picture() {
    let still = shoot_at(plate([40.0; 2]), 0.5);
    let flat = || mesh([20.0; 2], |[x, y]| [x, y, 0.0]);
    let laid = shoot_at(crumpled(plate([40.0; 2]), vec![flat()], 1.0), 0.5);
    for at in [
        [0.0, 0.0],
        [18.0, 0.0],
        [21.0, 0.0],
        [0.0, 18.0],
        [-18.0, -18.0],
    ] {
        assert_eq!(point(&still, at), point(&laid, at), "{at:?}");
    }
    let moved = mesh([20.0; 2], |[x, y]| [x + 50.0, y - 10.0, 0.0]);
    let aside = VisualStyle {
        offset_x: -500.0,
        ..VisualStyle::default()
    };
    let shifted = clip(1, plate([40.0; 2]).content, aside);
    let pixels = shoot_at(crumpled(shifted, vec![moved.clone()], 0.0), 0.5);
    assert_eq!(point(&pixels, [50.0, -10.0]), SEEN_RED);
    assert_eq!(point(&pixels, [0.0, 0.0]), BLACK);
    // До того, как физика началась, клип лежит как обычно.
    let before = shoot_at(crumpled(plate([40.0; 2]), vec![moved], 0.0), 0.2);
    assert_eq!(point(&before, [0.0, 0.0]), SEEN_RED);
}

/// Складка темнее и светлее ровного, порванная клетка — дыра, а испорченная сетка не рисует ничего.
#[test]
fn folds_are_lit_and_tears_are_holes() {
    let tilted = |slope: f32| mesh([40.0; 2], move |[x, y]| [x, y, y * slope]);
    let light_of = |slope: f32| {
        let clip = crumpled(plate([80.0; 2]), vec![tilted(slope)], 1.0);
        point(&shoot_at(clip, 0.5), [0.0, 0.0])[0]
    };
    // Верх дальше зрителя — ткань смотрит вверх, к свету.
    let (up, down) = (light_of(1.0), light_of(-1.0));
    assert!(down < 200 && up > down + 40, "{up} {down}");
    let mut torn = mesh([40.0; 2], |[x, y]| [x, y, 0.0]);
    torn.torn = vec![6];
    let pixels = shoot_at(crumpled(plate([80.0; 2]), vec![torn], 0.0), 0.5);
    assert_eq!(point(&pixels, [-10.0, -10.0]), BLACK, "дыра");
    assert_eq!(point(&pixels, [10.0, 10.0]), SEEN_RED);
    let empty = Knots {
        places: Vec::new(),
        ..mesh([40.0; 2], |[x, y]| [x, y, 0.0])
    };
    let pixels = shoot_at(crumpled(plate([80.0; 2]), vec![empty], 0.0), 0.5);
    assert_eq!(point(&pixels, [0.0, 0.0]), BLACK);
}

/// Титр, вторая буква которого уехала и растянута вдвое.
#[derive(Debug)]
struct Kneaded;

impl TextMotionSource for Kneaded {
    fn poses_at(&self, _: Moment<'_>, _: &TextCount) -> Vec<UnitPoses> {
        Vec::new()
    }

    fn fall_at(&self, _: Moment<'_>, _: &TextCount) -> Option<TextFall> {
        let own = |shift: f32, scale: f32| {
            let half = [CANVAS.width, CANVAS.height].map(|side| side as f32 / 2.0);
            Some(mesh(half, move |[x, y]| [x, y * scale + shift, 0.0]))
        };
        Some(TextFall {
            unit: TextUnit::Letter,
            posture: standing(&[own(0.0, 1.0), own(40.0, 2.0)]),
            pace: 0.0,
        })
    }

    fn most_blur(&self, _: Moment<'_>) -> f64 {
        0.0
    }
}

fn title(motion: Option<Arc<dyn TextMotionSource>>) -> VisualClip {
    let white = Rgba {
        red: 255,
        green: 255,
        blue: 255,
        alpha: 255,
    };
    let content = TextContent {
        text: "II".to_owned(),
        font: TextFont::default(),
        parts: Vec::new(),
        alignment: TextAlignment::Center,
        placement: TextPlacement::MIDDLE,
        motion,
        word_starts: Vec::new(),
        digits: Digits::AsDrawn,
        counting: None,
        look: TextLooks::Constant(TextLook::plain(60.0, white)),
    };
    let content = VisualContent::Text(Box::new(content));
    clip(1, content, VisualStyle::default())
}

/// Сколько светлых точек в самом высоком столбце между долями ширины `from` и `to`.
fn lit(pixels: &Pixels, from: f64, to: f64) -> usize {
    let (width, height) = (CANVAS.width as usize, CANVAS.height as usize);
    let at = |x: usize, y: usize| {
        let place = |side: usize, whole: usize| (side as f64 + 0.5) / whole as f64;
        pixels.at(place(x, width), place(y, height))[1]
    };
    let column = |x: usize| (0..height).filter(|y| at(x, *y) > 127).count();
    let [from, to] = [from, to].map(|part| (width as f64 * part) as usize);
    (from..to).map(column).max().unwrap()
}

/// Буква на прямой сетке — та же буква, а на растянутой выше, и край у неё остаётся резким.
#[test]
fn letters_bend_one_by_one() {
    let still = shoot_at(title(None), 0.5);
    let bent = shoot_at(title(Some(Arc::new(Kneaded))), 0.5);
    assert_eq!(lit(&still, 0.0, 0.5), lit(&bent, 0.0, 0.5));
    let (before, after) = (lit(&still, 0.5, 1.0), lit(&bent, 0.5, 1.0));
    assert!(after.abs_diff(before * 2) <= 2, "{before} {after}");
}

/// Тело `body`, которое отпустили в точке кадра `from`.
fn bearer(body: usize, from: [f32; 2]) -> Option<Bearer> {
    let [x, y] = counted(from);
    Some(Bearer {
        body,
        rest: [x, y, 0.5],
        released: 0,
    })
}

/// Запись тела: место в кадре и на сколько четвертей оборота повернулось.
fn record(at: [f32; 2], quarters: f32) -> [f32; 4] {
    let [x, y] = counted(at);
    [x, y, 0.5 + quarters * std::f32::consts::FRAC_PI_2, 0.0]
}

fn rigid(from: [f32; 2], before: [f32; 4], after: [f32; 4], part: f32) -> FallLook {
    let plan = SkeletonPlan::Rigid(vec![None, bearer(1, from)]);
    let nobody = [0.0; 4];
    FallLook::Rigid {
        posture: posture(&plan, &[nobody, before], &[nobody, after], part),
        part: 1,
    }
}

/// Твёрдый клип уезжает и поворачивается вокруг середины тела, а между шагами стоит посередине.
#[test]
fn a_solid_clip_rides_its_body() {
    let bar = || plate([80.0, 16.0]);
    // Тело отпустили в правом конце полосы: вокруг него она и повернётся.
    let turned = record([20.0, 0.0], 1.0);
    let clip = fallen(bar(), rigid([40.0, 0.0], turned, turned, 0.3), 0.0);
    let pixels = shoot_at(clip, 0.5);
    for at in [[20.0, -70.0], [20.0, -4.0], [14.0, -40.0]] {
        assert_eq!(point(&pixels, at), SEEN_RED, "{at:?}");
    }
    for at in [[0.0, 0.0], [60.0, 0.0], [20.0, 6.0]] {
        assert_eq!(point(&pixels, at), BLACK, "{at:?}");
    }
    let (from, to) = (record([0.0, 0.0], 0.0), record([60.0, 20.0], 0.0));
    let half = fallen(plate([16.0; 2]), rigid([0.0; 2], from, to, 0.5), 0.0);
    let pixels = shoot_at(half, 0.5);
    assert_eq!(point(&pixels, [30.0, 10.0]), SEEN_RED);
    assert_eq!(point(&pixels, [0.0, 0.0]), BLACK);
}

/// Маска, которая едет с клипом, уезжает вместе с телом, а копии уезжают всей стеной.
#[test]
fn masks_and_copies_ride_along() {
    let away = record([50.0, 0.0], 0.0);
    let look = || rigid([0.0; 2], away, away, 0.0);
    let mut masked = fallen(plate([40.0; 2]), look(), 0.0);
    masked.masks = Effects::Constant(vec![Mask {
        shape: MaskShape::Rectangle {
            size: [20.0, 40.0],
            roundness: 0.0,
        },
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [-10.0, 0.0],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }]);
    let pixels = shoot_at(masked, 0.5);
    assert_eq!(point(&pixels, [40.0, 0.0]), SEEN_RED);
    assert_eq!(point(&pixels, [60.0, 0.0]), BLACK);
    assert_eq!(point(&pixels, [-10.0, 0.0]), BLACK);
}

/// Смаз твёрдого клипа тянется вдоль его пути: до отпускания он стоит, после — летит.
#[test]
fn a_flying_clip_is_smeared() {
    let (from, to) = (record([0.0, 0.0], 0.0), record([60.0, 0.0], 0.0));
    let mut clip = fallen(plate([10.0; 2]), rigid([0.0; 2], from, to, 0.5), 3600.0);
    let sharp = shoot_at(clip.clone(), 0.5);
    clip.shutter = Some(LayerShutter {
        share: 1.0,
        most_samples: 32,
    });
    let smeared = shoot_at(clip, 0.5);
    // Пять мест выдержки, и половина — до отпускания: след и там, и там.
    let (still, flown) = (
        point(&smeared, [0.0, 0.0])[0],
        point(&smeared, [30.0, 0.0])[0],
    );
    assert_eq!(point(&sharp, [30.0, 0.0]), SEEN_RED);
    assert!(
        (60..250).contains(&still) && (60..250).contains(&flown),
        "{still} {flown}"
    );
    assert_eq!(point(&smeared, [15.0, 0.0]), BLACK);
}

/// Верёвка по этим точкам кадра; `torn` — за какими из них разрыв.
fn rope(points: &[[f32; 2]], torn: &[usize], line: ShapeLine, coils: Option<Coils>) -> VisualClip {
    let knots = Knots {
        columns: points.len(),
        window: [[0.0; 2]; 2],
        places: points.iter().map(|[x, y]| [*x, *y, 0.0]).collect(),
        torn: torn.to_vec(),
    };
    let look = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size: [f64::from(CANVAS.width), f64::from(CANVAS.height)],
        shift: [0.0; 2],
        fill: None,
        line: Some((line, LineInk::Flat(RED))),
    };
    let content = VisualContent::Shape(ShapeContent::Constant(Box::new(look)));
    let bent = BentLine {
        posture: standing(&[Some(knots)]),
        to_clip: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        coils,
    };
    let clip = clip(1, content, VisualStyle::default());
    fallen(clip, FallLook::Line(bent), 0.0)
}

fn thick(width: f64) -> ShapeLine {
    ShapeLine {
        width,
        ..ShapeLine::default()
    }
}

/// Верёвка идёт через свои узелки, рвётся, где порвана, и умеет всё, что обычная линия: пунктир, концы, прорисовку.
#[test]
fn a_rope_is_drawn_through_its_knots() {
    let hill = [[-60.0, 20.0], [0.0, -20.0], [60.0, 20.0]];
    let pixels = shoot_at(rope(&hill, &[], thick(8.0), None), 0.5);
    for at in [[-58.0, 19.0], [0.0, -20.0], [58.0, 19.0]] {
        assert_eq!(point(&pixels, at), SEEN_RED, "{at:?}");
    }
    for at in [[0.0, 0.0], [0.0, -28.0], [-70.0, 20.0]] {
        assert_eq!(point(&pixels, at), BLACK, "{at:?}");
    }
    let flat = [[-60.0, 0.0], [-20.0, 0.0], [20.0, 0.0], [60.0, 0.0]];
    let seen = |line: ShapeLine, torn: &[usize]| shoot_at(rope(&flat, torn, line, None), 0.5);
    let cut = seen(thick(8.0), &[1]);
    assert_eq!(point(&cut, [-40.0, 0.0]), SEEN_RED);
    assert_eq!(point(&cut, [0.0, 0.0]), BLACK);
    assert_eq!(point(&cut, [40.0, 0.0]), SEEN_RED);
    let dashes = Some(LineDashes {
        dash: 20.0,
        gap: 20.0,
        shift: 0.0,
    });
    let dashed = seen(
        ShapeLine {
            dashes,
            ..thick(8.0)
        },
        &[],
    );
    for (x, color) in [
        (-50.0, SEEN_RED),
        (-30.0, BLACK),
        (-10.0, SEEN_RED),
        (10.0, BLACK),
    ] {
        assert_eq!(point(&dashed, [x, 0.0]), color, "{x}");
    }
    let half = seen(
        ShapeLine {
            drawn: [0.0, 0.5],
            taper: [0.5, 0.0],
            ..thick(20.0)
        },
        &[],
    );
    assert_eq!(point(&half, [-6.0, 7.0]), SEEN_RED);
    assert_eq!(point(&half, [-54.0, 7.0]), BLACK, "сужена");
    assert_eq!(point(&half, [6.0, 0.0]), BLACK, "ещё не нарисована");
    let tipped = seen(
        ShapeLine {
            tips: [LineTip::Dot, LineTip::Triangle],
            ..thick(8.0)
        },
        &[],
    );
    assert_eq!(point(&tipped, [-48.0, 9.0]), SEEN_RED, "точка");
    assert_eq!(point(&tipped, [28.0, 14.0]), SEEN_RED, "треугольник");
    assert_eq!(point(&tipped, [56.0, 6.0]), BLACK);
}

/// Пружина — витки между двумя точками: они заполняют всю свою ширину.
#[test]
fn a_spring_is_drawn_in_coils() {
    let ends = [[0.0, -60.0], [0.0, 60.0]];
    let coils = Some(Coils {
        count: 6,
        width: 40.0,
    });
    let pixels = shoot_at(rope(&ends, &[], thick(4.0), coils), 0.5);
    let red = |x: f64| {
        let column = (-50..50).map(|y| point(&pixels, [x, f64::from(y)]));
        column.filter(|color| *color == SEEN_RED).count()
    };
    assert!(
        red(18.0) > 10 && red(-18.0) > 10,
        "{} {}",
        red(18.0),
        red(-18.0)
    );
    assert_eq!(red(30.0), 0);
    let straight = shoot_at(
        rope(
            &ends,
            &[],
            thick(4.0),
            Some(Coils {
                count: 0,
                width: 40.0,
            }),
        ),
        0.5,
    );
    assert_eq!(point(&straight, [0.0, 0.0]), SEEN_RED);
    assert_eq!(point(&straight, [18.0, 0.0]), BLACK);
}

/// Титр, вторая буква которого упала целой.
#[derive(Debug)]
struct Dropped;

impl TextMotionSource for Dropped {
    fn poses_at(&self, _: Moment<'_>, _: &TextCount) -> Vec<UnitPoses> {
        Vec::new()
    }

    fn fall_at(&self, _: Moment<'_>, _: &TextCount) -> Option<TextFall> {
        let plan = SkeletonPlan::Rigid(vec![bearer(0, [0.0; 2]), bearer(1, [0.0; 2])]);
        let records = [record([0.0; 2], 0.0), record([0.0, 500.0], 0.0)];
        Some(TextFall {
            unit: TextUnit::Letter,
            posture: posture(&plan, &records, &records, 0.0),
            pace: 0.0,
        })
    }

    fn most_blur(&self, _: Moment<'_>) -> f64 {
        0.0
    }
}

#[test]
fn letters_fall_one_by_one() {
    let still = shoot_at(title(None), 0.5);
    let dropped = shoot_at(title(Some(Arc::new(Dropped))), 0.5);
    assert_eq!(lit(&still, 0.0, 0.5), lit(&dropped, 0.0, 0.5));
    assert!(lit(&still, 0.5, 1.0) > 20);
    assert_eq!(lit(&dropped, 0.5, 1.0), 0);
}

/// Место без узелка продолжает соседей, порванной точки до отпускания нет, а конец линии держится за тело плечом.
#[test]
fn a_skeleton_fills_its_gaps() {
    let knot = |body: usize, spot: [f32; 2]| MeshPlace::Knot {
        bearer: Bearer {
            body,
            rest: [0.0; 3],
            released: 0,
        },
        spot,
    };
    // Два ряда по три: последнего столбца в расчёте нет.
    let places = vec![
        knot(0, [0.0, 0.0]),
        knot(1, [2.0, 0.0]),
        MeshPlace::Empty { spot: [4.0, 0.0] },
        knot(2, [0.0, 2.0]),
        knot(3, [2.0, 2.0]),
        MeshPlace::Empty { spot: [4.0, 2.0] },
    ];
    let plan = SkeletonPlan::Bent(vec![Some(Mesh {
        columns: 3,
        window: [[-20.0, -10.0], [20.0, 10.0]],
        places,
        beyond: vec![
            Beyond {
                place: 2,
                supports: vec![(1, Some(0))],
            },
            Beyond {
                place: 5,
                supports: vec![(4, None)],
            },
        ],
        tears: Vec::new(),
    })]);
    let records: Vec<_> = [[-20.0, -10.0], [0.0, -10.0], [-20.0, 10.0], [0.0, 10.0]]
        .map(|at| record(at, 0.0))
        .map(|[x, y, ..]| [x, y, 0.0, 0.0])
        .to_vec();
    let posture = posture(&plan, &records, &records, 0.0);
    let look = FallLook::Bent {
        posture,
        shading: 0.0,
    };
    let pixels = shoot_at(fallen(plate([40.0, 20.0]), look, 0.0), 0.5);
    for at in [[-18.0, 0.0], [10.0, -8.0], [18.0, 8.0]] {
        assert_eq!(point(&pixels, at), SEEN_RED, "{at:?}");
    }
    assert_eq!(point(&pixels, [24.0, 0.0]), BLACK);
}

#[path = "lead_tests.rs"]
mod leads;

#[path = "shard_tests.rs"]
mod shards;
