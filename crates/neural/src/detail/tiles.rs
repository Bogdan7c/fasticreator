//! Кадр по плиткам. Плитки одного размера, заходят друг на друга и покрывают кадр целиком: сеть собрана под один
//! размер, а границу между соседями прячет плавный переход.
use crate::picture::Grid;
use gpu::Size;

/// Свёртка ведёт точки четвёрками, поэтому стороны плитки делятся на 8.
const STEP: u32 = 8;
/// Самая длинная сторона плитки. Ответ бывает вчетверо длиннее, и вся работа над плиткой должна влезать в память
/// рядом с монтажом.
const LARGEST: u32 = 392;
/// На сколько соседние плитки заходят друг на друга, самое меньшее.
pub(super) const OVERLAP: u32 = 32;

/// Размер плитки и левые верхние углы.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Tiles {
    pub(super) grid: Grid,
    pub(super) corners: Vec<[u32; 2]>,
}

impl Tiles {
    pub(super) fn over(frame: Size) -> Self {
        let (width, across) = cut(frame.width);
        let (height, down) = cut(frame.height);
        let corners = down
            .iter()
            .flat_map(|y| across.iter().map(move |x| [*x, *y]));
        Self {
            grid: Grid { width, height },
            corners: corners.collect(),
        }
    }
}

/// Режет одну сторону кадра: длина плитки и где каждая начинается.
fn cut(side: u32) -> (u32, Vec<u32>) {
    let count = side
        .saturating_sub(OVERLAP)
        .div_ceil(LARGEST - OVERLAP)
        .max(1);
    // Переходы считаются дважды, их делят на всех. Округление вверх только расширяет переход.
    let length = (side + OVERLAP * (count - 1))
        .div_ceil(count)
        .next_multiple_of(STEP);
    let spare = side.saturating_sub(length);
    let starts = (0..count).map(|number| spare * number / (count - 1).max(1));
    (length, starts.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_any_frame_and_overlap() {
        for side in [1, 7, 8, 200, 392, 393, 720, 1080, 1088, 1920, 2160, 3840] {
            let (length, starts) = cut(side);
            assert!(
                length.is_multiple_of(STEP) && length <= LARGEST,
                "{side}: {length}"
            );
            assert_eq!(starts[0], 0);
            assert!(starts[starts.len() - 1] + length >= side, "{side}");
            for pair in starts.windows(2) {
                assert!(pair[0] + length >= pair[1] + OVERLAP, "{side}: {starts:?}");
            }
        }
    }

    #[test]
    fn full_hd_is_cut_with_little_waste() {
        let tiles = Tiles::over(Size {
            width: 1920,
            height: 1080,
        });
        let seen = tiles.grid.places() * tiles.corners.len() as u32;
        println!("{:?}, плиток {}", tiles.grid, tiles.corners.len());
        assert!(f64::from(seen) < 1.2 * f64::from(1920 * 1080));
    }
}
