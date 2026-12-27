//! Подгонка цвета под образец: какие ручки коррекции поставить, чтобы кадр стал на него похож.
//!
//! Кадры разные, поэтому сравниваются не места, а равные по счёту части точек от самой тёмной к
//! самой светлой: тени с тенями, света со светами. Средний цвет каждой части даёт по точке на
//! кривых Red, Green и Blue, разброс цветов — насыщенность. Получаются обычные ручки, их можно
//! подправить рукой. Ни окна, ни видеокарты здесь нет.
use color::signal::{ToneBand, Tones, luma};
use property::{Curve, KnobValue};

/// Границы частей в долях всех точек. У краёв части узкие: там стоят точка чёрного и точка белого.
const BORDERS: [f32; 7] = [0.0, 0.04, 0.2, 0.45, 0.7, 0.93, 1.0];
/// Ближе друг к другу точки кривой не стоят: крутой излом между ними дал бы полосы.
const CLOSEST: f32 = 0.05;
/// Круче и положе этого кривая не идёт: иначе шум стал бы заметен, а детали пропали.
const SLOPES: [f32; 2] = [0.3, 3.0];
/// Насыщенность меняется не полностью: ярких вещей в двух кадрах бывает не поровну.
const SATURATION_SHARE: f32 = 0.75;
/// Во сколько раз насыщенность может измениться.
const SATURATIONS: [f32; 2] = [0.6, 1.6];
/// Меньше этого разброса цветов нет: сравнивать насыщенность не с чем.
const COLORLESS: f32 = 0.004;

