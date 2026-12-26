//! Математика цвета. Всё считается с двойной точностью и ничего не обрезает молча.
//!
//! Внутри программы цвет — это свет в основных цветах экрана [`WORKING`], но без границ: 1.0 —
//! белый лист, ярче него бывают лампы и блики, а цвет насыщеннее экранного — это отрицательные
//! числа. На экран свет попадает через [`to_screen`], обычное видео возвращается обратно в свет
//! через [`from_screen`]. Эти переводы обратны друг другу, поэтому видео без правок не меняется.
//!
//! Отдельно стоит [`signal`]: яркость, цветность и оттенок уже готового сигнала экрана, какими их
//! видят приборы и шейдеры.
mod log;
mod lut;
mod oklab;
mod primaries;
mod profile;
mod screen;
pub mod signal;
mod tone;
mod transfer;

pub use log::LogCurve;
pub use lut::{Domain, LogInName, Lut, LutError, LutInput, RawStage, Stage};
pub use oklab::{
    CONES_TO_OKLAB, TO_CONES, color_of_hue, from_oklab, hue_place, red_turn, to_oklab,
};
pub use primaries::{BT709, BT2020, Chromaticity, DISPLAY_P3, Matrix, Primaries, conversion};
pub use profile::{Curve, Levels, Profile, Recording};
pub use screen::{WORKING, fit_screen, from_screen, to_screen};
pub use tone::{
    FILM_CONTRAST, FILM_MIDDLE, FILM_POWER, FILM_PRIMARIES, FILM_VIVID, FILM_VIVID_BEND,
    FILM_VIVID_LIMIT, HDR_PEAK_NITS, KNEE, REFERENCE_WHITE_NITS, Tone,
};
pub use transfer::{SCREEN_GAMMA, decode, encode, hlg_to_nits, nits_to_pq, pq_to_nits};

/// Красный, зелёный и синий.
pub type Rgb = [f64; 3];
