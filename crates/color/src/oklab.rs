//! Оттенок, насыщенность и яркость так, как их различает глаз: пространство Oklab
//! (Бьёрн Оттоссон, 2020). В нём поворот оттенка не меняет яркость, а умножение света на число —
//! ни оттенка, ни насыщенности, поэтому один и тот же цвет в тени и на солнце остаётся собой.
use crate::{Matrix, Rgb, decode, encode};

/// Свет в основных цветах [`WORKING`] → три вида колбочек.
pub const TO_CONES: Matrix = Matrix::of([
    [0.412_221_470_8, 0.536_332_536_3, 0.051_445_992_9],
    [0.211_903_498_2, 0.680_699_545_1, 0.107_396_956_6],
    [0.088_302_461_9, 0.281_718_837_6, 0.629_978_700_5],
]);
/// Кубические корни колбочек → яркость и две оси цвета: к красному и к жёлтому.
pub const CONES_TO_OKLAB: Matrix = Matrix::of([
    [0.210_454_255_3, 0.793_617_785_0, -0.004_072_046_8],
    [1.977_998_495_1, -2.428_592_205_0, 0.450_593_709_9],
    [0.025_904_037_1, 0.782_771_766_2, -0.808_675_766_0],
]);

/// Яркость, ось к красному, ось к жёлтому.
pub fn to_oklab(light: Rgb) -> [f64; 3] {
    CONES_TO_OKLAB.apply(TO_CONES.apply(light).map(f64::cbrt))
}

pub fn from_oklab(lab: [f64; 3]) -> Rgb {
    let cones = CONES_TO_OKLAB.inverse().apply(lab);
    TO_CONES.inverse().apply(cones.map(|cone| cone.powi(3)))
}

/// Угол красного экрана в долях оборота: с него начинается круг оттенков.
pub fn red_turn() -> f64 {
    turn(to_oklab([1.0, 0.0, 0.0]))
}

fn turn([_, red, yellow]: [f64; 3]) -> f64 {
    yellow.atan2(red) / std::f64::consts::TAU
}

/// Место цвета на круге оттенков от 0 до 1: 0 — красный, дальше жёлтый, зелёный, синий.
/// Цвет — сигнал экрана. `None` — он серый, оттенка у него нет.
pub fn hue_place(signal: Rgb) -> Option<f64> {
    /// Меньшая цветность — это уже погрешность восьмибитного серого.
    const VISIBLE: f64 = 0.004;
    let lab = to_oklab(signal.map(decode));
    let is_colored = lab[1].hypot(lab[2]) >= VISIBLE;
    is_colored.then(|| (turn(lab) - red_turn()).rem_euclid(1.0))
}

/// Цвет экрана с этим оттенком, яркостью `lightness` и цветностью `chroma`, сигнал экрана. Если
/// экран такой насыщенности не показывает, цвет бледнее, а оттенок прежний.
pub fn color_of_hue(place: f64, lightness: f64, chroma: f64) -> Rgb {
    let (yellow, red) = ((place + red_turn()) * std::f64::consts::TAU).sin_cos();
    let light = |chroma: f64| from_oklab([lightness, red * chroma, yellow * chroma]);
    let fits = |chroma: f64| light(chroma).iter().all(|part| (0.0..=1.0).contains(part));
    if fits(chroma) {
        return light(chroma).map(encode);
    }
    // Половинное деление: граница охвата простой формулы не имеет.
    let (mut inside, mut outside) = (0.0, chroma);
    for _ in 0..20 {
        let middle = (inside + outside) / 2.0;
        if fits(middle) {
            inside = middle;
        } else {
            outside = middle;
        }
    }
    light(inside).map(encode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WORKING;

    /// Числа из статьи автора пространства.
    #[test]
    fn known_colours_have_their_published_places() {
        let white = to_oklab([1.0; 3]);
        assert!((white[0] - 1.0).abs() < 1e-4 && white[1].hypot(white[2]) < 1e-4);
        let red = to_oklab([1.0, 0.0, 0.0]);
        for (actual, expected) in red.iter().zip([0.627_955, 0.224_863, 0.125_846]) {
            assert!((actual - expected).abs() < 1e-4, "{red:?}");
        }
    }

    #[test]
    fn colours_return_even_outside_the_screen() {
        for color in [[0.2, 0.5, 0.9], [6.0, 0.1, 0.0], [-0.1, 0.4, 0.2], [0.0; 3]] {
            let back = from_oklab(to_oklab(color));
            for (part, expected) in back.iter().zip(color) {
                assert!((part - expected).abs() < 1e-6, "{color:?}: {back:?}");
            }
        }
    }

    #[test]
    fn exposure_does_not_move_the_hue() {
        let color = [0.6, 0.3, 0.2];
        let [bright, dark] = [2.0, 0.1].map(|gain| {
            let [lightness, red, yellow] = to_oklab(color.map(|part| part * gain));
            [red / lightness, yellow / lightness]
        });
        assert!((bright[0] - dark[0]).abs() < 1e-9 && (bright[1] - dark[1]).abs() < 1e-9);
    }

    #[test]
    fn the_hue_circle_starts_at_red_and_every_place_has_its_colour() {
        assert_eq!(hue_place([0.5; 3]), None);
        let red = hue_place([0.8, 0.0, 0.0]).unwrap();
        assert!(red.min(1.0 - red) < 0.02, "{red}");
        let ordered = [[1.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(hue_place);
        assert!(ordered.is_sorted(), "{ordered:?}");
        for step in 0..24 {
            let place = f64::from(step) / 24.0;
            let back = hue_place(color_of_hue(place, 0.7, 0.3)).unwrap();
            let gap = (back - place).rem_euclid(1.0);
            assert!(gap.min(1.0 - gap) < 1e-4, "{place}: {back}");
        }
    }

    /// Матрица выписана для основных цветов обычного экрана: рабочие цвета обязаны быть ими же.
    #[test]
    fn the_matrix_belongs_to_the_working_colours() {
        assert_eq!(WORKING, crate::BT709);
    }
}
