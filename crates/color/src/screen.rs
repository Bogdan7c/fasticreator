//! Показ света на обычном экране и путь обратно.
use crate::{BT709, Primaries, Rgb, Tone, decode, encode};

/// Основные цвета, в которых хранится и правится свет: те же, что у обычного экрана. В более
/// широких поканальные правки уводят красный в малиновый, а насыщенные цвета и здесь не теряются:
/// у них просто есть отрицательные каналы.
pub const WORKING: Primaries = BT709;

/// Цвет, которого экран показать не может, помещается в 0..1. Слишком насыщенный бледнеет без
/// потери яркости, а слишком яркий темнеет без потери оттенка.
pub fn fit_screen(color: Rgb) -> Rgb {
    let lowest = color[0].min(color[1]).min(color[2]);
    let mut fitted = color;
    if lowest < 0.0 {
        let gray = WORKING.luminance(color).max(0.0);
        let share = gray / (gray - lowest);
        fitted = color.map(|value| (gray + (value - gray) * share).max(0.0));
    }
    let strongest = fitted[0].max(fitted[1]).max(fitted[2]);
    fitted.map(|value| value / strongest.max(1.0))
}

/// Свет в сигнал экрана от нуля до единицы.
pub fn to_screen(light: Rgb, tone: Tone) -> Rgb {
    fit_screen(tone.compress(light)).map(encode)
}

/// Сигнал экрана в свет. Белый экрана становится самым ярким светом, который экран способен
/// показать: поэтому [`to_screen`] с тем же `tone` возвращает тот же сигнал.
pub fn from_screen(signal: Rgb, tone: Tone) -> Rgb {
    tone.restore(signal.map(|value| decode(value.max(0.0))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BT2020, conversion};

    #[test]
    fn ordinary_video_returns_to_the_screen_unchanged() {
        let steps = [0.0, 0.02, 0.25, 0.5, 0.75, 0.9, 1.0];
        for red in steps {
            for green in steps {
                for blue in steps {
                    let signal = [red, green, blue];
                    let shown = to_screen(from_screen(signal, Tone::SCREEN), Tone::SCREEN);
                    for (after, before) in shown.into_iter().zip(signal) {
                        assert!((after - before).abs() < 1e-9, "{signal:?}: {after}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_colour_the_screen_cannot_show_fits_into_it() {
        // Синий HDR насыщеннее экранного: бледнеет, но не темнеет.
        let wide = conversion(BT2020, WORKING).apply([0.0, 0.05, 0.5]);
        assert!(wide[0] < 0.0);
        let fitted = fit_screen(wide);
        assert!(fitted.iter().all(|value| (0.0..=1.0).contains(value)));
        assert!(fitted[2] > fitted[1] && fitted[1] > fitted[0]);
        assert!((WORKING.luminance(fitted) - WORKING.luminance(wide)).abs() < 1e-12);
        // Слишком яркий оранжевый остаётся оранжевым.
        assert_eq!(fit_screen([2.0, 1.0, 0.0]), [1.0, 0.5, 0.0]);
    }
}
