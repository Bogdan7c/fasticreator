//! Логотип программы для шапки окна: краб с ключевым кадром в клешнях и таймлайном на панцире.
//!
//! Крупная маска вшита в программу и сводится к физическим пикселям усреднением: картинка чёткая при любом
//! масштабе интерфейса, а цвет, как у значков, даёт тема. Маску строит `tools/icons/logo.sh`.

use crate::glyph::field_pixels;
use egui::emath::GuiRounding;
use egui::{Color32, ColorImage, Id, Painter, Rect, TextureHandle, TextureOptions, Vec2};

/// Сторона вшитой маски в пикселях.
const SIDE: usize = 192;
/// Заголовок файла PGM: дальше идут байты покрытия по строкам.
const HEADER: &[u8] = b"P5\n192 192\n255\n";
static FILE: &[u8] = include_bytes!("../icons/logo/crab.pgm");

/// Рисует логотип во всю короткую сторону `area`, по её середине.
pub fn paint(painter: &Painter, area: Rect, color: Color32) {
    let pixels_per_point = painter.pixels_per_point();
    let size = area.width().min(area.height());
    if size <= 0.0 {
        return;
    }
    let side = field_pixels(size, pixels_per_point);
    let id = Id::new(("fasticreator-logo", side));
    let known = painter
        .ctx()
        .data(|memory| memory.get_temp::<TextureHandle>(id));
    let texture = known.unwrap_or_else(|| {
        // Белый цвет с покрытием в альфе: цвет темы накладывается при выводе.
        let bytes: Vec<u8> = mask(side)
            .into_iter()
            .flat_map(|alpha| [alpha; 4])
            .collect();
        let image = ColorImage::from_rgba_premultiplied([side; 2], &bytes);
        let texture = painter
            .ctx()
            .load_texture("logo", image, TextureOptions::NEAREST);
        painter
            .ctx()
            .data_mut(|memory| memory.insert_temp(id, texture.clone()));
        texture
    });
    let size = Vec2::splat(side as f32 / pixels_per_point);
    let place = Rect::from_min_size(
        (area.center() - size / 2.0).round_to_pixels(pixels_per_point),
        size,
    );
    let whole = Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0));
    painter.image(texture.id(), place, whole, color);
}

/// Покрытие логотипа на поле `side`×`side`: среднее по площади, которую занимает пиксель.
fn mask(side: usize) -> Vec<u8> {
    let source = FILE.strip_prefix(HEADER).unwrap_or(&[]);
    let step = SIDE as f32 / side as f32;
    let shares: Vec<Vec<(usize, f32)>> = (0..side).map(|index| shares(index, step)).collect();
    let mut mask = Vec::with_capacity(side * side);
    for rows in &shares {
        for columns in &shares {
            let mut sum = 0.0;
            for (row, tall) in rows {
                for (column, wide) in columns {
                    let coverage = source.get(row * SIDE + column).copied().unwrap_or(0);
                    sum += f32::from(coverage) * tall * wide;
                }
            }
            mask.push((sum / (step * step)).round() as u8);
        }
    }
    mask
}

/// Какие пиксели вшитой маски и какой долей накрывает пиксель `index`.
fn shares(index: usize, step: f32) -> Vec<(usize, f32)> {
    let (from, to) = (index as f32 * step, (index + 1) as f32 * step);
    let last = (to.ceil() as usize).min(SIDE);
    (from as usize..last)
        .map(|pixel| {
            let covered = to.min((pixel + 1) as f32) - from.max(pixel as f32);
            (pixel, covered.max(0.0))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_the_expected_picture() {
        assert_eq!(FILE.len(), HEADER.len() + SIDE * SIDE);
        assert!(FILE.starts_with(HEADER));
    }

    /// Краб узнаётся в шапке окна при любом масштабе: клешни, ключевой кадр между ними, клипы на панцире.
    #[test]
    fn the_crab_holds_a_keyframe_and_wears_a_timeline_at_every_scale() {
        for side in [22, 24, 30, 36, 48] {
            let mask = mask(side);
            let at = |x: f32, y: f32| {
                let place = |share: f32| ((share * side as f32) as usize).min(side - 1);
                mask[place(y) * side + place(x)]
            };
            assert!(at(0.5, 0.12) > 200, "ключевой кадр, {side}");
            assert!(at(0.15, 0.2) > 200 && at(0.85, 0.2) > 200, "клешни, {side}");
            assert!(
                at(0.33, 0.12) < 40 && at(0.67, 0.12) < 40,
                "просвет, {side}"
            );
            assert!(at(0.5, 0.85) > 200, "панцирь, {side}");
            // Прорезь клипа темнее панциря вокруг неё.
            let shell = &mask[side / 2 * side..side * 8 / 10 * side];
            let darkest = shell
                .chunks_exact(side)
                .map(|row| row[side * 45 / 100])
                .min();
            assert!(darkest.unwrap() < 140, "клипы, {side}: {darkest:?}");
        }
    }

    #[test]
    fn averaging_keeps_the_amount_of_ink() {
        let amount = |mask: &[u8]| {
            mask.iter().map(|&alpha| f64::from(alpha)).sum::<f64>() / mask.len() as f64
        };
        let whole = amount(&FILE[HEADER.len()..]);
        for side in [22, 33, 48] {
            assert!((amount(&mask(side)) - whole).abs() < 0.6, "{side}");
        }
    }
}
