//! Шкала громкости: одна на ползунки, индикаторы и линию на клипе.
//!
//! Уши слышат не поровну: возле нуля децибел правят по десятым, а у самой тишины пять децибел
//! ничего не решают. Поэтому верхние три четверти хода отданы громкому, а низ сжат.
use crate::model::sound_mix::Volume;

/// Где на ползунке стоит обычная громкость.
pub const UNITY_SHARE: f32 = 0.75;
/// Ближе этого к нулю децибел ползунок встаёт ровно на ноль.
const UNITY_PULL_DB: f64 = 0.35;
/// Громкость меняется десятыми децибела: мельче человек не слышит и не читает.
const STEPS_PER_DB: f64 = 10.0;

fn scale_db() -> f64 {
    Volume::LOUDEST.db() - Volume::SILENT.db()
}

/// Изгиб шкалы, при котором ноль децибел приходится ровно на [`UNITY_SHARE`].
fn bend() -> f64 {
    let below_top = Volume::LOUDEST.db() / scale_db();
    below_top.ln() / f64::from(1.0 - UNITY_SHARE).ln()
}

/// Доля хода от тишины внизу до самой большой громкости вверху.
pub fn share_of_db(db: f64) -> f32 {
    let below_top = ((Volume::LOUDEST.db() - db) / scale_db()).clamp(0.0, 1.0);
    (1.0 - below_top.powf(1.0 / bend())) as f32
}

pub fn share_of(volume: Volume) -> f32 {
    share_of_db(volume.db())
}

/// Громкость в этом месте хода, с прилипанием к нулю децибел.
pub fn volume_at(share: f32) -> Volume {
    let below_top = 1.0 - f64::from(share.clamp(0.0, 1.0));
    let db = Volume::LOUDEST.db() - scale_db() * below_top.powf(bend());
    if db.abs() < UNITY_PULL_DB {
        Volume::UNITY
    } else {
        Volume::from_db((db * STEPS_PER_DB).round() / STEPS_PER_DB)
    }
}

/// Пик звука в децибелах; 0 — предел цифрового звука. Молчание стоит у нижнего края шкалы.
pub fn peak_db(peak: f32) -> f64 {
    if peak > 0.0 {
        20.0 * f64::from(peak).log10()
    } else {
        Volume::SILENT.db()
    }
}

/// Громкость для человека: `−6.5`, `+3.0`, `−∞`.
pub fn volume_text(volume: Volume) -> String {
    if volume.is_silent() {
        return "−∞".to_owned();
    }
    let db = volume.db();
    // Округление не должно оставить у нуля знак.
    let shown = (db * STEPS_PER_DB).round() / STEPS_PER_DB;
    let sign = if shown > 0.0 {
        "+"
    } else if shown < 0.0 {
        "−"
    } else {
        ""
    };
    format!("{sign}{:.1}", shown.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unity_sits_at_three_quarters_and_the_ends_are_the_limits() {
        assert!((share_of(Volume::UNITY) - UNITY_SHARE).abs() < 1e-6);
        assert_eq!(volume_at(UNITY_SHARE), Volume::UNITY);
        assert_eq!(volume_at(0.0), Volume::SILENT);
        assert_eq!(volume_at(1.0), Volume::LOUDEST);
        assert_eq!(volume_at(-3.0), Volume::SILENT);
        assert_eq!(volume_at(7.0), Volume::LOUDEST);
    }

    #[test]
    fn a_place_on_the_scale_survives_the_trip_through_decibels() {
        for tenths in (-600..=120).step_by(7) {
            let volume = Volume::from_db(f64::from(tenths) / 10.0);
            let back = volume_at(share_of(volume));
            let expected = if volume.db().abs() < UNITY_PULL_DB {
                Volume::UNITY
            } else {
                volume
            };
            assert_eq!(back, expected);
        }
    }

    #[test]
    fn peaks_and_numbers_read_like_the_fader() {
        assert_eq!(share_of_db(peak_db(0.0)), 0.0);
        assert!((share_of_db(peak_db(1.0)) - UNITY_SHARE).abs() < 1e-6);
        assert_eq!(volume_text(Volume::UNITY), "0.0");
        assert_eq!(volume_text(Volume::from_db(-0.04)), "0.0");
        assert_eq!(volume_text(Volume::from_db(-6.52)), "−6.5");
        assert_eq!(volume_text(Volume::from_db(3.0)), "+3.0");
        assert_eq!(volume_text(Volume::SILENT), "−∞");
    }
}
