//! Смена темы доходит до картинки, переживает перезапуск и следует за рабочим столом.

use super::EditorApp;
use crate::config::AppConfig;
use crate::model::fixtures::{Fixture, FixtureId};
use crate::test_support::TempDir;
use crate::workspace::{SettingsHome, Workspace};
use egui::{Theme, Vec2};
use egui_kittest::{Harness, kittest::Queryable as _};
use std::path::Path;

const DARK_BELOW: f32 = 90.0;
const LIGHT_ABOVE: f32 = 170.0;

/// Окно, которое хранит настройки в этом файле.
fn window(settings: &Path) -> Harness<'static, EditorApp> {
    let mut app =
        EditorApp::for_tests_with_fixture(AppConfig::default(), Fixture::load(FixtureId::Demo));
    app.workspace = Workspace::new(SettingsHome::at(settings.to_path_buf()));
    app.keep_settings().unwrap();
    let mut harness = Harness::builder()
        .renderer(crate::painter::snapshots::renderer())
        .with_size(Vec2::new(1360.0, 780.0))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(|ui, app| app.compose(ui), app);
    harness.step();
    harness
}

fn choose(window: &mut Harness<'_, EditorApp>, theme: &str) {
    window.get_by_label("Layout").click();
    window.run_steps(3);
    // В меню есть и другая строка System — масштаб; тема стоит выше.
    let row = window.get_all_by_label(theme).next().unwrap();
    row.click();
    window.run_steps(3);
    window.key_press(egui::Key::Escape);
    window.run_steps(3);
}

/// Средняя яркость готовой картинки окна, от 0 до 255.
fn brightness(window: &mut Harness<'_, EditorApp>) -> f32 {
    let image = window.render().unwrap();
    let total: f64 = image
        .pixels()
        .map(|pixel| f64::from(pixel.0[1]))
        .sum::<f64>();
    (total / f64::from(image.width() * image.height())) as f32
}

#[test]
fn the_chosen_theme_repaints_the_window_and_survives_a_restart() {
    let directory = TempDir::new("theme-choice");
    let settings = directory.file("workspace.toml");
    let mut first = window(&settings);
    assert!(brightness(&mut first) < DARK_BELOW, "по умолчанию темно");

    choose(&mut first, "Light");
    assert!(brightness(&mut first) > LIGHT_ABOVE);
    first.state_mut().shut_down();
    let last_settings = first.state_mut().take_last_settings().unwrap();
    drop(first);
    last_settings.wait(&|| false);

    let mut second = window(&settings);
    assert!(
        brightness(&mut second) > LIGHT_ABOVE,
        "светлая с первого кадра"
    );
    choose(&mut second, "Dark");
    assert!(brightness(&mut second) < DARK_BELOW);
}

/// «System» перекрашивает окно вслед за рабочим столом, а явный выбор стол не слушает.
#[test]
fn system_theme_follows_the_desktop_while_running() {
    let directory = TempDir::new("theme-system");
    let mut window = window(&directory.file("workspace.toml"));
    window.input_mut().system_theme = Some(Theme::Light);
    window.step();
    assert!(brightness(&mut window) < DARK_BELOW, "выбрана тёмная");

    choose(&mut window, "System");
    assert!(brightness(&mut window) > LIGHT_ABOVE);
    window.input_mut().system_theme = Some(Theme::Dark);
    window.run_steps(2);
    assert!(brightness(&mut window) < DARK_BELOW);
}

/// Сброс компоновки возвращает панели, но не перекрашивает окно.
#[test]
fn resetting_the_layout_keeps_the_theme() {
    let directory = TempDir::new("theme-reset");
    let mut window = window(&directory.file("workspace.toml"));
    choose(&mut window, "Light");
    window.get_by_label("Layout").click();
    window.run_steps(3);
    window.get_by_label("Reset layout").click();
    window.run_steps(3);
    assert!(brightness(&mut window) > LIGHT_ABOVE);
}
