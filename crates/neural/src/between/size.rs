//! В каком размере сеть смотрит на кадры. Сдвиги она находит на уменьшенных, а точки берутся с настоящих, поэтому
//! большой кадр от уменьшения чёткости не теряет.
use crate::picture::Grid;
use gpu::Size;

/// Сеть уменьшает картинку в 64 раза, поэтому стороны делятся на 64. Лишнее занимает растянутый край.
const STEP: u32 = 64;
/// Больше точек не помещается в одно задание видеокарты: групп по 64 вычисления Vulkan обещает не больше 65 535,
/// а на точку их уходит два. Кадр 1920 × 1080 проходит целиком.
const MOST_PLACES: u64 = 65_535 * 64 / 2;

/// Размер картинки для сети.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Look {
    /// Вся картинка вместе с растянутым краем.
    pub(crate) whole: Grid,
    /// Сколько в ней занимает кадр, начиная с левого верхнего угла.
    pub(crate) frame: Grid,
}

impl Look {
    /// `longest` — желаемая длинная сторона. Больше самого кадра и больше возможного не станет.
    pub(crate) fn at(picture: Size, longest: u32) -> Self {
        let [width, height] = [picture.width.max(1), picture.height.max(1)];
        let mut side = longest.clamp(STEP, width.max(height).max(STEP));
        loop {
            let look = Self::with_side([width, height], side);
            let is_smallest = side <= STEP;
            if u64::from(look.whole.places()) <= MOST_PLACES || is_smallest {
                return look;
            }
            side -= STEP.min(side - STEP);
        }
    }

    fn with_side([width, height]: [u32; 2], side: u32) -> Self {
        let share = (f64::from(side) / f64::from(width.max(height))).min(1.0);
        let shrunk = |side: u32| ((f64::from(side) * share).round() as u32).max(1);
        let frame = Grid {
            width: shrunk(width),
            height: shrunk(height),
        };
        Self {
            whole: Grid {
                width: frame.width.next_multiple_of(STEP),
                height: frame.height.next_multiple_of(STEP),
            },
            frame,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(width: u32, height: u32, longest: u32) -> [u32; 4] {
        let Look { whole, frame } = Look::at(Size { width, height }, longest);
        [whole.width, whole.height, frame.width, frame.height]
    }

    #[test]
    fn full_hd_is_seen_point_by_point() {
        assert_eq!(at(1920, 1080, 1920), [1920, 1088, 1920, 1080]);
        assert_eq!(at(1080, 1920, 1920), [1088, 1920, 1080, 1920]);
        // Маленький кадр не растягивают.
        assert_eq!(at(640, 360, 1920), [640, 384, 640, 360]);
    }

    #[test]
    fn a_large_frame_shrinks_until_it_fits_and_a_silly_wish_is_limited() {
        assert_eq!(at(3840, 2160, 1920), [1920, 1088, 1920, 1080]);
        for (width, height) in [(3840, 2160), (4096, 4096), (7680, 1080), (1, 1), (5000, 3)] {
            for longest in [0, 100, 1920, u32::MAX] {
                let [whole_width, whole_height, ..] = at(width, height, longest);
                assert!(u64::from(whole_width * whole_height) <= MOST_PLACES);
                assert!(whole_width.is_multiple_of(STEP) && whole_height.is_multiple_of(STEP));
            }
        }
    }
}