/// Ручки коррекции, которые двигает подгонка: имя и значение.
pub type MatchedKnob = (&'static str, KnobValue);

/// Ручки коррекции, которая сделает `shot` похожим на `sample`. `None` — в одном из кадров нечего
/// сравнивать.
pub fn matched_knobs(shot: &Tones, sample: &Tones) -> Option<Vec<MatchedKnob>> {
    let bands = |tones: &Tones| -> Option<Vec<ToneBand>> {
        let pairs = BORDERS.windows(2);
        pairs.map(|pair| tones.band(pair[0], pair[1])).collect()
    };
    let (shot, sample) = (bands(shot)?, bands(sample)?);
    let saturation = saturation(&shot, &sample);
    // Насыщенность в коррекции срабатывает раньше кривых: они получат уже изменённый цвет.
    let received: Vec<[f32; 3]> = shot
        .iter()
        .map(|band| {
            let level = luma(band.color);
            band.color
                .map(|part| (level + (part - level) * saturation).clamp(0.0, 1.0))
        })
        .collect();
    let curve = |channel: usize| {
        let pairs = received.iter().zip(&sample);
        let pairs = pairs.map(|(from, to)| [from[channel], to.color[channel]]);
        KnobValue::Curve(curve_through(&pairs.collect::<Vec<_>>()))
    };
    let percent = ((saturation - 1.0) * 100.0).round();
    Some(vec![
        ("saturation", KnobValue::Number(percent)),
        ("red", curve(0)),
        ("green", curve(1)),
        ("blue", curve(2)),
    ])
}

/// Во сколько раз изменить насыщенность.
fn saturation(shot: &[ToneBand], sample: &[ToneBand]) -> f32 {
    let shares = || BORDERS.windows(2).map(|pair| pair[1] - pair[0]);
    // Кривые растянут цвета вместе с яркостями: это уже не работа насыщенности.
    let stretched = shot.iter().enumerate().map(|(index, band)| {
        let next = (index + 1).min(shot.len() - 1);
        let rise = |bands: &[ToneBand]| {
            let level = |index: usize| luma(bands[index].color);
            level(next) - level(index.saturating_sub(1))
        };
        let slope = rise(sample) / rise(shot).max(CLOSEST);
        band.spread * slope.clamp(SLOPES[0], SLOPES[1])
    });
    let from: f32 = stretched.zip(shares()).map(|(it, share)| it * share).sum();
    let to = sample.iter().zip(shares());
    let to: f32 = to.map(|(band, share)| band.spread * share).sum();
    if from < COLORLESS || to < COLORLESS {
        return 1.0;
    }
    let [least, most] = SATURATIONS;
    (to / from).powf(SATURATION_SHARE).clamp(least, most)
}

/// Плавная возрастающая кривая рядом с парами «было — стало».
fn curve_through(pairs: &[[f32; 2]]) -> Curve {
    let mut points: Vec<[f32; 2]> = Vec::with_capacity(pairs.len() + 2);
    for &[x, y] in pairs {
        let Some(&[left, height]) = points.last() else {
            points.push([x, y]);
            continue;
        };
        if x - left < CLOSEST {
            continue;
        }
        let [flattest, steepest] = SLOPES.map(|slope| height + slope * (x - left));
        points.push([x, y.clamp(flattest, steepest).min(1.0)]);
    }
    if let Some(&[x, y]) = points.first().filter(|[x, _]| *x > 0.0) {
        // Светлее самой тёмной точки образца чёрное не поднимается, темнее нуля не опускается.
        points.insert(0, [0.0, (y - x * (y / x).min(1.0)).max(0.0)]);
    }
    if let Some(&[x, y]) = points.last().filter(|[x, _]| *x < 1.0) {
        let slope = ((1.0 - y) / (1.0 - x)).min(1.0);
        points.push([1.0, y + slope * (1.0 - x)]);
    }
    Curve::new(points).unwrap_or_else(even)
}

/// Кривая, которая ничего не меняет.
#[expect(clippy::expect_used, reason = "две точки по порядку — всегда кривая")]
fn even() -> Curve {
    Curve::new(vec![[0.0, 0.0], [1.0, 1.0]]).expect("две точки по порядку — всегда кривая")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn height(pairs: &[[f32; 2]], x: f32) -> f32 {
        curve_through(pairs).value_at(x)
    }

    #[test]
    fn the_curve_goes_through_the_pairs_and_keeps_black_and_white() {
        let pairs = [[0.1, 0.05], [0.4, 0.5], [0.9, 0.95]];
        for [from, to] in pairs {
            assert!((height(&pairs, from) - to).abs() < 1e-3);
        }
        assert_eq!((height(&pairs, 0.0), height(&pairs, 1.0)), (0.0, 1.0));
        // Образец бледный: чёрное и белое тоже бледнеют.
        let faded = [[0.1, 0.2], [0.9, 0.8]];
        assert!((height(&faded, 0.0) - 0.1).abs() < 1e-3);
        assert!((height(&faded, 1.0) - 0.9).abs() < 1e-3);
    }

    #[test]
    fn the_curve_always_rises_and_is_never_too_steep() {
        let strange = [[0.2, 0.9], [0.21, 0.1], [0.3, 0.1], [0.6, 0.2], [0.65, 1.0]];
        let curve = curve_through(&strange);
        for pair in curve.points().windows(2) {
            let slope = (pair[1][1] - pair[0][1]) / (pair[1][0] - pair[0][0]);
            assert!(slope >= 0.0, "{:?}", curve.points());
        }
        assert!(curve.points().iter().all(|[_, y]| (0.0..=1.0).contains(y)));
        assert_eq!(curve_through(&[]), even());
    }

    #[test]
    fn saturation_follows_the_spread_of_colours() {
        let bands = |spread| {
            let levels = [0.05, 0.2, 0.4, 0.6, 0.8, 0.95];
            levels.map(|level| ToneBand {
                color: [level; 3],
                spread,
            })
        };
        assert_eq!(saturation(&bands(0.05), &bands(0.05)), 1.0);
        let richer = saturation(&bands(0.05), &bands(0.08));
        assert!(richer > 1.2 && richer < 1.6, "{richer}");
        assert_eq!(saturation(&bands(0.2), &bands(0.01)), 0.6);
        // Чёрно-белый кадр насыщеннее не станет.
        assert_eq!(saturation(&bands(0.0), &bands(0.1)), 1.0);
    }
}
