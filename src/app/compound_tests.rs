//! Составные клипы так, как ими пользуется человек: клавиши, двойной щелчок, путь, библиотека.

use super::editing_tests::{PRIMARY, Window, seconds};
use crate::editor::DocumentOrigin;
use crate::library::CardKey;
use crate::model::ids::{ClipId, CompoundId};
use crate::model::project::{SequenceId, TrackKind};
use crate::state::EditorInputZone;
use crate::ui::editor_request::EditorActionRequest;
use egui::{Key, Modifiers, PointerButton, Pos2, Rect};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const NAME: &str = "Compound 1";
/// Ниже этой линии в окне теста лежит таймлайн.
const TIMELINE_TOP: f32 = 440.0;

/// Разрезанный на четвёртой секунде клип, вторая часть свёрнута в составной.
fn with_compound() -> (Window, ClipId, CompoundId) {
    let mut window = Window::new();
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::B);
    let second = window.video(1);
    window.app().state.select_clip(second);
    window.settle();
    window.press(Modifiers::ALT, Key::G);
    let clip = window.video(1);
    let compound = window.app().document().clip(clip).unwrap().compound();
    let compound = compound.expect("Alt+G не собрал составной клип");
    (window, clip, compound)
}

fn open(window: &mut Window) -> SequenceId {
    window.app().document().open_sequence()
}

/// Плашка клипа на таймлайне: имя есть ещё в библиотеке, инспекторе и пути.
fn chip(window: &Window, label: &str) -> Rect {
    window
        .harness
        .get_all_by_label_contains(label)
        .map(|node| node.rect())
        .filter(|rect| rect.top() > TIMELINE_TOP && rect.height() > 24.0)
        .min_by(|left, right| left.top().total_cmp(&right.top()))
        .unwrap_or_else(|| panic!("нет клипа {label}"))
}

fn card(window: &Window) -> Rect {
    window
        .harness
        .get_all_by_label_contains(NAME)
        .filter(|node| node.accesskit_node().role() == egui::accesskit::Role::Button)
        .map(|node| node.rect())
        .find(|rect| rect.top() < TIMELINE_TOP && rect.left() < 400.0)
        .expect("нет карточки составного клипа")
}

/// Кадр окна теста длится четверть секунды: с обычным порогом двойного щелчка в нём не сделать.
pub(super) fn double_click(window: &mut Window, at: Pos2) {
    window
        .harness
        .ctx
        .options_mut(|options| options.input_options.max_double_click_delay = 2.0);
    window.harness.event(egui::Event::PointerMoved(at));
    window.harness.step();
    for pressed in [true, false, true, false] {
        window.harness.event(egui::Event::PointerButton {
            pos: at,
            button: PRIMARY,
            pressed,
            modifiers: Modifiers::NONE,
        });
        window.harness.step();
    }
    window.settle();
}

#[test]
fn a_double_click_enters_and_the_path_leads_back() {
    let (mut window, _, compound) = with_compound();
    window.assert_pairs(&[(0.0, 4.0), (4.0, 8.0)]);
    window.seek(6.0);
    let at = chip(&window, NAME).center();
    double_click(&mut window, at);
    assert_eq!(open(&mut window), SequenceId::Compound(compound));
    window.assert_pairs(&[(0.0, 4.0)]);
    // Под курсором осталась та же картинка.
    assert_eq!(window.app().state.player.playhead(), seconds(2.0));

    window.seek(1.0);
    window.click("Project");
    assert_eq!(open(&mut window), SequenceId::Root);
    assert_eq!(window.app().state.player.playhead(), seconds(6.0));
    assert!(window.harness.query_by_label("Project").is_none());

    window.app().open_library_compound(compound);
    window.settle();
    assert_eq!(window.app().state.player.playhead(), seconds(1.0));
}

#[test]
fn keys_enter_leave_and_break_apart() {
    let (mut window, clip, compound) = with_compound();
    window.press(Modifiers::ALT, Key::ArrowDown);
    assert_eq!(open(&mut window), SequenceId::Compound(compound));
    window.press(Modifiers::ALT, Key::ArrowUp);
    assert_eq!(open(&mut window), SequenceId::Root);
    // В главном монтаже выходить некуда.
    window.press(Modifiers::ALT, Key::ArrowUp);
    assert_eq!(open(&mut window), SequenceId::Root);

    window.app().state.select_clip(clip);
    window.settle();
    window.press(Modifiers::ALT.plus(Modifiers::SHIFT), Key::G);
    window.assert_pairs(&[(0.0, 4.0), (4.0, 8.0)]);
    let clips = window.clips(TrackKind::Video);
    assert!(clips.iter().all(|clip| clip.compound().is_none()));
}

