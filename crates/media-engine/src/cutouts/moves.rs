//! Сетка сдвигов: как её хранят на плёнке и как отдают видеокарте.
//!
//! Сдвиг нужен только у края маски, поэтому сетка лежит на такой же плёнке, что и сама маска: пустые места там ничего
//! не стоят. Число занимает байт. Шкала корневая: маленькие сдвиги хранятся до сотых долей точки, большие — грубее.
use super::{drift::Pair, film::Cover};
use gpu::Size;

/// Больше такой доли ширины кадра сдвиг не хранится, и край там остаётся как есть: у смазанного рывка сравнивать
/// нечего.
pub(crate) const MOST: f32 = 1.0 / 24.0;
/// На плёнке: край далеко и здесь, и у соседа, поэтому сдвига нет. Ноль сдвига — [`STILL`].
const UNKNOWN: u8 = 0;
const STILL: f32 = 128.0;
const SCALE: f32 = 127.0;
/// Сетка одного кадра: сдвиги к следующему и к прошлому, в каждом столбцы и строки.
const PLANES: u32 = 4;
/// На сколько клеток от края сдвиги ещё нужны: между узлами число плавно меняется, и у каждой точки края должны
/// быть все четыре соседа.
const SPARE: i32 = 1;

/// Сдвиг в долях ширины кадра у каждого узла. `None` — края рядом нет.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Moves {
    pub(super) nodes: Size,
    pub(super) shifts: Vec<Option<[f32; 2]>>,
}

impl Moves {
    /// Оставляет сдвиги там, где между двумя кадрами что-то могло измениться: возле края любой из масок `covers`.
    /// `shifts` — в точках кадра шириной `width`.
    pub(super) fn near_edge(
        nodes: Size,
        shifts: &[[f32; 2]],
        width: u32,
        covers: [&Cover; 2],
    ) -> Self {
        let (columns, rows) = (nodes.width as i32, nodes.height as i32);
        let [mut edges, other] = covers.map(|cover| cells(nodes, cover));
        for (own, other) in edges.iter_mut().zip(other) {
            // Целая клетка, которой на другом кадре нет, — такая же перемена, как и край.
            *own = own.filter(|own| Some(*own) == other);
        }
        let near = |place: i32| {
            let (column, row) = (place % columns, place / columns);
            let mut around = (-SPARE..=SPARE).flat_map(|y| (-SPARE..=SPARE).map(move |x| (x, y)));
            around.any(|(x, y)| {
                let (x, y) = (column + x, row + y);
                (0..columns).contains(&x)
                    && (0..rows).contains(&y)
                    && edges[(y * columns + x) as usize].is_none()
            })
        };
        let shifts = (0..columns * rows).map(|place| {
            near(place).then(|| {
                let node = [place % columns, place / columns];
                calm_node(nodes, shifts, node).map(|shift| shift / width as f32)
            })
        });
        Self {
            nodes,
            shifts: shifts.collect(),
        }
    }
}

/// Чем занята клетка каждого узла: целиком предметом или целиком фоном. `None` — в ней проходит край. Маска бывает
/// мельче кадра, поэтому клетки ищем долями сторон.
fn cells(nodes: Size, cover: &Cover) -> Vec<Option<u8>> {
    let side = |node: u32, nodes: u32, points: u32| {
        let at = |node: u32| (u64::from(node) * u64::from(points) / u64::from(nodes)) as usize;
        // Точка запаса: у маски в одну точку край проходит между клетками.
        at(node).saturating_sub(1)..(at(node + 1) + 1).min(points as usize)
    };
    let mut found = Vec::with_capacity((nodes.width * nodes.height) as usize);
    for row in 0..nodes.height {
        let lines = side(row, nodes.height, cover.height);
        for column in 0..nodes.width {
            let across = side(column, nodes.width, cover.width);
            let mut points = lines.clone().flat_map(|line| {
                let start = line * cover.width as usize;
                &cover.points[start + across.start..start + across.end]
            });
            let first = points.next().copied().unwrap_or(0);
            let is_flat = matches!(first, 0 | 255) && points.all(|point| *point == first);
            found.push(is_flat.then_some(first));
        }
    }
    found
}

/// Сдвиг узла, каким его видят вместе с соседями: одинокий промах исчезает. За краем сетки — крайний узел.
pub(super) fn calm_node(nodes: Size, shifts: &[[f32; 2]], [column, row]: [i32; 2]) -> [f32; 2] {
    let (columns, rows) = (nodes.width as i32, nodes.height as i32);
    [0, 1].map(|axis| {
        let mut around = [0.0; 9];
        for (number, value) in around.iter_mut().enumerate() {
            let x = (column + number as i32 % 3 - 1).clamp(0, columns - 1);
            let y = (row + number as i32 / 3 - 1).clamp(0, rows - 1);
            *value = shifts[(y * columns + x) as usize][axis];
        }
        around.sort_by(f32::total_cmp);
        around[4]
    })
}

fn code(shift: f32) -> u8 {
    let share = (shift / MOST).clamp(-1.0, 1.0);
    // Не число здесь стало бы нулём, то есть «неизвестно».
    (STILL + share.signum() * share.abs().sqrt() * SCALE).round() as u8
}

