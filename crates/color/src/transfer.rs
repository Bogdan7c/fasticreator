//! Кривые: как число в файле связано со светом.
use crate::{HDR_PEAK_NITS, Rgb};

/// Степень экрана для видео по BT.1886.
pub const SCREEN_GAMMA: f64 = 2.4;

/// Сигнал экрана в свет. Отрицательные числа сохраняют знак: это цвета вне охвата.
pub fn decode(signal: f64) -> f64 {
    signal.abs().powf(SCREEN_GAMMA).copysign(signal)
}

/// Свет в сигнал экрана. Та же кривая — «шкала глаза»: равные шаги выглядят равными.
pub fn encode(light: f64) -> f64 {
    light.abs().powf(1.0 / SCREEN_GAMMA).copysign(light)
}

// Постоянные SMPTE ST 2084.
const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;
const PQ_TOP_NITS: f64 = 10_000.0;

/// Сигнал PQ (HDR10, Dolby Vision) в ниты.
pub fn pq_to_nits(signal: f64) -> f64 {
    let bent = signal.max(0.0).powf(1.0 / PQ_M2);
    let share = (bent - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * bent);
    PQ_TOP_NITS * share.powf(1.0 / PQ_M1)
}

/// Ниты в сигнал PQ.
pub fn nits_to_pq(nits: f64) -> f64 {
    let bent = (nits / PQ_TOP_NITS).clamp(0.0, 1.0).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * bent) / (1.0 + PQ_C3 * bent)).powf(PQ_M2)
}

/// Сигнал HLG (телефоны, телевидение) в ниты на экране в тысячу нит, ITU-R BT.2100.
pub fn hlg_to_nits(signal: Rgb) -> Rgb {
    let scene = signal.map(|value| {
        if value <= 0.5 {
            value * value / 3.0
        } else {
            (((value - 0.559_910_73) / 0.178_832_77).exp() + 0.284_668_92) / 12.0
        }
    });
    let luminance = 0.2627 * scene[0] + 0.6780 * scene[1] + 0.0593 * scene[2];
    // Экран темнее сцены, поэтому средние тона стандарт делает контрастнее.
    let gain = HDR_PEAK_NITS * luminance.max(1e-6).powf(0.2);
    scene.map(|value| value * gain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_curves_match_the_published_points() {
        // ITU-R BT.2408: белый лист — 58 % сигнала PQ и 75 % сигнала HLG, 203 нита.
        assert!((nits_to_pq(203.0) - 0.5807).abs() < 1e-3);
        assert!((pq_to_nits(1.0) - 10_000.0).abs() < 1e-6);
        assert_eq!(pq_to_nits(0.0), 0.0);
        assert!((hlg_to_nits([0.75; 3])[1] - 203.0).abs() < 1.0);
        assert!((hlg_to_nits([1.0; 3])[1] - 1000.0).abs() < 0.1);
        for nits in [0.01, 1.0, 100.0, 4000.0] {
            assert!((pq_to_nits(nits_to_pq(nits)) / nits - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn colours_outside_the_gamut_keep_their_sign() {
        for value in [-0.3, 0.0, 0.18, 1.0, 16.0] {
            assert!((decode(encode(value)) - value).abs() < 1e-12);
        }
        assert!(encode(-0.3) < 0.0);
    }
}
