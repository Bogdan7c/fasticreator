//! Таблица соответствует файлам набора, а каждая кнопка — своему значку.

use std::collections::BTreeSet;
use std::path::Path;

use usvg::tiny_skia_path::{PathSegment, Point};

use super::{for_icon, for_timeline_icon, lucide};
use crate::glyph::{Contour, FIELD, Glyph, Icon, Pt};
use crate::icons::IconKind;
use crate::timeline_icons::TimelineIconKind;

/// На столько ломаная вправе отойти от кривой, в клетках поля: 0,02 генератора, округление таблицы
/// и погрешность usvg, который сам заменяет дуги кубическими кривыми.
const TOLERANCE: f32 = 0.025;

/// Размеры значков в программе, в точках.
const SIZES: [f32; 5] = [12.0, 14.0, 16.0, 18.0, 20.0];
const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

fn every_icon() -> impl Iterator<Item = Icon> {
    let buttons = IconKind::ALL.iter().map(|&kind| for_icon(kind));
    let timeline = TimelineIconKind::ALL.iter();
    buttons.chain(timeline.map(|&kind| for_timeline_icon(kind)))
}

type Segment = (Pt, Pt);

/// Линии SVG короткими отрезками: файл разбирает usvg, а не наш генератор.
fn drawn_segments(source: &Path) -> Vec<Segment> {
    let text = std::fs::read_to_string(source).unwrap();
    let (options, resolvers) = (usvg::Options::default(), usvg::Resolvers::default());
    let tree = usvg::Tree::from_str(&text, &options, &resolvers).unwrap();
    let mut segments = Vec::new();
    collect(tree.root(), &mut segments);
    segments
}

fn collect(group: &usvg::Group, segments: &mut Vec<Segment>) {
    for node in group.children() {
        match node {
            usvg::Node::Group(inner) => collect(inner, segments),
            usvg::Node::Path(path) => split(path.data(), segments),
            usvg::Node::Image(_) | usvg::Node::Text(_) => panic!("в значке только линии"),
        }
    }
}

/// Отрезков на одну команду: от дуги в четверть круга радиусом 10 они отходят на 0,001 клетки.
const STEPS: u8 = 64;

fn split(path: &usvg::tiny_skia_path::Path, segments: &mut Vec<Segment>) {
    let mut pen = Point::zero();
    let mut start = Point::zero();
    for segment in path.segments() {
        let (bends, end) = match segment {
            PathSegment::MoveTo(to) => {
                start = to;
                pen = to;
                continue;
            }
            PathSegment::LineTo(to) => ([pen, to], to),
            PathSegment::CubicTo(first, second, to) => ([first, second], to),
            PathSegment::QuadTo(bend, to) => ([bend, bend], to),
            PathSegment::Close => ([pen, start], start),
        };
        assert!(
            !matches!(segment, PathSegment::QuadTo(..)),
            "квадратичных кривых в наборе не было: проверке нужна их формула"
        );
        let mut last = (pen.x, pen.y);
        for step in 1..=STEPS {
            let t = f32::from(step) / f32::from(STEPS);
            let near = 1.0 - t;
            let weights = [
                near.powi(3),
                3.0 * t * near * near,
                3.0 * t * t * near,
                t.powi(3),
            ];
            let mix = |knots: [f32; 4]| -> f32 {
                weights
                    .iter()
                    .zip(knots)
                    .map(|(weight, knot)| weight * knot)
                    .sum()
            };
            let next = (
                mix([pen.x, bends[0].x, bends[1].x, end.x]),
                mix([pen.y, bends[0].y, bends[1].y, end.y]),
            );
            segments.push((last, next));
            last = next;
        }
        pen = end;
    }
}

