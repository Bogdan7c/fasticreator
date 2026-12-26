//! Лист значков: весь набор во всех размерах, нарисованный так же, как в окне. Смотрят его глазами,
//! когда добавляют значок или меняют рисование.

use crate::config::AppConfig;
use crate::theme::shape::{LARGE_ICON, SMALL_ICON, TINY_ICON, TOOL_ICON};
use crate::widgets::icons::IconKind;
use crate::widgets::timeline_icons::TimelineIconKind;
use egui::{Align2, FontId, Pos2, Rect, Vec2};
use egui_kittest::Harness;
use fasticut_ui::glyph::Icon;
use fasticut_ui::glyphs;
use std::path::PathBuf;

const SIZES: [f32; 4] = [TINY_ICON, SMALL_ICON, TOOL_ICON, LARGE_ICON];
const CELL: Vec2 = Vec2::new(148.0, 48.0);
/// Место одного размера в клетке.
const SLOT: f32 = 30.0;
const COLUMNS: usize = 7;
/// Плотности экрана: обычная, 125, 150 и 200 процентов.
const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

/// Каждый вид кнопки со своим значком.
fn entries() -> Vec<(String, Icon)> {
    let buttons = IconKind::ALL.iter();
    let timeline = TimelineIconKind::ALL.iter();
    buttons
        .map(|&kind| (format!("{kind:?}"), glyphs::for_icon(kind)))
        .chain(timeline.map(|&kind| (format!("{kind:?} ·"), glyphs::for_timeline_icon(kind))))
        .collect()
}

fn sheet_folder() -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"),
        PathBuf::from,
    );
    target.join("icon-sheet")
}

#[test]
#[ignore = "Рисует лист значков в target/icon-sheet: его смотрит человек"]
fn capture_icon_sheet() {
    let folder = sheet_folder();
    std::fs::create_dir_all(&folder).unwrap();
    for scale in SCALES {
        let entries = entries();
        let rows = entries.len().div_ceil(COLUMNS);
        let theme = AppConfig::default().theme;
        let mut harness = Harness::builder()
            .renderer(crate::painter::snapshots::renderer())
            .with_size(Vec2::new(COLUMNS as f32, rows as f32) * CELL)
            .with_pixels_per_point(scale)
            .build_ui(move |ui| {
                let painter = ui.painter();
                painter.rect_filled(ui.ctx().content_rect(), 0.0, theme.panel_bg);
                for (index, (name, icon)) in entries.iter().enumerate() {
                    let place = Vec2::new((index % COLUMNS) as f32, (index / COLUMNS) as f32);
                    let corner = (place * CELL).to_pos2();
                    for (slot, size) in SIZES.into_iter().enumerate() {
                        let shift = Vec2::new((slot as f32 + 0.5) * SLOT + 8.0, 16.0);
                        let area = Rect::from_center_size(corner + shift, Vec2::splat(size));
                        icon.paint(painter, area, theme.text_primary);
                    }
                    painter.text(
                        corner + Vec2::new(10.0, 32.0),
                        Align2::LEFT_TOP,
                        name,
                        FontId::proportional(9.0),
                        theme.text_secondary,
                    );
                }
            });
        harness.run();
        let image = harness.render().expect("лист значков рендерится");
        let percent = (scale * 100.0).round();
        image
            .save(folder.join(format!("sheet-{percent}.png")))
            .unwrap();
    }
}

/// Значок на экране — это пиксели в цвете темы посреди своего места, а не только фигура в списке.
#[test]
fn every_icon_reaches_the_screen_in_the_middle_of_its_place() {
    let entries = entries();
    let count = entries.len();
    let side = 28.0;
    let theme = AppConfig::default().theme;
    let (back, ink) = (theme.panel_bg, theme.text_primary);
    let mut harness = Harness::builder()
        .renderer(crate::painter::snapshots::renderer())
        .with_size(Vec2::new(side * count as f32, side))
        .with_pixels_per_point(1.0)
        .build_ui(move |ui| {
            let painter = ui.painter();
            painter.rect_filled(ui.ctx().content_rect(), 0.0, back);
            for (index, (_, icon)) in entries.iter().enumerate() {
                let center = Pos2::new((index as f32 + 0.5) * side, side / 2.0);
                let area = Rect::from_center_size(center, Vec2::splat(TOOL_ICON));
                icon.paint(painter, area, ink);
            }
        });
    harness.run();
    let image = harness.render().expect("значки рендерятся");
    let is_painted = |x: u32, y: u32| image.get_pixel(x, y).0[..3] != back.to_array()[..3];
    for index in 0..count as u32 {
        let left = index * side as u32;
        let painted: Vec<(u32, u32)> = (0..side as u32)
            .flat_map(|y| (0..side as u32).map(move |x| (x, y)))
            .filter(|&(x, y)| is_painted(left + x, y))
            .collect();
        assert!(painted.len() > 12, "значок {index} не виден");
        // Вокруг поля 16 точек в кнопке 28 остаётся по 6 пустых, край линии берёт ещё одну.
        let field = 5..23;
        let is_inside = |&(x, y): &(u32, u32)| field.contains(&x) && field.contains(&y);
        assert!(painted.iter().all(is_inside), "значок {index} вылез");
    }
}
