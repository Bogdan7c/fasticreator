//! Инспектор на половине экрана: ряды сужаются до ширины панели и не уходят за её край.

use super::editing_tests::Window;
use super::panel_chrome::{PanelMargins, surface_rect};
use crate::library::LibraryTab;
use crate::workspace::PanelId;
use egui::{Rect, Shape, Vec2};
use egui_kittest::kittest::Queryable as _;

/// Окно шириной в половину экрана 1920.
const HALF_SCREEN: Vec2 = Vec2::new(960.0, 1000.0);
/// Уже этого в списке не прочесть и короткого слова.
const LEAST_LIST: f32 = 80.0;

/// Поверхность инспектора в окне.
fn inspector(window: &mut Window) -> Rect {
    let chrome = window.app().config.layout.panel_chrome;
    let margins = PanelMargins::from_chrome(&chrome);
    let panel = PanelId::Inspector.panel_id();
    let state = egui::PanelState::load(&window.harness.ctx, panel).expect("инспектор показан");
    surface_rect(state.outer_rect, margins.inspector)
}

/// Всё нарисованное инспектором, что не поместилось по ширине.
fn cut_off(window: &mut Window) -> Vec<String> {
    let inside = inspector(window);
    let mut cut = Vec::new();
    for clipped in &window.harness.output().shapes {
        if clipped.clip_rect.left() < inside.left() - 0.5
            || clipped.clip_rect.bottom() <= inside.top()
            || clipped.clip_rect.width() <= 0.0
        {
            continue;
        }
        collect(&clipped.shape, clipped.clip_rect, inside, &mut cut);
    }
    cut
}

fn collect(shape: &Shape, clip: Rect, inside: Rect, cut: &mut Vec<String>) {
    let right = inside.right() + 0.5;
    match shape {
        Shape::Text(text) => {
            let place = text.galley.rect.translate(text.pos.to_vec2());
            // Текст вне видимой по высоте части никому не мешает.
            if place.right() > right && clip.y_range().intersects(place.y_range()) {
                cut.push(format!("«{}» до {:.0}", text.galley.text(), place.right()));
            }
        }
        Shape::Rect(rect) if rect.rect.right() > right && rect.rect.width() < inside.width() => {
            if clip.y_range().intersects(rect.rect.y_range()) {
                cut.push(format!("прямоугольник {:?}", rect.rect));
            }
        }
        Shape::Vec(shapes) => shapes.iter().for_each(|it| collect(it, clip, inside, cut)),
        _ => {}
    }
}

/// Сколько у правого края занимают сброс и ромбик ключа: число не должно под них заезжать.
const KEY_PLACE: f32 = 60.0;

/// Числовые поля инспектора, заехавшие под место ключа или за край.
fn crowded_numbers(window: &mut Window) -> Vec<Rect> {
    let inside = inspector(window);
    let role = egui::accesskit::Role::SpinButton;
    let fields = window
        .harness
        .get_all_by_role(role)
        .map(|field| field.rect());
    let inside_panel = fields.filter(|field| field.left() >= inside.left());
    let crowded = inside_panel.filter(|field| field.right() > inside.right() - KEY_PLACE);
    crowded.collect()
}

#[test]
fn a_chart_in_the_inspector_fits_half_a_screen() {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1200.0));
    window.app().state.library.tab = LibraryTab::Graphics;
    window.app().follow_motion_settings();
    window.settle();
    window.click_control("Bars");
    window.harness.set_size(HALF_SCREEN);
    window.settle();
    let cut = cut_off(&mut window);
    assert!(cut.is_empty(), "за краем инспектора: {cut:#?}");
    let crowded = crowded_numbers(&mut window);
    assert!(crowded.is_empty(), "число под ромбиком: {crowded:?}");
    // Список не сжимается до одного многоточия.
    let list = window.harness.get_by_value("As in table").rect();
    assert!(list.width() >= LEAST_LIST, "список {list:?}");
}

#[test]
fn a_video_clip_in_the_inspector_fits_half_a_screen() {
    let mut window = Window::new();
    let document = window.app().controller.known().clone();
    let clip = document
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .next();
    let clip = clip.expect("клип с видео").id();
    window.app().state.select_clip(clip);
    window.harness.set_size(HALF_SCREEN);
    window.settle();
    let cut = cut_off(&mut window);
    assert!(cut.is_empty(), "за краем инспектора: {cut:#?}");
    let crowded = crowded_numbers(&mut window);
    assert!(crowded.is_empty(), "число под ромбиком: {crowded:?}");
}
