//! Настройки проекта глазами человека: как в них попасть, что они меняют и как вернуть всё назад.
use super::editing_tests::Window;
use crate::{
    editor::EditorCommand,
    model::{
        settings::{FrameRate, FrameSize, ProjectSettings, SettingsEdit},
        sound_mix::Volume,
    },
};
use egui::{Event, Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable as _;

const COMMAND: Modifiers = Modifiers::CTRL.plus(Modifiers::COMMAND);

fn settings(window: &mut Window) -> ProjectSettings {
    window.app().document().settings()
}

/// Окно, открытое щелчком по размеру в нижней строке.
fn opened() -> Window {
    let mut window = Window::new();
    let format = settings(&mut window).label();
    window.click(&format);
    assert!(window.app().project_settings.is_open());
    window
}

/// Печатает `text` в поле, где сейчас стоит `current`.
fn retype(window: &mut Window, current: &str, text: &str) {
    let is_it = |node: &egui_kittest::Node<'_>| node.value().as_deref() == Some(current);
    let fields = window.harness.get_all_by_role(Role::TextInput);
    fields.into_iter().find(is_it).expect("поле").click();
    window.settle();
    window.press(COMMAND, Key::A);
    window.harness.event(Event::Text(text.to_owned()));
    window.settle();
}

fn choose(window: &mut Window, current: &str, wanted: &str) {
    let is_it = |node: &egui_kittest::Node<'_>| node.value().as_deref() == Some(current);
    let lists = window.harness.get_all_by_role(Role::ComboBox);
    lists.into_iter().find(is_it).expect("список").click();
    window.settle();
    window.harness.get_by_label_contains(wanted).click();
    window.settle();
}

#[test]
fn the_file_menu_opens_them_too() {
    let mut window = Window::new();
    window.click("File");
    window.click("Project Settings…");
    assert!(window.app().project_settings.is_open());
    window.press(Modifiers::NONE, Key::Escape);
    assert!(!window.app().project_settings.is_open());
}

/// Готовый размер и частота меняют проект одной правкой, и один Ctrl+Z возвращает оба.
#[test]
fn everything_is_applied_as_one_step() {
    let mut window = opened();
    let before = settings(&mut window);
    choose(&mut window, "Full HD 16:9", "Vertical 9:16");
    let rate = FrameRate::common().find(|rate| *rate != before.frame_rate());
    let rate = rate.unwrap();
    choose(&mut window, &before.frame_rate().label(), &rate.label());
    assert_eq!(settings(&mut window), before, "пока это черновик");
    window.click("Apply");
    let after = settings(&mut window);
    assert_eq!(after.frame_size(), FrameSize::new(1080, 1920).unwrap());
    assert_eq!(after.frame_rate(), rate);
    assert_eq!(after.audio(), before.audio());
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(settings(&mut window), before);
}

/// Пока окно открыто, настройки поменял кто-то ещё. Apply приносит только то, что поменяли в самом окне.
#[test]
fn the_window_applies_only_what_was_changed_in_it() {
    let mut window = opened();
    let before = settings(&mut window);
    let quiet = Volume::from_db(-6.0);
    let rate = FrameRate::common().find(|rate| *rate != before.frame_rate());
    let rate = rate.unwrap();
    choose(&mut window, "Full HD 16:9", "Vertical 9:16");
    let edits = vec![SettingsEdit::Master(quiet), SettingsEdit::FrameRate(rate)];
    let place = window.app().controller.place();
    let foreign = EditorCommand::EditProjectSettings { edits };
    let seat = window.app().controller.seat().at(place);
    window.app().controller.apply_at(seat, foreign).unwrap();
    window.click("Apply");
    let after = settings(&mut window);
    assert_eq!(after.frame_size(), FrameSize::new(1080, 1920).unwrap());
    assert_eq!((after.audio().master(), after.frame_rate()), (quiet, rate));
}

/// Свой размер печатают руками. Непонятное число проект не трогает, а окно говорит, что не так.
#[test]
fn a_wrong_number_is_explained() {
    let mut window = opened();
    let before = settings(&mut window);
    retype(&mut window, "1920", "wide");
    window.click("Apply");
    assert!(window.app().project_settings.is_open());
    let told = "Frame width must be a whole number.";
    assert!(window.harness.query_by_label(told).is_some());
    assert_eq!(settings(&mut window), before);
    retype(&mut window, "wide", "2000");
    window.press(Modifiers::NONE, Key::Enter);
    let size = settings(&mut window).frame_size();
    assert_eq!(size, FrameSize::new(2000, 1080).unwrap());
}

/// Cancel ничего не меняет, а новое открытие показывает проект, а не брошенный черновик.
#[test]
fn cancel_forgets_the_draft() {
    let mut window = opened();
    let before = settings(&mut window);
    retype(&mut window, "1080", "500");
    window.click("Cancel");
    assert_eq!(settings(&mut window), before);
    window.click(&before.label());
    let fields = window.harness.get_all_by_role(Role::TextInput);
    let shown = fields.into_iter().filter_map(|field| field.value());
    assert!(shown.into_iter().any(|text| text == "1080"));
}
