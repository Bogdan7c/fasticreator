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

/// Плотные точки линий SVG: файл разбирает usvg, а не наш генератор.
fn drawn_points(source: &Path) -> Vec<Pt> {
    let text = std::fs::read_to_string(source).unwrap();
    let (options, resolvers) = (usvg::Options::default(), usvg::Resolvers::default());
    let tree = usvg::Tree::from_str(&text, &options, &resolvers).unwrap();
    let mut points = Vec::new();
    collect(tree.root(), &mut points);
    points
}

fn collect(group: &usvg::Group, points: &mut Vec<Pt>) {
    for node in group.children() {
        match node {
            usvg::Node::Group(inner) => collect(inner, points),
            usvg::Node::Path(path) => sample(path.data(), points),
            usvg::Node::Image(_) | usvg::Node::Text(_) => panic!("в значке только линии"),
        }
    }
}

/// Точек на одну команду: на дуге в четверть круга радиусом 10 это шаг 0,25 клетки.
const STEPS: u8 = 64;

fn sample(path: &usvg::tiny_skia_path::Path, points: &mut Vec<Pt>) {
    let mut pen = Point::zero();
    let mut start = Point::zero();
    for segment in path.segments() {
        let (bends, end) = match segment {
            PathSegment::MoveTo(to) => {
                start = to;
                pen = to;
                points.push((to.x, to.y));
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
            points.push((
                mix([pen.x, bends[0].x, bends[1].x, end.x]),
                mix([pen.y, bends[0].y, bends[1].y, end.y]),
            ));
        }
        pen = end;
    }
}

fn distance_to_glyph(glyph: &Glyph, (x, y): Pt) -> f32 {
    glyph
        .contours
        .iter()
        .flat_map(Contour::segments)
        .map(|((ax, ay), (bx, by))| {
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
        let drawn = drawn_points(&folder.join(format!("{}.svg", glyph.name)));
        // Весь рисунок есть в таблице…
        for &point in &drawn {
            let away = distance_to_glyph(glyph, point);
            assert!(
                away <= TOLERANCE,
                "{}: {point:?} мимо на {away}",
                glyph.name
            );
        }
        // …и ничего лишнего: каждая её вершина лежит на линии файла.
        for &(x, y) in glyph.contours.iter().flat_map(|contour| contour.points()) {
            let away = drawn
                .iter()
                .map(|&(px, py)| (px - x).hypot(py - y))
                .fold(f32::INFINITY, f32::min);
            assert!(away <= 0.2, "{}: лишняя точка ({x}, {y})", glyph.name);
        }
    }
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
