//! Файлы .cube: описание Adobe и дополнения Resolve, где кривая и куб лежат в одном файле.
use super::{Domain, RawStage};
use crate::log::{TOP_CODE, VIDEO_BLACK_CODE, VIDEO_CODES};
use std::{error::Error, fmt};

/// Почему таблицей воспользоваться нельзя.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LutError {
    /// Это не файл .cube: размера таблицы в нём нет.
    NoTable,
    /// Строка файла, которую не прочитать. Счёт с единицы.
    BadLine(usize),
    WrongSize(u32),
    WrongCount {
        expected: usize,
        found: usize,
    },
    /// Верхняя граница входа не выше нижней.
    WrongRange,
    /// В проекте вместо числа записана бесконечность или не число.
    NotFinite,
}

impl fmt::Display for LutError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoTable => out.write_str("в файле нет размера таблицы"),
            Self::BadLine(line) => write!(out, "непонятная строка {line}"),
            Self::WrongSize(size) => write!(out, "размер таблицы {size} не поддерживается"),
            Self::WrongCount { expected, found } => {
                write!(out, "в таблице {found} цветов вместо {expected}")
            }
            Self::WrongRange => out.write_str("границы входа перепутаны"),
            Self::NotFinite => out.write_str("в таблице не число"),
        }
    }
}

impl Error for LutError {}

/// Что записано до чисел таблицы.
#[derive(Default)]
struct Header {
    curve_points: Option<u32>,
    cube_side: Option<u32>,
    /// Границы входа из описания Adobe: относятся к первой ступени файла.
    low: Option<[f32; 3]>,
    high: Option<[f32; 3]>,
    /// Границы Resolve, свои у каждой ступени.
    curve_range: Option<Domain>,
    cube_range: Option<Domain>,
    /// Таблица ждёт или отдаёт коды файла, где чёрный — 64, а не ноль.
    takes_codes: bool,
    gives_codes: bool,
}

/// Кривая и куб в том порядке, в каком они применяются.
pub(super) fn parse(text: &str) -> Result<(Option<RawStage>, Option<RawStage>), LutError> {
    let mut header = Header::default();
    let mut colors = Vec::new();
    // Метка кодировки в начале файла прилипла бы к первому слову.
    let text = text.trim_start_matches('\u{feff}');
    for (index, line) in text.lines().enumerate() {
        let bad = || LutError::BadLine(index + 1);
        let line = line.trim();
        let word = line.split_whitespace().next().unwrap_or_default();
        let values = line[word.len()..].trim();
        match word {
            "LUT_1D_SIZE" => header.curve_points = Some(values.parse().map_err(|_| bad())?),
            "LUT_3D_SIZE" => header.cube_side = Some(values.parse().map_err(|_| bad())?),
            "DOMAIN_MIN" => header.low = Some(numbers(values).ok_or_else(bad)?),
            "DOMAIN_MAX" => header.high = Some(numbers(values).ok_or_else(bad)?),
            "LUT_1D_INPUT_RANGE" => header.curve_range = Some(range(values).ok_or_else(bad)?),
            "LUT_3D_INPUT_RANGE" => header.cube_range = Some(range(values).ok_or_else(bad)?),
            "LUT_IN_VIDEO_RANGE" => header.takes_codes = true,
            "LUT_OUT_VIDEO_RANGE" => header.gives_codes = true,
            // Числа таблицы. Остальное — название, пояснения и пустые строки.
            _ if word
                .starts_with(|first: char| first.is_ascii_digit() || "+-.".contains(first)) =>
            {
                colors.push(numbers(line).ok_or_else(bad)?);
            }
            _ => {}
        }
    }
    header.stages(colors)
}

impl Header {
    fn stages(
        self,
        mut colors: Vec<[f32; 3]>,
    ) -> Result<(Option<RawStage>, Option<RawStage>), LutError> {
        let first = Domain {
            low: self.low.unwrap_or(Domain::UNIT.low),
            high: self.high.unwrap_or(Domain::UNIT.high),
        };
        // Числа кривой всегда идут первыми, остаток принадлежит кубу.
        let points = self.curve_points.unwrap_or(0) as usize;
        let of_cube = if self.cube_side.is_some() {
            colors.split_off(points.min(colors.len()))
        } else {
            Vec::new()
        };
        let mut curve = self.curve_points.map(|side| RawStage {
            side,
            domain: self.curve_range.unwrap_or(first),
            colors,
        });
        let before_cube = if curve.is_some() { Domain::UNIT } else { first };
        let mut cube = self.cube_side.map(|side| RawStage {
            side,
            domain: self.cube_range.unwrap_or(before_cube),
            colors: of_cube,
        });
        let entrance = curve.as_mut().or(cube.as_mut());
        if let Some(stage) = entrance.filter(|_| self.takes_codes) {
            stage.domain.low = stage.domain.low.map(signal_of_code);
            stage.domain.high = stage.domain.high.map(signal_of_code);
        }
        let exit = cube.as_mut().or(curve.as_mut());
        if let Some(stage) = exit.filter(|_| self.gives_codes) {
            for color in &mut stage.colors {
                *color = color.map(signal_of_code);
            }
        }
        Ok((curve, cube))
    }
}

