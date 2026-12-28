//! Шрифты интерфейса: Inter для текста, JetBrains Mono для времени и чисел.
//!
//! Цифры одной ширины нужны таймкоду: иначе он дрожит на каждом кадре воспроизведения.
//! Оба шрифта свободные (SIL OFL), лицензии лежат рядом с файлами. Файл Inter хранит крейт
//! `lettering`: тем же шрифтом по умолчанию набраны титры.

use egui::epaint::text::VariationCoords;
use egui::{
    Align2, Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Galley, Painter, Pos2,
    Rect, RichText, TextFormat, text::LayoutJob,
};
use std::sync::Arc;

const TEXT: &str = "Inter";
const DIGITS: &str = "JetBrains Mono";
/// Ось толщины переменного шрифта.
const WEIGHT_AXIS: &[u8; 4] = b"wght";
/// Чуть плотнее обычного: мелкие подписи не теряются на тёмном фоне.
const TEXT_WEIGHT: f32 = 440.0;
const STRONG_WEIGHT: f32 = 620.0;

/// Ставит шрифты. Вызывается до первого кадра: egui меняет их только между кадрами.
pub fn install(context: &Context) {
    let mut fonts = FontDefinitions::default();
    let mut text = FontData::from_static(lettering::DEFAULT_FONT);
    text.tweak.coords = VariationCoords::new([(WEIGHT_AXIS, TEXT_WEIGHT)]);
    let digits = FontData::from_static(include_bytes!("fonts/JetBrainsMono-Regular.ttf"));
    for (name, data, family) in [
        (TEXT, text, FontFamily::Proportional),
        (DIGITS, digits, FontFamily::Monospace),
    ] {
        fonts.font_data.insert(name.to_owned(), Arc::new(data));
        // Прежние шрифты остаются запасными: у них есть знаки, которых нет в новых.
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, name.to_owned());
    }
    context.set_fonts(fonts);
}

/// Шрифт времени и чисел.
pub const fn digits(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Плотная подпись: заголовок раздела, имя проекта.
pub fn strong(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text)
        .size(size)
        .color(color)
        .variation(WEIGHT_AXIS, STRONG_WEIGHT)
}

/// Сколько места по ширине займёт [`strong`].
pub fn strong_width(painter: &Painter, text: &str, size: f32) -> f32 {
    // Цвет на ширину не влияет.
    let galley = strong_galley(painter, text, size, Color32::PLACEHOLDER);
    galley.size().x.ceil()
}

/// Плотная часть строки, в которой есть и обычный текст.
pub fn strong_format(size: f32, color: Color32) -> TextFormat {
    TextFormat {
        font_id: FontId::proportional(size),
        color,
        coords: VariationCoords::new([(WEIGHT_AXIS, STRONG_WEIGHT)]),
        ..TextFormat::default()
    }
}

fn strong_galley(painter: &Painter, text: &str, size: f32, color: Color32) -> Arc<Galley> {
    let format = strong_format(size, color);
    painter.layout_job(LayoutJob::single_section(text.to_owned(), format))
}

/// То же для виджетов, которые рисуют себя сами.
pub fn paint_strong(
    painter: &Painter,
    at: Pos2,
    anchor: Align2,
    text: &str,
    size: f32,
    color: Color32,
) -> Rect {
    let galley = strong_galley(painter, text, size, color);
    let rect = anchor.anchor_size(at, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}
