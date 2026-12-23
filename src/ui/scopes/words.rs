//! Цвет точки словами: чтобы понять прибор, не нужно уметь его читать.
use media_engine::scopes::{LAST_STEP, chroma, luma};

/// Слабее этого оттенка глаз видит серое.
const NEUTRAL_CHROMA: f32 = 0.012;
/// Слабее этого — серое с оттенком: так выглядит белое при неверном балансе.
const TINTED_CHROMA: f32 = 0.05;
/// Кожа: направление на векторскопе и насыщенность.
const SKIN_ANGLE: std::ops::Range<f32> = 108.0..138.0;
const SKIN_CHROMA: std::ops::Range<f32> = 0.03..0.22;
const SKIN_LUMA: std::ops::Range<f32> = 0.12..0.92;

/// Яркость в процентах и самое важное о цвете.
pub(super) fn describe(color: [f32; 3]) -> String {
    format!("{:.0}% · {}", luma(color) * 100.0, name(color))
}

fn name(color: [f32; 3]) -> String {
    let highest = color.into_iter().fold(0.0, f32::max);
    let lowest = color.into_iter().fold(1.0, f32::min);
    if lowest >= 1.0 - LAST_STEP {
        return "burnt out".to_owned();
    }
    if highest <= LAST_STEP {
        return "crushed".to_owned();
    }
    let [blue, red] = chroma(color);
    let strength = blue.hypot(red);
    if strength < NEUTRAL_CHROMA {
        return "neutral".to_owned();
    }
    let angle = red.atan2(blue).to_degrees();
    if SKIN_ANGLE.contains(&angle)
        && SKIN_CHROMA.contains(&strength)
        && SKIN_LUMA.contains(&luma(color))
    {
        return "like skin".to_owned();
    }
    let hue = hue_name(color, highest, highest - lowest);
    if strength < TINTED_CHROMA {
        format!("a bit {hue}")
    } else {
        hue.to_owned()
    }
}

fn hue_name([red, green, blue]: [f32; 3], highest: f32, spread: f32) -> &'static str {
    let sixth = if highest == red {
        ((green - blue) / spread).rem_euclid(6.0)
    } else if highest == green {
        (blue - red) / spread + 2.0
    } else {
        (red - green) / spread + 4.0
    };
    match (sixth * 60.0) as u32 {
        0..15 => "red",
        15..45 => "orange",
        45..70 => "yellow",
        70..165 => "green",
        165..200 => "cyan",
        200..260 => "blue",
        260..300 => "purple",
        300..345 => "pink",
        _ => "red",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_get_plain_names() {
        for (color, expected) in [
            ([1.0, 1.0, 1.0], "100% · burnt out"),
            ([0.0, 0.0, 0.0], "0% · crushed"),
            ([0.5, 0.5, 0.505], "50% · neutral"),
            ([0.78, 0.83, 0.84], "82% · a bit cyan"),
            // Светлая и тёмная кожа.
            ([0.87, 0.68, 0.57], "71% · like skin"),
            ([0.45, 0.30, 0.22], "33% · like skin"),
            ([0.9, 0.1, 0.1], "27% · red"),
            ([0.2, 0.4, 0.9], "39% · blue"),
            ([0.2, 0.7, 0.2], "56% · green"),
            ([0.95, 0.9, 0.1], "85% · yellow"),
        ] {
            assert_eq!(describe(color), expected, "{color:?}");
        }
    }
}
