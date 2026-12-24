//! Места плиток. Сеть учила их на своей сетке, а кадр поделён иначе, поэтому таблица
//! растягивается плавной кривой.
use crate::picture::Grid;

/// Растягивает квадратную таблицу `side × side` по `width` чисел на место до размеров `grid`.
/// `extra` — добавка к размеру новой сетки: с ней учили веса DINO, у остальных её нет.
pub(crate) fn stretched(known: &[f32], side: u32, width: u32, grid: Grid, extra: f64) -> Vec<f32> {
    let across = mixes(side, grid.width, extra);
    let down = mixes(side, grid.height, extra);
    let mut places = Vec::with_capacity((grid.places() * width) as usize);
    for (rows, columns) in down
        .iter()
        .flat_map(|rows| across.iter().map(move |columns| (rows, columns)))
    {
        for channel in 0..width {
            let row_sum = |row: u32| -> f64 {
                let number = |(column, share): &(u32, f64)| {
                    f64::from(known[((row * side + column) * width + channel) as usize]) * share
                };
                columns.iter().map(number).sum()
            };
            let sum: f64 = rows.iter().map(|(row, share)| row_sum(*row) * share).sum();
            places.push(sum as f32);
        }
    }
    places
}

/// Из каких четырёх старых мест и с какой долей складывается каждое новое.
fn mixes(old: u32, new: u32, extra: f64) -> Vec<[(u32, f64); 4]> {
    let step = f64::from(old) / (f64::from(new) + extra);
    (0..new)
        .map(|place| {
            let at = (f64::from(place) + 0.5) * step - 0.5;
            let first = at.floor();
            let past = at - first;
            [-1.0, 0.0, 1.0, 2.0].map(|shift| {
                let near = (first + shift).clamp(0.0, f64::from(old - 1));
                (near as u32, pull(past - shift))
            })
        })
        .collect()
}

/// Доля точки на расстоянии `away`: кубическая кривая, та же, что у PyTorch.
fn pull(away: f64) -> f64 {
    const BEND: f64 = -0.75;
    let away = away.abs();
    if away <= 1.0 {
        ((BEND + 2.0) * away - (BEND + 3.0)) * away * away + 1.0
    } else if away < 2.0 {
        (((away - 5.0) * away + 8.0) * away - 4.0) * BEND
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_always_make_a_whole() {
        for mix in mixes(37, 80, 0.1).iter().chain(&mixes(14, 32, 0.0)) {
            let whole: f64 = mix.iter().map(|(_, share)| share).sum();
            assert!((whole - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_flat_table_stays_flat() {
        let known: Vec<f32> = (0..9).flat_map(|_| [3.0, -1.0]).collect();
        let grid = Grid {
            width: 5,
            height: 2,
        };
        let places = stretched(&known, 3, 2, grid, 0.0);
        assert_eq!(places.len(), 20);
        assert!(
            places
                .as_chunks::<2>()
                .0
                .iter()
                .all(|[a, b]| { (a - 3.0).abs() < 1e-6 && (b + 1.0).abs() < 1e-6 })
        );
    }
}
