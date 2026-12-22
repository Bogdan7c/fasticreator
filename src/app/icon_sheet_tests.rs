//! Лист значков: рисует таблицы штрихов реальным рендером egui и сохраняет PNG для сверки с эталоном.
//!
//! Подгонка штрихов идёт моей симуляцией растеризатора, а на экране значки рисует egui со своим
//! сглаживанием. Этот лист — мост между ними: он показывает, как значок выглядит на самом деле,
//! и по нему `tools/icon-fit/compare.py` считает ошибку относительно эталона.

// Импортируем harness для рендера без окна: он тот же, что у растровых регрессий.
use egui_kittest::Harness;
// Импортируем геометрию и цвета egui.
use egui::{Color32, Pos2, Vec2};
// Импортируем таблицы значков.
use fasticut_ui::glyph::Glyph;
use fasticut_ui::glyphs;
use std::path::Path;

// Куда пишется лист: отдельная папка, принятые эталоны проекта он не трогает.
const SHEET_DIR: &str = "/tmp/fasticut-icon-sheet";
// Размер клетки листа в пикселях: вмещает самый большой значок с запасом на сглаживание.
const CELL: u32 = 48;
// Отступ значка от левого верхнего угла клетки: совпадает с отступом области сравнения.
const GLYPH_MARGIN: u32 = 16;
// Число клеток в строке листа.
const COLUMNS: u32 = 8;
// Фон листа совпадает с фоном панелей эталона, иначе сглаживание краёв не сравнить.
const SHEET_BACKGROUND: Color32 = Color32::from_rgb(38, 38, 38);
// Цвет значков эталона (`#C8C8C8`) измерен по полностью закрашенным пикселям.
const ICON_COLOR: Color32 = Color32::from_rgb(200, 200, 200);

// Все значки всех таблиц по именам: единственное место, где они собираются в лист.
fn registry() -> Vec<(&'static str, &'static Glyph)> {
    let mut all = Vec::new();
    all.extend_from_slice(glyphs::timeline_toolbar::ALL);
    all.extend_from_slice(glyphs::controls::ALL);
    all.extend_from_slice(glyphs::library_bar::ALL);
    all.extend_from_slice(glyphs::library_tabs::ALL);
    all.extend_from_slice(glyphs::track_header::ALL);
    all.extend_from_slice(glyphs::window_chrome::ALL);
    all
}

// Пишет лист значков и список клеток; ручной генератор, как и кандидаты golden.
#[test]
#[ignore = "Ручной генератор листа значков для сверки с эталоном"]
fn capture_icon_sheet() {
    let entries = registry();
    let rows = (entries.len() as u32).div_ceil(COLUMNS);
    let size = Vec2::new((COLUMNS * CELL) as f32, (rows * CELL) as f32);
    let drawn = entries.clone();
    let mut harness = Harness::builder()
        .renderer(crate::painter::snapshots::renderer())
        .with_size(size)
        // Плотность 1: значок сравнивается с эталоном пиксель в пиксель.
        .with_pixels_per_point(1.0)
        .build_ui(move |ui| {
            let painter = ui.painter();
            painter.rect_filled(ui.max_rect(), 0.0, SHEET_BACKGROUND);
            for (index, (_, glyph)) in drawn.iter().enumerate() {
                let (x, y) = cell_origin(index as u32);
                let center = Pos2::new(x as f32, y as f32) + glyph.size() / 2.0;
                glyph.paint(painter, center, ICON_COLOR);
            }
        });
    harness.run();
    let image = harness.render().expect("лист значков должен рендериться");
    std::fs::create_dir_all(SHEET_DIR).unwrap();
    image.save(Path::new(SHEET_DIR).join("sheet.png")).unwrap();
    let cells: Vec<String> = entries
        .iter()
        .enumerate()
        .map(|(index, (name, glyph))| {
            let (x, y) = cell_origin(index as u32);
            format!(
                "{{\"name\":\"{name}\",\"x\":{x},\"y\":{y},\"w\":{},\"h\":{}}}",
                glyph.width, glyph.height
            )
        })
        .collect();
    std::fs::write(
        Path::new(SHEET_DIR).join("cells.json"),
        format!("[{}]", cells.join(",")),
    )
    .unwrap();
}

// Левый верхний угол рамки значка в листе для клетки с номером `index`.
fn cell_origin(index: u32) -> (u32, u32) {
    (
        (index % COLUMNS) * CELL + GLYPH_MARGIN,
        (index / COLUMNS) * CELL + GLYPH_MARGIN,
    )
}

// Каждый значок непустой и не выходит за свою рамку: иначе кнопка обрезала бы его.
#[test]
fn every_glyph_is_non_empty_and_stays_inside_its_frame() {
    for (name, glyph) in registry() {
        let points = glyph.points();
        assert!(!points.is_empty(), "значок {name} пуст");
        assert!(
            glyph.is_within_frame(),
            "значок {name} выходит за рамку {}×{}",
            glyph.width,
            glyph.height
        );
    }
}
