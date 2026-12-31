//! Окно настроек в настоящем окне редактора: открыть, поменять, увидеть последствия.
use super::super::editing_tests::Window;
use crate::{
    engine::cache_care::CacheKind,
    state::settings_window::SettingsPage,
    theme::ThemeChoice,
    ui::editor_request::EditorActionRequest,
    workspace::{CutoutOrder, NetworkUse, OccupiedChoice, storage::make_corner_in},
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{By, Queryable as _};
use model_store::Presence;
use std::time::Duration;

fn opened() -> Window {
    let mut window = Window::new();
    window.press(Modifiers::CTRL, Key::Comma);
    window.settle();
    assert!(window.app().state.settings.is_open());
    window
}

/// Щёлкает по тумблеру, а не по подписи с тем же именем.
fn flip(window: &mut Window, label: &str) {
    let switch = window.harness.get_by_role_and_label(Role::CheckBox, label);
    switch.click();
    window.settle();
}

#[test]
fn settings_open_with_a_key_and_change_the_editor_at_once() {
    let mut window = opened();
    window.click("Light");
    assert_eq!(
        window.app().workspace().settings().theme,
        ThemeChoice::Light
    );
    flip(&mut window, "Autosave");
    let autosave = window.app().workspace().settings().autosave;
    assert_eq!(window.app().save.autosave_enabled(), autosave);

    window.click("Playback");
    let before = window.app().workspace().settings().pause_on_scrub;
    flip(&mut window, "Pause while scrubbing");
    assert_ne!(window.app().workspace().settings().pause_on_scrub, before);

    window.click("Timeline");
    let label = OccupiedChoice::FreeTrack.label();
    let shown = |node: &egui_kittest::Node<'_>| node.value().as_deref() == Some(label);
    let list = window.harness.get_all_by_role(Role::ComboBox).find(shown);
    list.expect("выбор стоит на странице").click();
    window.settle();
    window.click("Replaces what is there");
    let occupied = window.app().workspace().settings().occupied;
    assert_eq!(occupied.clip, OccupiedChoice::Replace);

    window.click("Tracking");
    window.click("Every frame");
    let tracking = window.app().workspace().settings().tracking.clone();
    assert_eq!(tracking.network, NetworkUse::EveryFrame);

    window.click("Object masks");
    flip(&mut window, "Start after picking");
    window.click("Shape first");
    window.click("2160p");
    let masks = window.app().workspace().settings().object_masks.clone();
    assert!(!masks.start_at_once);
    assert_eq!(
        (masks.order, masks.edge_size),
        (CutoutOrder::ShapeFirst, 2160)
    );

    // Пока окно открыто, монтаж под ним клавиш не слышит.
    let clips = window.app().document().tracks().len();
    window.press(Modifiers::CTRL, Key::A);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(window.app().document().tracks().len(), clips);
    window.press(Modifiers::NONE, Key::Escape);
    assert!(!window.app().state.settings.is_open());
}

/// По умолчанию — сеть, на результате которой можно зарабатывать, но выбор за человеком: рядом честно сказано о
/// запрете, а дальше программа работает с тем, что он выбрал.
#[test]
fn another_surface_network_is_a_choice_with_a_plain_warning() {
    let mut window = opened();
    window.click("Tracking");
    let is_shown = |window: &Window, text: &str| {
        let text = By::new().label_contains(text);
        window.harness.query(text).is_some()
    };
    let models = window.app().fake_models.clone();
    window.app().puts_model("edgetam", Presence::Ready);
    window.app().puts_model("da3-base", Presence::Ready);
    let relief = |window: &mut Window| {
        let folders = window.app().tracking_network.surface_folders();
        folders.map(|(relief, _)| relief.file_name().unwrap().to_owned())
    };
    assert!(is_shown(&window, "Apache-2.0"));
    assert!(!is_shown(&window, "Non-commercial use only"));
    assert_eq!(relief(&mut window).unwrap(), "da3-base");

    window.click("MoGe-2 ViT-S");
    assert!(is_shown(&window, "Non-commercial use only"));
    let chosen = window
        .app()
        .workspace()
        .settings()
        .tracking
        .surfaces
        .clone();
    assert_eq!(chosen.as_deref(), Some("moge-2-vits-normal"));
    // Её ещё нет на диске: предлагают скачать именно её.
    assert_eq!(relief(&mut window), None);
    assert!(is_shown(&window, "(141 MB)"));
    window.click("Download");
    models.wait_for("moge-2-vits-normal");
    window
        .app()
        .puts_model("moge-2-vits-normal", Presence::Ready);
    window.click("Stop download");
    assert_eq!(relief(&mut window).unwrap(), "moge-2-vits-normal");

    window.click("Depth Anything 3 Base");
    assert_eq!(window.app().workspace().settings().tracking.surfaces, None);
    assert_eq!(relief(&mut window).unwrap(), "da3-base");
}

#[test]
fn the_storage_page_shows_and_clears_what_is_on_disk() {
    let home = std::env::temp_dir().join(format!("fasticreator-settings-{}", std::process::id()));
    let covers = home.join(CacheKind::Covers.folder());
    std::fs::create_dir_all(&covers).unwrap();
    let file = covers.join("00000000000000aa");
    std::fs::write(&file, vec![0; 2_500_000]).unwrap();
    let mut window = Window::with_cache(home.clone());
    let context = window.harness.ctx.clone();
    let open = EditorActionRequest::OpenSettings;
    window.app().invoke_editor_action(open, &context);
    window.app().state.settings.page = SettingsPage::Storage;
    let wait = |window: &mut Window, bytes: u64| {
        for _ in 0..200 {
            window.settle();
            let known = window.app().state.settings.cache;
            if known.is_some_and(|usage| usage.whole() == bytes) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("диск так и не обошли");
    };
    wait(&mut window, 2_500_000);
    window.harness.get_by_label("2.5 MB");
    // Очистить можно только то, что есть: остальные кнопки выключены.
    window.click("Clear");
    wait(&mut window, 0);
    window.settle();
    // Сказано, сколько стёрли на самом деле.
    window.harness.get_by_label("Cleared 2.5 MB from the disk.");
    assert!(!file.exists());
    std::fs::remove_dir_all(home).unwrap();
}

/// Маски очистили, и их тут же считают заново: плёнка растёт кадр за кадром, и работа об этом ещё ничего не сказала. Пока страница открыта, числа на ней идут за диском, и очистить
/// можно снова. Ушли на другую страницу и вернулись — показано нынешнее.
#[test]
fn the_storage_page_follows_the_disk_while_it_is_open() {
    let home = std::env::temp_dir().join(format!("fasticreator-storage-{}", std::process::id()));
    let masks = home.join(CacheKind::Cutouts.folder());
    std::fs::create_dir_all(&masks).unwrap();
    let film = masks.join("00000000000000aa");
    std::fs::write(&film, vec![0; 2_500_000]).unwrap();
    let mut window = Window::with_cache(home.clone());
    let context = window.harness.ctx.clone();
    let open = EditorActionRequest::OpenSettings;
    window.app().invoke_editor_action(open, &context);
    window.app().state.settings.page = SettingsPage::Storage;
    let shows = |text: &'static str| {
        move |window: &mut Window| window.harness.query_by_label(text).is_some()
    };
    window.wait_until("первого взгляда", shows("2.5 MB"));
    window.click("Clear");
    window.wait_until("очистки", |window| {
        let known = window.app().state.settings.cache;
        known.is_some_and(|usage| usage.whole() == 0)
    });

    std::fs::write(&film, vec![0; 4_000_000]).unwrap();
    window.wait_until("полка выросла", shows("4.0 MB"));
    window.click("Clear");
    window.wait_until("очистили и новое", |_| !film.exists());

    std::fs::write(&film, vec![0; 1_500_000]).unwrap();
    window.app().state.settings.page = SettingsPage::General;
    window.settle();
    window.app().state.settings.page = SettingsPage::Storage;
    window.wait_until("страницу открыли снова", shows("1.5 MB"));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_chosen_folder_gets_its_own_corner_and_waits_for_a_restart() {
    let home = std::env::temp_dir().join(format!("fasticreator-folder-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let mut window = opened();
    window.app().state.settings.page = SettingsPage::Storage;
    window.app().choose_cache_folder(make_corner_in(&home));
    let chosen = home.join("fasticreator-cache");
    let folder = window.app().workspace().settings().storage.folder.clone();
    assert_eq!(folder.as_deref(), Some(chosen.as_path()));
    assert!(chosen.is_dir());
    // Ту же папку выбрали ещё раз: матрёшки не выходит.
    window.app().choose_cache_folder(make_corner_in(&chosen));
    let folder = window.app().workspace().settings().storage.folder.clone();
    assert_eq!(folder.as_deref(), Some(chosen.as_path()));
    window.settle();
    window.click("Use the usual folder");
    assert_eq!(window.app().workspace().settings().storage.folder, None);
    std::fs::remove_dir_all(home).unwrap();
}

/// Одно движение руки по ползунку — одна операция настроек, а следующее нажатие начинает новую.
#[test]
fn one_drag_signs_settings_with_one_operation() {
    let mut window = opened();
    let from = window.harness.get_by_label("Light").rect().center();
    let to = from + egui::Vec2::new(30.0, 0.0);
    let signed = |window: &mut Window| window.app().settings_signature();
    window.harness.hover_at(from);
    window.settle();
    window.harness.drag_at(from);
    window.harness.step();
    let pressed = signed(&mut window);
    assert!(pressed.client.is_some() && pressed.operation.is_some());
    window.harness.hover_at(to);
    window.harness.step();
    assert_eq!(signed(&mut window), pressed, "то же движение");
    // Вторая кнопка посреди протяжки: нажали и отпустили, а первую всё держат.
    for is_pressed in [true, false] {
        window.harness.event(egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Secondary,
            pressed: is_pressed,
            modifiers: Modifiers::NONE,
        });
        window.harness.step();
        assert_eq!(signed(&mut window), pressed, "вторая кнопка: {is_pressed}");
    }
    // Только отпускание: `drop_at` проверок тут же уводит и курсор, отдельным кадром.
    window.harness.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    window.harness.step();
    assert_eq!(signed(&mut window), pressed, "последнее значение движения");
    window.harness.drag_at(from);
    window.harness.step();
    let next = signed(&mut window);
    assert_eq!(next.client, pressed.client);
    assert_ne!(next.operation, pressed.operation, "новое нажатие");
    window.harness.drop_at(from);
    window.settle();
}