fn distance(segments: &[Segment], (x, y): Pt) -> f32 {
    segments
        .iter()
        .map(|&((ax, ay), (bx, by))| {
            let (dx, dy) = (bx - ax, by - ay);
            let length = dx * dx + dy * dy;
            let along = if length > 0.0 {
                (((x - ax) * dx + (y - ay) * dy) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (x - ax - along * dx).hypot(y - ay - along * dy)
        })
        .fold(f32::INFINITY, f32::min)
}

/// Шаг проверки вдоль отрезка, в клетках.
const PROBE_STEP: f32 = 0.1;

/// Самая далёкая от `others` точка на отрезках `segments` и расстояние до неё. Проверяется вся
/// длина, а не концы: у лишней хорды оба конца лежат на верной линии.
fn farthest(segments: &[Segment], others: &[Segment]) -> (Pt, f32) {
    segments
        .iter()
        .flat_map(|&((ax, ay), (bx, by))| {
            let count = ((bx - ax).hypot(by - ay) / PROBE_STEP).ceil().max(1.0) as u16;
            (0..=count).map(move |index| {
                let along = f32::from(index) / f32::from(count);
                (ax + (bx - ax) * along, ay + (by - ay) * along)
            })
        })
        .map(|point| (point, distance(others, point)))
        .max_by(|(_, one), (_, other)| one.total_cmp(other))
        .expect("в значке есть линии")
}

fn table_segments(glyph: &Glyph) -> Vec<Segment> {
    glyph.contours.iter().flat_map(Contour::segments).collect()
}

#[test]
fn table_matches_the_svg_files() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("icons/lucide");
    let files: BTreeSet<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|name| name.strip_suffix(".svg").map(str::to_owned))
        .collect();
    let table: BTreeSet<String> = lucide::ALL.iter().map(|g| g.name.to_owned()).collect();
    assert_eq!(files, table, "запустите python3 tools/icons/generate.py");
    for glyph in lucide::ALL {
        let drawn = drawn_segments(&folder.join(format!("{}.svg", glyph.name)));
        let table = table_segments(glyph);
        let (point, away) = farthest(&drawn, &table);
        assert!(
            away <= TOLERANCE,
            "{}: в таблице нет линии у {point:?}, до ближайшей {away}",
            glyph.name
        );
        let (point, away) = farthest(&table, &drawn);
        assert!(
            away <= TOLERANCE,
            "{}: лишняя линия у {point:?}, до ближайшей {away}",
            glyph.name
        );
    }
}

/// Сама сверка замечает хорду, которая зря замкнула дугу: её концы лежат на верной линии.
#[test]
fn comparison_notices_a_needless_chord() {
    static ARC: [Pt; 3] = [(4.0, 12.0), (12.0, 4.0), (20.0, 12.0)];
    let segments = |contour: Contour| contour.segments().collect::<Vec<_>>();
    let (open, closed) = (
        segments(Contour::Open(&ARC)),
        segments(Contour::Closed(&ARC)),
    );
    assert!(farthest(&open, &closed).1 <= TOLERANCE);
    assert!(farthest(&closed, &open).1 > 5.0);
}

#[test]
fn every_glyph_of_the_table_has_a_button() {
    let used: BTreeSet<_> = every_icon().map(|icon| icon.glyph.name).collect();
    let table: BTreeSet<_> = lucide::ALL.iter().map(|glyph| glyph.name).collect();
    assert_eq!(used, table);
}

#[test]
fn every_kind_is_drawn_and_stays_inside_its_field() {
    for icon in every_icon() {
        let name = icon.glyph.name;
        for (size, scale) in SIZES.iter().flat_map(|&s| SCALES.map(|scale| (s, scale))) {
            let mask = icon.rasterize(size, scale);
            let ink: f32 = mask.alpha.iter().map(|&value| f32::from(value)).sum();
            let share = ink / 255.0 / (mask.side * mask.side) as f32;
            assert!((0.03..0.6).contains(&share), "{name}: занято {share}");
            // Крайний ряд маски пуст: значок не обрезан.
            let last = mask.side - 1;
            for (index, &value) in mask.alpha.iter().enumerate() {
                let (x, y) = (index % mask.side, index / mask.side);
                let is_edge = x == 0 || y == 0 || x == last || y == last;
                assert!(!is_edge || value < 32, "{name}: {size} × {scale} обрезан");
            }
        }
    }
}

/// Доля чернил слева, справа, сверху и снизу от середины поля.
fn halves(icon: Icon) -> [f32; 4] {
    let mask = icon.rasterize(FIELD, 1.0);
    let mut sums = [0.0; 4];
    for (index, &value) in mask.alpha.iter().enumerate() {
        let (x, y) = (index % mask.side, index / mask.side);
        sums[usize::from(x >= mask.side / 2)] += f32::from(value);
        sums[2 + usize::from(y >= mask.side / 2)] += f32::from(value);
    }
    sums
}

/// Имена в наборе говорят про ось, а не про движение: смысл сверяется по самому рисунку.
#[test]
fn direction_of_the_drawing_matches_the_button() {
    let [left, right, top, bottom] = halves(for_icon(IconKind::AlignLeft));
    assert!(left > right && (top - bottom).abs() < left - right);
    let [left, right, ..] = halves(for_icon(IconKind::AlignRight));
    assert!(right > left);
    let [_, _, top, bottom] = halves(for_icon(IconKind::AlignTop));
    assert!(top > bottom);
    let [_, _, top, bottom] = halves(for_icon(IconKind::AlignBottom));
    assert!(bottom > top);
    // Отражение слева направо: половины одинаковы, а посередине сверху вниз идёт ось.
    let mirror = for_timeline_icon(TimelineIconKind::Mirror);
    let [left, right, ..] = halves(mirror);
    assert!((left - right).abs() < left * 0.02);
    let mask = mirror.rasterize(FIELD, 1.0);
    let row = |y: usize| mask.alpha[y * mask.side + mask.side / 2];
    assert!([4, 10, 16, 22].iter().all(|&y| row(y) > 200));
}