/// Доля от [`MOST`]. `None` — сдвиг неизвестен.
fn read(code: u8) -> Option<f32> {
    let root = (f32::from(code) - STILL) / SCALE;
    (code != UNKNOWN).then_some(root * root.abs())
}

impl Pair {
    /// Кадр плёнки сдвигов: четыре сетки одна под другой.
    pub(super) fn cover(&self) -> Cover {
        let Size { width, height } = self.forth.nodes;
        let mut points = Vec::with_capacity((width * height * PLANES) as usize);
        for moves in [&self.forth, &self.back] {
            for axis in [0, 1] {
                let codes = moves.shifts.iter();
                points.extend(codes.map(|shift| shift.map_or(UNKNOWN, |shift| code(shift[axis]))));
            }
        }
        Cover {
            width,
            height: height * PLANES,
            points,
        }
    }
}

/// Сдвиги одного кадра к обоим соседям для видеокарты: по четыре шестнадцатибитных числа на узел — к прошлому и к
/// следующему. Ноль — край далеко, середина шкалы — ноль сдвига, края шкалы — [`MOST`] и всё, что длиннее. `before` — плёнка прошлого кадра,
/// `own` — этого. `None` — плёнки не от одного ролика.
pub(crate) fn table(before: &Cover, own: &Cover) -> Option<(Size, Vec<u8>)> {
    let nodes = Size::new(own.width, own.height / PLANES);
    if (before.width, before.height) != (own.width, own.height)
        || !own.height.is_multiple_of(PLANES)
        || nodes.height == 0
    {
        return None;
    }
    let count = (nodes.width * nodes.height) as usize;
    let wide =
        |code: u8| read(code).map_or(0, |share| (32_768.0 + share * 32_767.0).round() as u16);
    let mut bytes = Vec::with_capacity(count * 8);
    for node in 0..count {
        let codes = [
            before.points[count * 2 + node],
            before.points[count * 3 + node],
            own.points[node],
            own.points[count + node],
        ];
        bytes.extend(codes.into_iter().flat_map(|code| wide(code).to_le_bytes()));
    }
    Some((nodes, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_shifts_survive_the_film_best() {
        for (pixels, most_error) in [
            (0.0, 1e-6),
            (0.3, 0.03),
            (-2.0, 0.1),
            (30.0, 0.4),
            (-79.0, 0.7),
        ] {
            let shift = pixels / 1920.0;
            let back = read(code(shift)).unwrap() * MOST * 1920.0;
            assert!((back - pixels).abs() <= most_error, "{pixels} стало {back}");
        }
        assert_eq!(read(code(f32::INFINITY)), Some(1.0));
        assert_eq!(read(code(f32::NAN)), None);
    }

    /// Левая половина — предмет; край между второй и третьей клеткой.
    fn half() -> Cover {
        let (width, height) = (32, 16);
        Cover {
            width,
            height,
            points: (0..width * height)
                .map(|place| if place % width < 16 { 255 } else { 0 })
                .collect(),
        }
    }

    #[test]
    fn shifts_are_kept_only_near_the_edge_and_a_lone_miss_is_mended() {
        let nodes = Size::new(8, 4);
        let mut shifts = vec![[4.0, -2.0]; 32];
        shifts[8 + 4] = [90.0, 90.0];
        let moves = Moves::near_edge(nodes, &shifts, 32, [&half(); 2]);
        let known: Vec<bool> = moves.shifts[..8].iter().map(Option::is_some).collect();
        assert_eq!(known, [false, false, true, true, true, true, false, false]);
        assert_eq!(moves.shifts[8 + 4], Some([4.0 / 32.0, -2.0 / 32.0]));
    }

    #[test]
    fn a_cell_that_changed_whole_is_an_edge_too() {
        let gone = Cover {
            points: vec![0; 32 * 16],
            ..half()
        };
        let moves = Moves::near_edge(Size::new(8, 4), &[[0.0; 2]; 32], 32, [&gone, &half()]);
        let known: Vec<bool> = moves.shifts[..8].iter().map(Option::is_some).collect();
        assert_eq!(known, [true, true, true, true, true, true, false, false]);
    }

    #[test]
    fn the_table_joins_the_way_back_and_the_way_forth() {
        let nodes = Size::new(8, 4);
        let moves = |x: f32| Moves::near_edge(nodes, &[[x, 0.0]; 32], 1000, [&half(); 2]);
        let pair = |forth, back| {
            let (forth, back) = (moves(forth), moves(back));
            Pair { forth, back }.cover()
        };
        let (size, bytes) = table(&pair(1.0, -1.0), &pair(8.0, -8.0)).unwrap();
        assert_eq!(size, nodes);
        let numbers: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|it| u16::from_le_bytes(*it))
            .collect();
        assert_eq!(numbers[..4], [0; 4], "далеко от края сдвиг неизвестен");
        let pixels = |code: u16| (f32::from(code) - 32_768.0) / 32_767.0 * MOST * 1000.0;
        let near = |code, wanted: f32| (pixels(code) - wanted).abs() < 0.15;
        assert!(
            near(numbers[12], -1.0) && near(numbers[14], 8.0),
            "{numbers:?}"
        );
        assert!(near(numbers[13], 0.0) && near(numbers[15], 0.0));
        let other = Cover {
            width: 9,
            height: 16,
            points: vec![0; 144],
        };
        assert_eq!(table(&other, &pair(1.0, 1.0)), None);
    }
}
