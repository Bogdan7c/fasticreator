//! Список правок в живом окне: открыть, назвать, переставить, выключить, добавить ещё одну.
use super::editing_tests::{PRIMARY, Window};
use crate::{
    editor::EditorCommand,
    library::LibraryTab,
    model::{
        creative::{EffectInstance, EffectKind, EffectPlacement, FolderOrder},
        effects::BuiltInEffect,
        ids::ClipId,
    },
    state::effect_choice::ChosenEffect,
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable as _;

/// Клип с размытием, виньеткой и коррекцией — в таком порядке.
pub(super) fn graded() -> (Window, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(vec2(1360.0, 1100.0));
    let clip = window.video(0);
    for effect in [
        BuiltInEffect::GaussianBlur,
        BuiltInEffect::Vignette,
        BuiltInEffect::Correction,
    ] {
        let add = EditorCommand::AddClipEffect {
            clip,
            kind: EffectKind::from(effect),
            placement: EffectPlacement::Last,
        };
        window.app().controller.apply(add).unwrap();
    }
    window.app().state.select_clip(clip);
    window.settle();
    window.open_inspector_tab("Color");
    (window, clip)
}

fn effects(window: &Window, clip: ClipId) -> Vec<EffectInstance> {
    let document = window.harness.state().document();
    document.clip(clip).unwrap().effects().instances().to_vec()
}

fn titles(window: &Window, clip: ClipId) -> Vec<String> {
    let effects = effects(window, clip);
    effects
        .iter()
        .map(|effect| effect.title().to_owned())
        .collect()
}

fn row(window: &Window, name: &str) -> Rect {
    let row = window
        .harness
        .get_by_role_and_label(Role::RadioButton, name);
    row.rect()
}

fn has_row(window: &Window, name: &str) -> bool {
    let role = Role::RadioButton;
    let mut rows = window.harness.query_all_by_role_and_label(role, name);
    rows.next().is_some()
}

fn has_slider(window: &Window, name: &str) -> bool {
    let mut sliders = window
        .harness
        .query_all_by_role_and_label(Role::Slider, name);
    sliders.next().is_some()
}

pub(super) fn double_click(window: &mut Window, at: Pos2) {
    // Кадр в тестах длится четверть секунды, и обычного срока двойному щелчку мало.
    window.harness.ctx.options_mut(|options| {
        options.input_options.max_double_click_delay = 1.5;
    });
    // Прежние щелчки должны успеть забыться: иначе вышел бы тройной.
    window.harness.event(Event::PointerMoved(at));
    window.harness.run_steps(12);
    for pressed in [true, false, true, false] {
        window.harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    window.settle();
}

/// Перенести мышью: строка берётся не с первого же пикселя.
fn carry(window: &mut Window, from: Pos2, to: Pos2) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(Event::PointerMoved(from));
    window.harness.event(button(from, true));
    window.settle();
    for at in [from + vec2(0.0, 8.0), to] {
        window.harness.event(Event::PointerMoved(at));
        window.settle();
    }
    window.harness.event(button(to, false));
    window.settle();
}

#[test]
fn only_the_open_correction_shows_its_knobs() {
    let (mut window, clip) = graded();
    // Сначала открыта коррекция: за ней на эту вкладку и приходят.
    assert!(has_slider(&window, "Exposure") && !has_slider(&window, "Radius"));
    let blur = row(&window, "Gaussian blur").center();
    window.click_at(blur, PRIMARY, Modifiers::NONE);
    assert!(has_slider(&window, "Radius") && !has_slider(&window, "Exposure"));

    // У другого клипа свой выбор, а вернувшись, находят прежний.
    window.app().create_title();
    window.settle();
    assert!(has_slider(&window, "Exposure"));
    window.app().state.select_clip(clip);
    window.settle();
    assert!(has_slider(&window, "Radius"));
    // Открытую правку убрали — открывается коррекция.
    window.click("Remove effect");
    assert_eq!(titles(&window, clip), ["Vignette", "Color correction"]);
    assert!(has_slider(&window, "Exposure"));
}

#[test]
fn a_row_is_carried_to_its_new_place_in_one_step() {
    let (mut window, clip) = graded();
    let from = row(&window, "Color correction").center();
    let to = row(&window, "Gaussian blur").center() - vec2(0.0, 8.0);
    carry(&mut window, from, to);
    let moved = ["Color correction", "Gaussian blur", "Vignette"];
    assert_eq!(titles(&window, clip), moved);
    // В самый низ, и на место самой себя.
    let to = row(&window, "Vignette").center() + vec2(0.0, 8.0);
    let from = row(&window, "Color correction").center();
    carry(&mut window, from, to);
    let last = ["Gaussian blur", "Vignette", "Color correction"];
    assert_eq!(titles(&window, clip), last);
    let same = row(&window, "Vignette").center();
    carry(&mut window, same, same + vec2(0.0, 9.0));
    assert_eq!(titles(&window, clip), last);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(titles(&window, clip), moved, "одна отмена на перенос");
}

#[test]
fn a_correction_gets_a_name_of_its_own() {
    let (mut window, clip) = graded();
    let at = row(&window, "Color correction").center();
    let rename = |window: &mut Window, at: Pos2, keys: &str, end: Key| {
        double_click(window, at);
        window.harness.event(Event::Text(keys.into()));
        window.settle();
        window.press(Modifiers::NONE, end);
        window.settle();
    };
    rename(&mut window, at, "Skin", Key::Enter);
    assert_eq!(titles(&window, clip)[2], "Skin");
    let parameter = effects(&window, clip)[2].name().cloned();
    assert_eq!(parameter.unwrap().as_str(), "Skin");
    rename(&mut window, at, "Sky", Key::Escape);
    assert_eq!(titles(&window, clip)[2], "Skin", "Escape ничего не меняет");
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(titles(&window, clip)[2], "Color correction");
}

#[test]
fn the_dot_switches_a_correction_without_opening_it() {
    let (mut window, clip) = graded();
    let label = "Enable Vignette";
    let find = |window: &Window| {
        let role = Role::CheckBox;
        let dot = window.harness.get_by_role_and_label(role, label);
        dot.rect().center()
    };
    let dot = find(&window);
    window.click_at(dot, PRIMARY, Modifiers::NONE);
    assert!(!effects(&window, clip)[1].enabled());
    assert!(has_slider(&window, "Exposure"), "открыта прежняя правка");
    window.click_at(dot, PRIMARY, Modifiers::NONE);
    assert!(effects(&window, clip)[1].enabled());
}

#[test]
fn the_buttons_add_a_second_correction_or_lead_to_the_effects() {
    let (mut window, clip) = graded();
    let blur = row(&window, "Gaussian blur").center();
    window.click_at(blur, PRIMARY, Modifiers::NONE);
    window.click("Correction");
    // Новая встала сразу за открытой и открылась сама.
    let expected = [
        "Gaussian blur",
        "Color correction",
        "Vignette",
        "Color correction",
    ];
    assert_eq!(titles(&window, clip), expected);
    assert!(has_slider(&window, "Exposure"));
    window.app().state.library.select_tab(LibraryTab::Media);
    window.settle();
    window.click("Effect");
    assert_eq!(window.app().state.library.tab, LibraryTab::Effects);
}

pub(super) fn header(window: &Window, name: &str) -> Rect {
    let label = format!("{name} folder");
    window.harness.get_by_label(&label).rect()
}

/// Имена правок; лежащие в папке — с её именем впереди.
pub(super) fn layout(window: &Window, clip: ClipId) -> Vec<String> {
    let document = window.harness.state().document();
    let stack = document.clip(clip).unwrap().effects();
    let instances = stack.instances().iter();
    instances
        .map(|it| match it.folder().and_then(|id| stack.folder(id)) {
            Some(folder) => format!("{}/{}", folder.name.as_str(), it.title()),
            None => it.title().to_owned(),
        })
        .collect()
}

fn menu(window: &mut Window, at: Pos2, item: &str) {
    window.click_at(at, PointerButton::Secondary, Modifiers::NONE);
    window.settle();
    window.click(item);
    window.settle();
}

#[test]
fn a_folder_takes_rows_in_and_lets_them_out() {
    let (mut window, clip) = graded();
    let blur = row(&window, "Gaussian blur").center();
    window.click_at(blur, PRIMARY, Modifiers::NONE);
    window.click("Folder");
    let correction = "Color correction";
    assert_eq!(
        layout(&window, clip),
        ["Folder/Gaussian blur", "Vignette", correction]
    );

    // На нижнюю половину последней строки папки — внутрь.
    let to = row(&window, "Gaussian blur").center() + vec2(0.0, 8.0);
    let from = row(&window, correction).center();
    carry(&mut window, from, to);
    let inside = [
        "Folder/Gaussian blur",
        "Folder/Color correction",
        "Vignette",
    ];
    assert_eq!(layout(&window, clip), inside);

    // Над заголовком — наружу и раньше папки.
    let from = row(&window, "Gaussian blur").center();
    let to = header(&window, "Folder").center() - vec2(0.0, 8.0);
    carry(&mut window, from, to);
    let first = ["Gaussian blur", "Folder/Color correction", "Vignette"];
    assert_eq!(layout(&window, clip), first);

    // Папку несут целиком, а под последней папкой есть куда положить правку снаружи.
    let from = header(&window, "Folder").center();
    let to = row(&window, "Vignette").center() + vec2(0.0, 8.0);
    carry(&mut window, from, to);
    let last = ["Gaussian blur", "Vignette", "Folder/Color correction"];
    assert_eq!(layout(&window, clip), last);
    let from = row(&window, "Gaussian blur").center();
    let below = row(&window, correction).center_bottom() + vec2(0.0, 7.0);
    carry(&mut window, from, below);
    let outside = ["Vignette", "Folder/Color correction", "Gaussian blur"];
    assert_eq!(layout(&window, clip), outside);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(layout(&window, clip), last, "одна отмена на перенос");
}

#[test]
fn a_folder_is_named_folded_switched_and_taken_apart() {
    let (mut window, clip) = graded();
    let correction = row(&window, "Color correction").center();
    window.click_at(correction, PRIMARY, Modifiers::NONE);
    window.click("Folder");
    let at = header(&window, "Folder").center();
    double_click(&mut window, at);
    window.harness.event(Event::Text("Skin".into()));
    window.settle();
    window.press(Modifiers::NONE, Key::Enter);
    window.settle();
    assert_eq!(layout(&window, clip)[2], "Skin/Color correction");
    assert!(
        has_row(&window, "Color correction"),
        "двойной щелчок не сворачивает"
    );

    window.click_at(at, PRIMARY, Modifiers::NONE);
    assert!(!has_row(&window, "Color correction"));
    window.click_at(at, PRIMARY, Modifiers::NONE);
    assert!(has_row(&window, "Color correction"));

    menu(&mut window, at, "Side by side");
    let folder = |window: &Window| {
        let document = window.harness.state().document();
        document.clip(clip).unwrap().effects().folders()[0].clone()
    };
    assert_eq!(folder(&window).order, FolderOrder::SideBySide);
    let dot = window
        .harness
        .get_by_role_and_label(Role::CheckBox, "Enable Skin");
    let dot = dot.rect().center();
    window.click_at(dot, PRIMARY, Modifiers::NONE);
    assert!(!folder(&window).enabled);

    menu(&mut window, at, "Ungroup");
    assert_eq!(layout(&window, clip)[2], "Color correction");
    window.press(Modifiers::CTRL, Key::Z);
    menu(&mut window, at, "Remove with contents");
    assert_eq!(layout(&window, clip), ["Gaussian blur", "Vignette"]);
}

/// Правка уже в папке: новая папка начинается с новой коррекции, а та сразу открыта.
#[test]
fn a_second_folder_starts_with_a_correction() {
    let (mut window, clip) = graded();
    window.click("Folder");
    window.click("Folder");
    let expected = [
        "Gaussian blur",
        "Vignette",
        "Folder/Color correction",
        "Folder/Color correction",
    ];
    assert_eq!(layout(&window, clip), expected);
    let document = window
        .app()
        .document()
        .clip(clip)
        .unwrap()
        .effects()
        .clone();
    assert_eq!(document.folders().len(), 2);
    let last = document.instances()[3].id();
    let clip = window.app().document().clip(clip).unwrap().clone();
    let chosen = window.app().state.effect_choice.of(&clip);
    assert_eq!(chosen, Some(ChosenEffect::Placed(last)));
}

/// В низком окне на виду одна строка: ручки открытой правки важнее списка.
#[test]
fn a_low_window_folds_the_list() {
    let (mut window, _) = graded();
    window.harness.set_size(vec2(1280.0, 640.0));
    window.settle();
    assert!(!has_row(&window, "Vignette") && has_slider(&window, "Exposure"));
    window.click("Corrections and effects");
    window.settle();
    let vignette = row(&window, "Vignette").center();
    window.click_at(vignette, PRIMARY, Modifiers::NONE);
    window.settle();
    assert!(has_slider(&window, "Amount") && !has_slider(&window, "Exposure"));
    assert!(!has_row(&window, "Vignette"), "выбор сворачивает список");
}
