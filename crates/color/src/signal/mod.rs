//! Сигнал экрана BT.709 глазами приборов: яркость, цветность, оттенок и насыщенность.
//!
//! Одни и те же числа нужны документу (правка цвета рукой, подгонка под образец), подписям окна и
//! шейдерам. Поэтому, в отличие от остального крейта, здесь `f32`: точность та же, что у видеокарты,
//! и ключи, которые записаны в старые проекты, получаются такими же до последнего бита.
mod tones;

pub use tones::{ToneBand, ToneStep, Tones};

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// Размах синей и красной цветности: с ним она лежит от -0,5 до 0,5.
const BLUE_SPAN: f32 = 1.8556;
const RED_SPAN: f32 = 1.5748;

/// Яркость сигнала BT.709.
pub fn luma(color: [f32; 3]) -> f32 {
    color.iter().zip(LUMA).map(|(it, weight)| it * weight).sum()
}

/// Цветность сигнала: синяя и красная, от -0,5 до 0,5.
pub fn chroma(color: [f32; 3]) -> [f32; 2] {
    let luma = luma(color);
    let [red, _, blue] = color;
    [(blue - luma) / BLUE_SPAN, (red - luma) / RED_SPAN]
}

/// Сигнал с такой яркостью и цветностью: обратна [`chroma`].
pub fn with_chroma(luma: f32, [blue, red]: [f32; 2]) -> [f32; 3] {
    let (red, blue) = (luma + RED_SPAN * red, luma + BLUE_SPAN * blue);
    let [red_share, green_share, blue_share] = LUMA;
    let green = (luma - red_share * red - blue_share * blue) / green_share;
    [red, green, blue]
}

/// Направление на красный, в градусах против часовой стрелки от оси синего.
pub fn red_direction() -> f32 {
    let [blue, red] = chroma([1.0, 0.0, 0.0]);
    red.atan2(blue).to_degrees()
}

/// Оттенок цвета в градусах от красного, от 0 до 360. У серого он ничего не значит.
pub fn hue_degrees(color: [f32; 3]) -> f32 {
    hue_and_saturation(chroma(color)).0
}

/// Насыщенность цвета: 1.0 — окружность векторскопа.
pub fn saturation(color: [f32; 3]) -> f32 {
    hue_and_saturation(chroma(color)).1
}

/// Оттенок в градусах и насыщенность места на векторскопе.
pub fn hue_and_saturation([blue, red]: [f32; 2]) -> (f32, f32) {
    let direction = red.atan2(blue).to_degrees();
    let hue = (direction - red_direction()).rem_euclid(360.0);
    (hue, blue.hypot(red) * 2.0)
}

/// Место на векторскопе, где лежит такой цвет: обратна [`hue_degrees`] и [`saturation`].
pub fn chroma_of(hue_degrees: f32, saturation: f32) -> [f32; 2] {
    let (red, blue) = (hue_degrees + red_direction()).to_radians().sin_cos();
    [blue, red].map(|part| part * saturation / 2.0)
}

#[cfg(test)]
mod tests;