/// Клавиша на обычном клипе объясняет отказ, а не молчит.
#[test]
fn a_plain_clip_cannot_be_opened_or_broken_apart() {
    let mut window = Window::new();
    let clip = window.video(0);
    let before = window.app().document().clone();
    for request in [
        EditorActionRequest::OpenCompound,
        EditorActionRequest::BreakApartCompound,
        EditorActionRequest::MakeCompoundIndependent,
    ] {
        window.app().state.select_clip(clip);
        window.app().state.last_notice = None;
        let context = window.harness.ctx.clone();
        window.app().invoke_editor_action(request, &context);
        assert!(window.app().state.last_notice.is_some(), "{request:?}");
        assert!(*window.app().document() == before, "{request:?}");
    }
}

/// Правка внутри видна снаружи, а отмена приводит туда, где правили, и ничего не выделяет зря.
#[test]
fn undo_shows_the_place_of_the_change() {
    let (mut window, _, compound) = with_compound();
    window.press(Modifiers::ALT, Key::ArrowDown);
    window.seek(3.0);
    window.press(Modifiers::ALT, Key::CloseBracket);
    window.assert_pairs(&[(0.0, 3.0)]);
    window.press(Modifiers::ALT, Key::ArrowUp);
    window.assert_pairs(&[(0.0, 4.0), (4.0, 7.0)]);

    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(open(&mut window), SequenceId::Compound(compound));
    window.assert_pairs(&[(0.0, 4.0)]);
    assert_eq!(window.app().controller.view().trail().crumbs().len(), 1);
    assert!(window.app().state.selection().clips().is_empty());
}

/// Клип обрезан снаружи: внутри видно, какой кусок показан.
#[test]
fn the_shown_piece_is_known_inside() {
    let (mut window, clip, _) = with_compound();
    window.press(Modifiers::ALT, Key::ArrowDown);
    let document = window.app().document().clone();
    assert_eq!(
        window.app().controller.view().trail().window(&document),
        None
    );
    window.press(Modifiers::ALT, Key::ArrowUp);

    window.app().state.select_clip(clip);
    window.seek(7.0);
    window.press(Modifiers::ALT, Key::CloseBracket);
    window.app().state.select_clip(clip);
    window.press(Modifiers::ALT, Key::ArrowDown);
    let document = window.app().document().clone();
    let shown = window
        .app()
        .controller
        .view()
        .trail()
        .window(&document)
        .unwrap();
    assert_eq!((shown.start(), shown.end()), (seconds(0.0), seconds(3.0)));
}

/// Карточка ставит ещё одну копию мышью; копии общие, пока одну из них не отделят.
#[test]
fn a_library_card_is_dragged_and_a_copy_is_made_independent() {
    let (mut window, first, compound) = with_compound();
    let from = card(&window).center();
    let last = chip(&window, NAME);
    let to = Pos2::new(last.left() + 4.0, last.center().y);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(egui::Event::PointerMoved(from));
    window.harness.step();
    window.harness.event(button(from, true));
    window.harness.step();
    for part in 1..=6 {
        let at = from + (to - from) * (part as f32 / 6.0);
        window.harness.event(egui::Event::PointerMoved(at));
        window.harness.step();
    }
    window.harness.event(button(to, false));
    window.settle();
    let notice = window.app().state.last_notice.clone();
    assert_eq!(
        window.clips(TrackKind::Video).len(),
        3,
        "копия не встала: {from:?} -> {to:?} {last:?} {notice:?}"
    );
    assert_eq!(window.clips(TrackKind::Audio).len(), 3, "копия без звука");
    assert!(window.app().document().shares_compound(first));

    window.app().state.select_clip(first);
    let context = window.harness.ctx.clone();
    let detach = EditorActionRequest::MakeCompoundIndependent;
    window.app().invoke_editor_action(detach, &context);
    let document = window.app().document();
    assert!(!document.shares_compound(first));
    assert_ne!(document.clip(first).unwrap().compound(), Some(compound));
    assert_eq!(document.compounds().len(), 2);
}

/// Двойной щелчок по карточке открывает содержимое, даже когда клипа в монтаже уже нет.
#[test]
fn a_card_opens_its_compound_and_can_be_removed_when_unused() {
    let (mut window, clip, compound) = with_compound();
    let select = CardKey::Compound(compound);
    window.app().state.library.select_card(select);
    window
        .app()
        .state
        .activate_input_zone(EditorInputZone::Library);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(
        window.app().document().compounds().len(),
        1,
        "удалили занятый составной клип"
    );
    window.app().state.select_clip(clip);
    window
        .app()
        .state
        .activate_input_zone(EditorInputZone::Timeline);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(window.clips(TrackKind::Video).len(), 1);

    let at = card(&window).center();
    double_click(&mut window, at);
    assert_eq!(open(&mut window), SequenceId::Compound(compound));
    window.press(Modifiers::ALT, Key::ArrowUp);

    window.app().state.library.select_card(select);
    window
        .app()
        .state
        .activate_input_zone(EditorInputZone::Library);
    window.press(Modifiers::NONE, Key::Delete);
    assert!(window.app().document().compounds().is_empty());
    assert!(!window.app().state.library.is_card_selected(select));
}

