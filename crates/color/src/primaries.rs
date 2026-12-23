//! Цветовые пространства: какими красным, зелёным, синим и белым описан цвет.
use crate::Rgb;

/// Цвет без яркости: место на диаграмме CIE 1931.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chromaticity {
    pub x: f64,
    pub y: f64,
}

/// Основные цвета. Белый у всех пространств модуля один — дневной [`WHITE`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Primaries {
    pub red: Chromaticity,
    pub green: Chromaticity,
    pub blue: Chromaticity,
}

const fn at(x: f64, y: f64) -> Chromaticity {
    Chromaticity { x, y }
}

/// Дневной белый: им пользуются всё видео и все экраны.
const WHITE: Chromaticity = at(0.3127, 0.3290);

/// Обычное видео и обычные экраны.
pub const BT709: Primaries = Primaries {
    red: at(0.640, 0.330),
    green: at(0.300, 0.600),
    blue: at(0.150, 0.060),
};
/// Широкий охват: HDR-видео.
pub const BT2020: Primaries = Primaries {
    red: at(0.708, 0.292),
    green: at(0.170, 0.797),
    blue: at(0.131, 0.046),
};
/// Экраны и камеры телефонов.
pub const DISPLAY_P3: Primaries = Primaries {
    red: at(0.680, 0.320),
    green: at(0.265, 0.690),
    blue: at(0.150, 0.060),
};

/// Охваты камер из документов производителей. Их основные цвета часто лежат за пределами видимого:
/// так в треугольник помещается всё, что различает матрица.
pub(crate) mod camera {
    use super::{Primaries, at};

    /// S-Gamut тех же цветов: Sony поменяла только кривую.
    pub const S_GAMUT3: Primaries = Primaries {
        red: at(0.730, 0.280),
        green: at(0.140, 0.855),
        blue: at(0.100, -0.050),
    };
    pub const S_GAMUT3_CINE: Primaries = Primaries {
        red: at(0.766, 0.275),
        green: at(0.225, 0.800),
        blue: at(0.089, -0.087),
    };
    pub const CINEMA_GAMUT: Primaries = Primaries {
        red: at(0.740, 0.270),
        green: at(0.170, 1.140),
        blue: at(0.080, -0.100),
    };
    pub const V_GAMUT: Primaries = Primaries {
        red: at(0.730, 0.280),
        green: at(0.165, 0.840),
        blue: at(0.100, -0.030),
    };
    pub const F_GAMUT_C: Primaries = Primaries {
        red: at(0.7347, 0.2653),
        green: at(0.0263, 0.9737),
        blue: at(0.1173, -0.0224),
    };
    pub const D_GAMUT: Primaries = Primaries {
        red: at(0.710, 0.310),
        green: at(0.210, 0.880),
        blue: at(0.090, -0.080),
    };
    pub const WIDE_GAMUT3: Primaries = Primaries {
        red: at(0.6840, 0.3130),
        green: at(0.2210, 0.8480),
        blue: at(0.0861, -0.1020),
    };
    pub const WIDE_GAMUT4: Primaries = Primaries {
        red: at(0.7347, 0.2653),
        green: at(0.1424, 0.8576),
        blue: at(0.0991, -0.0308),
    };
    pub const RED_WIDE_GAMUT: Primaries = Primaries {
        red: at(0.780_308, 0.304_253),
        green: at(0.121_595, 1.493_994),
        blue: at(0.095_612, -0.084_589),
    };
    pub const FILM_GAMUT5: Primaries = Primaries {
        red: at(0.717_721_5, 0.317_118_1),
        green: at(0.228_041, 0.861_569),
        blue: at(0.100_584_1, -0.082_045_2),
    };
    pub const DAVINCI_GAMUT: Primaries = Primaries {
        red: at(0.8000, 0.3130),
        green: at(0.1682, 0.9877),
        blue: at(0.0790, -0.1155),
    };
}

/// Линейный перевод цвета; строки дают новые красный, зелёный и синий.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix([[f64; 3]; 3]);

impl Matrix {
    pub(crate) const fn of(rows: [[f64; 3]; 3]) -> Self {
        Self(rows)
    }

    pub const fn rows(&self) -> &[[f64; 3]; 3] {
        &self.0
    }

