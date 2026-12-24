//! Числа сети → лица. Каждая клетка каждого уровня отвечает сама за себя, поэтому одно лицо находят десятки клеток:
//! остаётся самая уверенная.
use super::{Face, model::ANSWER};
use crate::picture::Grid;

/// Две рамки с такой общей долей — одно лицо. Соседние лица в толпе перекрываются меньше.
const SAME: f32 = 0.3;

/// Лица, которые увидел один уровень. `grid` — сколько в нём клеток, `stride` — точек входа в клетке, `input` — стороны
/// входа.
pub(super) fn read(
    numbers: &[f32],
    (grid, stride): (Grid, u32),
    input: Grid,
    least_sure: f32,
) -> Vec<Face> {
    let cells = numbers
        .as_chunks::<{ ANSWER as usize }>()
        .0
        .iter()
        .enumerate();
    let sides = [input.width as f32, input.height as f32];
    let share = |cells: f32, axis: usize| cells * stride as f32 / sides[axis];
    let mut faces = Vec::new();
    for (place, cell) in cells {
        let opened = |number: f32| 1.0 / (1.0 + (-number).exp());
        let sure = (opened(cell[0]) * opened(cell[1])).sqrt();
        if sure.is_nan() || sure < least_sure {
            continue;
        }
        let at = [place as u32 % grid.width, place as u32 / grid.width].map(|cell| cell as f32);
        let size = [0, 1].map(|axis| share(cell[4 + axis].exp(), axis));
        let middle = [0, 1].map(|axis| share(at[axis] + cell[2 + axis], axis));
        if !size.iter().chain(&middle).all(|number| number.is_finite()) {
            continue;
        }
        faces.push(Face {
            corner: [0, 1].map(|axis| middle[axis] - size[axis] / 2.0),
            size,
            marks: [0, 1, 2, 3, 4]
                .map(|mark| [0, 1].map(|axis| share(at[axis] + cell[6 + mark * 2 + axis], axis))),
            sure,
        });
    }
    faces
}

/// Оставляет по одной рамке на лицо, самые уверенные первыми.
pub(super) fn single(mut faces: Vec<Face>) -> Vec<Face> {
    faces.sort_by(|a, b| b.sure.total_cmp(&a.sure));
    let mut kept: Vec<Face> = Vec::new();
    for face in faces {
        if kept.iter().all(|known| shared(known, &face) < SAME) {
            kept.push(face);
        }
    }
    kept
}

/// Общая площадь двух рамок в долях площади, которую они накрывают вместе.
fn shared(one: &Face, other: &Face) -> f32 {
    let common = [0, 1].map(|axis| {
        let end = |face: &Face| face.corner[axis] + face.size[axis];
        (end(one).min(end(other)) - one.corner[axis].max(other.corner[axis])).max(0.0)
    });
    let area = |[width, height]: [f32; 2]| width * height;
    let common = area(common);
    common / (area(one.size) + area(other.size) - common).max(f32::MIN_POSITIVE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: Grid = Grid {
        width: 4,
        height: 2,
    };
    const INPUT: Grid = Grid {
        width: 64,
        height: 32,
    };

    fn silent() -> Vec<f32> {
        let mut cell = [0.0; ANSWER as usize];
        (cell[0], cell[1]) = (-9.0, -9.0);
        cell.repeat(GRID.places() as usize)
    }

    #[test]
    fn a_cell_tells_where_its_face_is() {
        let mut numbers = silent();
        // Клетка в столбце 2 строки 1 по 16 точек: середина сдвинута на полклетки, лицо 32 на 16 точек.
        let cell = &mut numbers[6 * 16..7 * 16];
        cell[..6].copy_from_slice(&[9.0, 9.0, 0.5, 0.5, 2f32.ln(), 0.0]);
        let faces = read(&numbers, (GRID, 16), INPUT, 0.6);
        assert_eq!(faces.len(), 1);
        let near = |a: [f32; 2], b: [f32; 2]| (0..2).all(|axis| (a[axis] - b[axis]).abs() < 1e-5);
        assert!(
            near(faces[0].corner, [24.0 / 64.0, 16.0 / 32.0]),
            "{faces:?}"
        );
        assert!(near(faces[0].size, [0.5, 0.5]), "{faces:?}");
        assert!(near(faces[0].marks[0], [0.5, 0.5]), "{faces:?}");
        // Порог выше уверенности — лица нет; испорченное число лицом не становится.
        assert!(read(&numbers, (GRID, 16), INPUT, 0.9999).is_empty());
        numbers[6 * 16] = f32::NAN;
        assert!(
            read(&numbers, (GRID, 16), INPUT, 0.0)
                .iter()
                .all(|face| face.sure < 0.1)
        );
    }

    #[test]
    fn one_face_seen_twice_stays_one_and_neighbors_stay_two() {
        let face = |left, sure| Face {
            corner: [left, 0.2],
            size: [0.1, 0.2],
            marks: [[0.0; 2]; 5],
            sure,
        };
        let kept = single(vec![face(0.1, 0.7), face(0.12, 0.9), face(0.19, 0.8)]);
        let left: Vec<f32> = kept.iter().map(|face| face.corner[0]).collect();
        assert_eq!(left, [0.12, 0.19]);
    }
}