/// Составной клип, открытый сейчас, не кладётся сам в себя: перенос объясняет отказ.
#[test]
fn the_open_compound_is_refused_by_its_own_timeline() {
    let (mut window, _, compound) = with_compound();
    window.press(Modifiers::ALT, Key::ArrowDown);
    window
        .app()
        .state
        .library
        .select_card(CardKey::Compound(compound));
    window.app().state.last_notice = None;
    window.press(Modifiers::NONE, Key::E);
    window.assert_pairs(&[(0.0, 4.0)]);
    assert!(window.app().state.last_notice.is_some());
}

#[test]
fn the_menu_of_a_compound_offers_its_actions() {
    let (mut window, _, compound) = with_compound();
    let at = chip(&window, NAME).center();
    window.click_at(at, PointerButton::Secondary, Modifiers::NONE);
    // Вторая такая же кнопка — в инспекторе.
    assert_eq!(window.harness.get_all_by_label("Break apart").count(), 2);
    window.click("Open compound clip");
    assert_eq!(open(&mut window), SequenceId::Compound(compound));
}

/// Из составного клипа экспортируется весь проект.
#[test]
fn export_from_inside_takes_the_whole_project() {
    let (mut window, _, _) = with_compound();
    window.press(Modifiers::ALT, Key::ArrowDown);
    window.app().open_export();
    window.settle();
    assert_eq!(open(&mut window), SequenceId::Root);
    window.assert_pairs(&[(0.0, 4.0), (4.0, 8.0)]);
}

/// Имя набрали и сразу щёлкнули по другому клипу: набранное не пропадает, а Escape отменяет.
#[test]
fn a_typed_name_survives_a_click_on_another_clip() {
    let (mut window, clip, compound) = with_compound();
    let role = egui::accesskit::Role::TextInput;
    for (typed, leave, expected) in [
        ("Intro", None, "Intro"),
        ("Other", Some(Key::Escape), "Intro"),
        ("Titles", Some(Key::Enter), "Titles"),
    ] {
        window.app().state.select_clip(clip);
        window.settle();
        let current = window.app().document().compound(compound).unwrap();
        let current = current.name().to_owned();
        let fields = window.harness.get_all_by_role(role);
        fields
            .into_iter()
            .find(|node| node.value().as_deref() == Some(current.as_str()))
            .expect("нет поля имени")
            .focus();
        window.settle();
        window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::A);
        window.harness.event(egui::Event::Text(typed.to_owned()));
        window.settle();
        if let Some(key) = leave {
            window.press(Modifiers::NONE, key);
        }
        let at = chip(&window, "talk.mp4").center();
        window.click_at(at, PRIMARY, Modifiers::NONE);
        window.settle();
        let name = window.app().document().compound(compound).unwrap().name();
        assert_eq!(name, expected);
    }
}

/// Имя набрали и открыли другой проект: набранное относилось к прежнему, а номер графики в новом такой же.
#[test]
fn a_typed_name_never_renames_the_graphic_of_another_project() {
    let (mut window, clip, compound) = with_compound();
    window.app().state.select_clip(clip);
    window.settle();
    let role = egui::accesskit::Role::TextInput;
    let is_name = |node: &egui_kittest::Node<'_>| node.value().as_deref() == Some(NAME);
    let field = window.harness.get_all_by_role(role).find(is_name);
    field.expect("нет поля имени").focus();
    window.settle();
    window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::A);
    window.harness.event(egui::Event::Text("Former".to_owned()));
    window.settle();
    let twin = window.app().document().clone();
    window.app().replace_document(twin, DocumentOrigin::New);
    window.settle();
    let name = |window: &mut Window| {
        let compound = window.app().document().compound(compound).unwrap();
        compound.name().to_owned()
    };
    assert_eq!(name(&mut window), NAME);
    // Выбрали другой клип: брошенный черновик не догоняет и тут.
    let other = window.video(0);
    window.app().state.select_clip(other);
    window.settle();
    assert_eq!(name(&mut window), NAME);
    window.app().state.select_clip(clip);
    window.settle();
    let fields = window.harness.get_all_by_role(role);
    let shown: Vec<_> = fields.filter_map(|node| node.value()).collect();
    assert!(!shown.iter().any(|text| text == "Former"), "{shown:?}");
}