    pub fn apply(&self, color: Rgb) -> Rgb {
        self.0
            .map(|row| row.iter().zip(color).map(|(a, b)| a * b).sum())
    }

    /// Сначала `first`, затем этот перевод.
    fn after(&self, first: &Self) -> Self {
        let column = |index: usize| first.0.map(|row| row[index]);
        let columns = [0, 1, 2].map(|index| self.apply(column(index)));
        Self([0, 1, 2].map(|row| columns.map(|column| column[row])))
    }

    fn diagonal(values: Rgb) -> Self {
        let mut rows = [[0.0; 3]; 3];
        for (index, value) in values.into_iter().enumerate() {
            rows[index][index] = value;
        }
        Self(rows)
    }

    /// Обратный перевод. Матрицы этого модуля обратимы всегда: их основные цвета не лежат на
    /// одной прямой.
    pub fn inverse(&self) -> Self {
        let m = &self.0;
        // Алгебраическое дополнение; номера по кругу сами дают нужный знак.
        let cofactor = |row: usize, column: usize| {
            let (r1, r2) = ((row + 1) % 3, (row + 2) % 3);
            let (c1, c2) = ((column + 1) % 3, (column + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let determinant: f64 = (0..3)
            .map(|column| m[0][column] * cofactor(0, column))
            .sum();
        Self([0, 1, 2].map(|row| [0, 1, 2].map(|column| cofactor(column, row) / determinant)))
    }
}

impl Chromaticity {
    /// Цвет единичной яркости в CIE XYZ.
    fn xyz(self) -> Rgb {
        [self.x / self.y, 1.0, (1.0 - self.x - self.y) / self.y]
    }
}

impl Primaries {
    fn to_xyz(self) -> Matrix {
        let columns = [self.red, self.green, self.blue].map(Chromaticity::xyz);
        let unscaled = Matrix([0, 1, 2].map(|row| columns.map(|column| column[row])));
        // Все три цвета вместе обязаны дать белый.
        let strength = unscaled.inverse().apply(WHITE.xyz());
        unscaled.after(&Matrix::diagonal(strength))
    }

    /// Доли красного, зелёного и синего в яркости.
    pub fn luminance_weights(self) -> Rgb {
        self.to_xyz().0[1]
    }

    /// Яркость цвета: белый с единицей в каждом канале даёт единицу.
    pub fn luminance(self, color: Rgb) -> f64 {
        let weights = self.luminance_weights();
        color.iter().zip(weights).map(|(a, b)| a * b).sum()
    }
}

/// Перевод света из одного пространства в другое. Белый у них общий, поэтому белое остаётся
/// белым.
pub fn conversion(from: Primaries, to: Primaries) -> Matrix {
    to.to_xyz().inverse().after(&from.to_xyz())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WORKING;

    fn close(actual: &Matrix, expected: [[f64; 3]; 3], tolerance: f64) {
        for (actual, expected) in actual
            .rows()
            .iter()
            .flatten()
            .zip(expected.iter().flatten())
        {
            assert!(
                (actual - expected).abs() < tolerance,
                "{actual} вместо {expected}"
            );
        }
    }

    /// Числа из опубликованных стандартов, а не из этого же кода.
    #[test]
    fn known_conversions_match_the_published_ones() {
        // ITU-R BT.2087.
        close(
            &conversion(BT709, BT2020),
            [
                [0.6274, 0.3293, 0.0433],
                [0.0691, 0.9195, 0.0114],
                [0.0164, 0.0880, 0.8956],
            ],
            1e-4,
        );
        let weights = BT709.luminance_weights();
        for (actual, expected) in weights.into_iter().zip([0.2126, 0.7152, 0.0722]) {
            assert!((actual - expected).abs() < 1e-4);
        }
    }

    #[test]
    fn white_stays_white_and_the_way_back_is_exact() {
        for space in [BT709, BT2020, DISPLAY_P3] {
            let white = conversion(space, WORKING).apply([1.0; 3]);
            assert!(white.iter().all(|value| (value - 1.0).abs() < 1e-12));
            let there_and_back = conversion(WORKING, space).after(&conversion(space, WORKING));
            close(
                &there_and_back,
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                1e-12,
            );
        }
    }
}