/// Код файла, делённый на 1023, в сигнал от чёрного до белого.
fn signal_of_code(code: f32) -> f32 {
    ((f64::from(code) * TOP_CODE - VIDEO_BLACK_CODE) / VIDEO_CODES) as f32
}

fn numbers<const COUNT: usize>(text: &str) -> Option<[f32; COUNT]> {
    let mut words = text.split_whitespace();
    let mut found = [0.0_f32; COUNT];
    for number in &mut found {
        *number = words.next()?.parse().ok()?;
        if !number.is_finite() {
            return None;
        }
    }
    words.next().is_none().then_some(found)
}

fn range(text: &str) -> Option<Domain> {
    let [low, high] = numbers(text)?;
    Some(Domain {
        low: [low; 3],
        high: [high; 3],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Lut;

    fn lut(text: &str) -> Result<Lut, LutError> {
        Lut::from_cube_file("test".into(), text)
    }

    const CORNERS: &str = "0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

    #[test]
    fn a_cube_keeps_the_order_of_the_file() {
        let head = "\u{feff}TITLE \"0 1 2\"\r\n# comment 1 2 3\r\n\r\nLUT_3D_SIZE\t2\r\n";
        let lut = lut(&format!("{head}{CORNERS}")).unwrap();
        assert!(lut.curve().is_none());
        assert_eq!(lut.apply([1.0, 0.0, 0.0]), [1.0, 0.0, 0.0]);
        assert_eq!(lut.apply([0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_curve_alone_is_a_table_too() {
        let lut = lut("LUT_1D_SIZE 3\nDOMAIN_MAX 2 2 2\n0 0 0\n0.2 0.5 1\n1 1 1\n").unwrap();
        assert!(lut.cube().is_none());
        let [red, green, blue] = lut.apply([1.0, 1.0, 1.0]);
        assert!((red - 0.2).abs() < 1e-6 && (green - 0.5).abs() < 1e-6 && blue == 1.0);
    }

    /// Файл Resolve: у кривой и куба свои границы, числа кривой идут первыми.
    #[test]
    fn a_curve_and_a_cube_share_one_file() {
        let head = "LUT_1D_SIZE 2\nLUT_1D_INPUT_RANGE 0.0 4.0\nLUT_3D_SIZE 2\nLUT_3D_INPUT_RANGE 0.0 1.0\n";
        let lut = lut(&format!("{head}0 0 0\n1 1 1\n{CORNERS}")).unwrap();
        assert_eq!(lut.curve().unwrap().colors().len(), 2);
        assert_eq!(lut.cube().unwrap().colors().len(), 8);
        assert_eq!(lut.apply([1.0, 2.0, 4.0]), [0.25, 0.5, 1.0]);
    }

    /// Таблица для кодов файла: чёрный приходит и уходит как 64 из 1023.
    #[test]
    fn file_codes_become_a_signal() {
        let flags = "LUT_IN_VIDEO_RANGE\nLUT_OUT_VIDEO_RANGE\n";
        let lut = lut(&format!("LUT_3D_SIZE 2\n{flags}{CORNERS}")).unwrap();
        for signal in [0.0, 0.18, 1.0] {
            let [red, ..] = lut.apply([signal; 3]);
            assert!((red - signal).abs() < 1e-6, "{red} вместо {signal}");
        }
    }

    #[test]
    fn broken_files_say_what_is_wrong() {
        for (text, error) in [
            ("hello", LutError::NoTable),
            ("0 0 0\n1 1 1\n", LutError::NoTable),
            ("LUT_3D_SIZE two\n", LutError::BadLine(1)),
            ("LUT_3D_SIZE 2\n0 0\n", LutError::BadLine(2)),
            ("LUT_3D_SIZE 2\n0 0 0 0\n", LutError::BadLine(2)),
            ("LUT_3D_SIZE 2\n0 0 1e999\n", LutError::BadLine(2)),
            ("LUT_3D_SIZE 500\n", LutError::WrongSize(500)),
            (
                "LUT_3D_SIZE 2\n0 0 0\n",
                LutError::WrongCount {
                    expected: 8,
                    found: 1,
                },
            ),
            (
                "LUT_1D_SIZE 2\nDOMAIN_MAX 0 1 1\n0 0 0\n1 1 1\n",
                LutError::WrongRange,
            ),
        ] {
            assert_eq!(lut(text).unwrap_err(), error, "{text}");
        }
    }
}
