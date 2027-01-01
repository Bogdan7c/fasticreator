//! Стрелка возврата у строк настроек: есть у каждой изменённой, нет у нетронутой и возвращает именно то, что в строке.
use super::super::editing_tests::Window;
use crate::{
    preferences::{
        described::Audience,
        tree::{put, settings_of, tree_of},
    },
    state::settings_window::SettingsPage,
    ui::settings::returns::rows_with_arrows,
    workspace::{
        NetworkUse, ProxyMeasure, ProxySize, Setting, WorkspaceSettings, every_setting,
        setting_named,
    },
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use media_engine::films::FilmCoder;
use std::collections::BTreeSet;

/// Обычное значение этим настройкам возвращают иначе: у них на странице нет своей строки.
const OTHERWISE: [(&str, &str); 2] = [
    (
        "render_cache.video",
        "формат выбирают в таблице, и её первая строка — обычный",
    ),
    (
        "storage.folder",
        "у папки своя кнопка «Use the usual folder»",
    ),
];

/// Строки этой настройки на странице сейчас нет: в каталоге одна такая сеть, и выбирать не из чего.
const NOTHING_TO_CHOOSE: (&str, &str) = ("tracking.model", "Object model");

/// Выбор, без которого строки этой настройки на странице нет.
fn shown_with(name: &str, own: &mut WorkspaceSettings) {
    match name {
        "tracking.every_frames" => own.tracking.network = NetworkUse::Regular,
        "proxies.long_side" => own.proxies.size = ProxySize::Resolution,
        "proxies.options" | "proxies.key_every" | "proxies.measure" => {
            own.proxies.coder = Some(FilmCoder::Processor("libx264".to_owned()));
        }
        "proxies.megabits" => {
            own.proxies.coder = Some(FilmCoder::Processor("libx264".to_owned()));
            own.proxies.measure = ProxyMeasure::BitRate;
        }
        _ => {}
    }
}

fn opened_on(page: SettingsPage) -> Window {
    let mut window = Window::new();
    window.press(Modifiers::CTRL, Key::Comma);
    window.app().state.settings.page = page;
    window.settle();
    window
}

fn arrows(window: &Window) -> BTreeSet<String> {
    let nodes = window.harness.root().children_recursive();
    let labels = nodes.filter_map(|node| node.accesskit_node().label());
    labels.filter(|label| label.starts_with("Reset ")).collect()
}

/// Настройки, где эта стоит не как обычно.
fn changed(setting: &Setting, before: &WorkspaceSettings) -> WorkspaceSettings {
    if setting.name == "proxies.coder" {
        // Кодер бывает двух видов с именем внутри, и другое значение называют прямо.
        let mut now = before.clone();
        now.proxies.coder = Some(FilmCoder::Processor("libx264".to_owned()));
        return now;
    }
    let mut tree = tree_of(before);
    let other = setting.another(setting.value_in(&tree));
    let other = other.unwrap_or_else(|| panic!("{}: другого значения не придумать", setting.name));
    put(&mut tree, &setting.key.0, other);
    settings_of(&tree).unwrap()
}

#[test]
fn a_changed_row_has_an_arrow_and_it_brings_the_usual_back() {
    let mut window = opened_on(SettingsPage::General);
    for (page, (label, names)) in rows_with_arrows() {
        for name in names {
            let setting = setting_named(name).unwrap_or_else(|| panic!("нет настройки {name}"));
            let mut before = WorkspaceSettings::default();
            shown_with(name, &mut before);
            window.app().change_settings(|own| *own = before.clone());
            window.app().state.settings.page = page;
            window.settle();
            let arrow = format!("Reset {label}");
            let untouched = arrows(&window);
            assert!(!untouched.contains(&arrow), "{name}: {untouched:?}");

            let now = changed(setting, &before);
            window.app().change_settings(|own| *own = now);
            window.settle();
            if (*name, label) == NOTHING_TO_CHOOSE {
                let row = window.harness.query_by_label(label);
                assert!(row.is_none(), "строка появилась: проверяй и её");
                continue;
            }
            let mut expected = untouched.clone();
            expected.insert(arrow.clone());
            assert_eq!(arrows(&window), expected, "{name}");

            window.harness.get_by_label(&arrow).click_accesskit();
            window.settle();
            assert_eq!(**window.app().workspace().settings(), before, "{name}");
            assert_eq!(arrows(&window), untouched, "{name}");
        }
    }
}

/// Настройку завели на странице — у неё есть стрелка или причина, почему нет.
#[test]
fn every_setting_of_a_page_has_an_arrow_or_a_reason() {
    let with_arrow: BTreeSet<&str> = rows_with_arrows()
        .flat_map(|(_, (_, names))| names.iter().copied())
        .collect();
    let has_own_page = |own: &&Setting| {
        let page = own.field.how.page;
        // У записи чёрного ящика свой общий сброс, а кому и что открыто, обычным не бывает.
        page.is_some_and(|page| {
            !matches!(page, SettingsPage::Diagnostics | SettingsPage::Connections)
        }) && own.field.how.audience != Audience::Window
    };
    let on_pages = every_setting().iter().filter(has_own_page);
    let bare = on_pages.filter(|own| !with_arrow.contains(own.name.as_str()));
    let bare: BTreeSet<&str> = bare.map(|own| own.name.as_str()).collect();
    assert_eq!(bare, OTHERWISE.map(|(name, _)| name).into());
}

/// Стрелка появляется рядом с подписью, и ручка под мышью остаётся на месте.
#[test]
fn a_knob_does_not_move_when_the_arrow_appears() {
    let mut window = opened_on(SettingsPage::Noise);
    let knobs = |window: &Window| -> Vec<egui::Rect> {
        let spin = egui::accesskit::Role::SpinButton;
        let found = window.harness.get_all_by_role(spin);
        found.map(|node| node.rect()).collect()
    };
    let before = knobs(&window);
    window.app().change_settings(|own| own.noise.frames += 1);
    window.settle();
    assert_eq!(arrows(&window).len(), 1);
    assert_eq!(knobs(&window), before);
}
