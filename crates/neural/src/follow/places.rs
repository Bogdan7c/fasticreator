//! Таблицы мест: числа, по которым сеть отличает одну точку от другой.
use std::f32::consts::TAU;

/// Волны разной длины: первая половина каналов говорит о строке, вторая о столбце.
pub(super) fn waves(side: u32, width: u32) -> Vec<f32> {
    const LONGEST: f32 = 10_000.0;
    let half = width / 2;
    let wave = |place: u32, channel: u32| {
        // Последнее место — ровно полный круг.
        let angle = (place + 1) as f32 / (side as f32 + 1e-6) * TAU;
        let angle = angle / LONGEST.powf((channel / 2 * 2) as f32 / half as f32);
        if channel.is_multiple_of(2) {
            angle.sin()
        } else {
            angle.cos()
        }
    };
    let mut table = Vec::with_capacity((side * side * width) as usize);
    for row in 0..side {
        for column in 0..side {
            table.extend((0..half).map(|channel| wave(row, channel)));
            table.extend((0..half).map(|channel| wave(column, channel)));
        }
    }
    table
}

/// Места всех точек через случайные направления, с которыми сеть училась. В `directions` —
/// сначала доли столбца, потом доли строки. Так же сеть узнаёт углы рамки, но их считает шейдер.
pub(super) fn directed(side: u32, directions: &[f32]) -> Vec<f32> {
    let (columns, rows) = directions.split_at(directions.len() / 2);
    let mut table = Vec::with_capacity((side * side) as usize * directions.len());
    let place = |index: u32| (index as f32 + 0.5) / side as f32 * 2.0 - 1.0;
    for row in 0..side {
        for column in 0..side {
            let angles = columns
                .iter()
                .zip(rows)
                .map(|(x, y)| (place(column) * x + place(row) * y) * TAU);
            table.extend(angles.clone().map(f32::sin));
            table.extend(angles.map(f32::cos));
        }
    }
    table
}
