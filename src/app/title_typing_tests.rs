//! Набор титра прямо в просмотре: от двойного щелчка до текста в документе.
use super::tests::{Window, press, seconds, title, undo, window};
use crate::{
    app::EditorApp,
    library::LibraryTab,
    model::{
        ids::ClipId,
        project::ClipContent,
        text::{MovePreset, TextEdit, TextMotion},
    },
    ui::inspector::LivePreview,
};
use egui::{Event, ImeEvent, Key, Modifiers, PointerButton, Pos2, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;

fn text(window: &Window, clip: ClipId) -> String {
    match window.state().document().clip(clip).unwrap().content() {
        ClipContent::Text { text } => text.clone(),
        other => panic!("не титр: {other:?}"),
    }
}

fn frame_middle(window: &Window) -> Pos2 {
    window.get_by_label("Project frame").rect().center()
}

/// Нажимает и отпускает кнопку мыши в разных кадрах окна, как рука.
fn tap(window: &mut Window, at: Pos2, modifiers: Modifiers) {
    window.hover_at(at);
    for pressed in [true, false] {
        let button = Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        window.event_modifiers(button, modifiers);
        window.run_steps(1);
    }
}

fn double_tap(window: &mut Window, at: Pos2) {
    tap(window, at, Modifiers::NONE);
    tap(window, at, Modifiers::NONE);
    window.run_steps(3);
}

/// Ждёт, чтобы следующий щелчок не стал двойным.
fn pause(window: &mut Window) {
    window.run_steps(40);
}

fn type_in(window: &mut Window, letters: &str) {
    for letter in letters.chars() {
        window.event(Event::Text(letter.to_string()));
        window.run_steps(1);
    }
    window.run_steps(2);
}

fn key(window: &mut Window, modifiers: Modifiers, key: Key) {
    window.key_press_modifiers(modifiers, key);
    window.run_steps(3);
}

fn is_writing(app: &EditorApp) -> bool {
    app.state.title_tool.writing().is_some()
}

/// Окно, в котором уже печатают; выделен весь текст.
fn typing_in(letters: &str) -> (Window, ClipId) {
    let (mut window, clip) = window(letters);
    let middle = frame_middle(&window);
    double_tap(&mut window, middle);
    assert!(is_writing(window.state()));
    pause(&mut window);
    (window, clip)
}

#[test]
fn a_double_click_replaces_the_text_in_one_undo_step() {
    let (mut window, clip) = typing_in("Title");
    type_in(&mut window, "Ура !");
    assert_eq!(text(&window, clip), "Ура !");
    key(&mut window, Modifiers::NONE, Key::Enter);
    type_in(&mut window, "2");
    assert_eq!(text(&window, clip), "Ура !\n2");
    assert!(
        !window.state().state.player.is_playing(),
        "пробел — это буква"
    );

    key(&mut window, Modifiers::NONE, Key::Escape);
    assert!(!is_writing(window.state()));
    assert_eq!(
        text(&window, clip),
        "Ура !\n2",
        "Escape не теряет набранное"
    );
    undo(&mut window);
    assert_eq!(text(&window, clip), "Title", "весь набор — один шаг");
}

#[test]
fn a_new_session_is_its_own_undo_step() {
    let (mut window, clip) = typing_in("Title");
    type_in(&mut window, "Раз");
    key(&mut window, Modifiers::NONE, Key::Escape);
    let middle = frame_middle(&window);
    double_tap(&mut window, middle);
    type_in(&mut window, "Два");
    assert_eq!(text(&window, clip), "Два");
    key(&mut window, Modifiers::COMMAND, Key::Z);
    assert_eq!(text(&window, clip), "Раз");
    assert!(is_writing(window.state()), "отмена не выгоняет из набора");
}

#[test]
fn keys_of_the_editor_do_not_reach_the_montage() {
    let (mut window, clip) = typing_in("Title");
    key(&mut window, Modifiers::NONE, Key::End);
    for command in [Key::B, Key::S, Key::ArrowLeft, Key::ArrowRight, Key::Home] {
        key(&mut window, Modifiers::NONE, command);
    }
    key(&mut window, Modifiers::NONE, Key::Delete);
    assert_eq!(text(&window, clip), "itle", "Delete стёр букву, а не клип");
    assert_eq!(window.state().state.player.playhead(), seconds(0.0));
    // Из набора вышли — клавиша снова удаляет клип.
    key(&mut window, Modifiers::NONE, Key::Escape);
    key(&mut window, Modifiers::NONE, Key::Delete);
    assert!(window.state().document().clip(clip).is_none());
}

#[test]
fn a_click_puts_the_caret_between_letters_and_shift_selects() {
    let (mut window, clip) = typing_in("Привет");
    let middle = window.get_by_label("Title on the frame").rect().center();
    tap(&mut window, middle, Modifiers::NONE);
    pause(&mut window);
    let caret = window.state().state.title_tool.writing().unwrap().selection;
    assert!(caret.is_empty() && caret.caret() == 6, "{caret:?}");
    type_in(&mut window, "-");
    assert_eq!(text(&window, clip), "При-вет");

    // Правый край букв: щелчок с Shift выделяет до конца, и инспектор красит только их.
    let far = middle + Vec2::new(30.0, 0.0);
    tap(&mut window, far, Modifiers::SHIFT);
    pause(&mut window);
    let app = window.state();
    let part = app
        .state
        .title_tool
        .part_of(app.document().clip(clip).unwrap());
    assert!(part.is_some_and(|part| part.start == 7 && part.end > 7));
}

#[test]
fn a_moving_title_stands_still_while_it_is_typed() {
    let (mut window, clip) = window("Привет");
    let motion = TextMotion {
        entrance: Some(MovePreset::Rise.movement()),
        ..Default::default()
    };
    let command = crate::editor::EditorCommand::EditClipText {
        clip,
        edit: TextEdit::Motion(Box::new(motion)),
    };
    window
        .state_mut()
        .apply_actions(vec![crate::editor::EditorAction::Command(command)]);
    let middle = frame_middle(&window);
    double_tap(&mut window, middle);
    assert!(matches!(
        &window.state().preview,
        Some(LivePreview::Titles(edits)) if edits == &[(clip, TextEdit::Motion(Box::default()))]
    ));
    assert!(!title(&window, clip).motion().is_still());
    key(&mut window, Modifiers::NONE, Key::Escape);
    window.run_steps(2);
    assert!(window.state().preview.is_none());
}

#[test]
fn typing_ends_with_a_click_elsewhere() {
    let (mut window, clip) = typing_in("Title");
    let stage = window.get_by_label("Title on the frame").rect();
    tap(
        &mut window,
        stage.left_top() + Vec2::splat(6.0),
        Modifiers::NONE,
    );
    window.run_steps(2);
    assert!(!is_writing(window.state()));

    let middle = frame_middle(&window);
    pause(&mut window);
    double_tap(&mut window, middle);
    pause(&mut window);
    press(&mut window, Role::Button, "Finish typing");
    assert!(!is_writing(window.state()));
    assert_eq!(text(&window, clip), "Title");
}

#[test]
fn a_click_on_the_library_search_takes_the_keyboard_away() {
    let (mut window, clip) = window("Title");
    window.state_mut().state.library.tab = LibraryTab::Text;
    window.run_steps(4);
    let middle = frame_middle(&window);
    double_tap(&mut window, middle);
    assert!(is_writing(window.state()));
    let left_half = |node: &egui_kittest::Node<'_>| node.rect().right() < 450.0;
    let mut fields = window.get_all_by_role(Role::TextInput);
    let search = fields.find(left_half).unwrap().rect().center();
    drop(fields);
    tap(&mut window, search, Modifiers::NONE);
    type_in(&mut window, "neon");
    assert_eq!(
        text(&window, clip),
        "Title",
        "буквы поиска в титр не попали"
    );
    assert!(!is_writing(window.state()));
}

#[test]
fn a_slider_leaves_the_typing_going() {
    let (mut window, clip) = typing_in("Title");
    let size = title(&window, clip).style().format.size;
    let slider = window.get_by_role_and_label(Role::Slider, "Size").rect();
    // Справа от нынешнего положения ручки.
    let at = slider.right_center() - Vec2::new(20.0, 0.0);
    tap(&mut window, at, Modifiers::NONE);
    window.run_steps(4);
    assert_ne!(title(&window, clip).style().format.size, size);
    type_in(&mut window, "Ы");
    assert_eq!(text(&window, clip), "Ы");
}

#[test]
fn an_input_method_shows_its_word_and_then_keeps_it() {
    let (mut window, clip) = typing_in("Title");
    let preedit = |word: &str| {
        Event::Ime(ImeEvent::Preedit {
            text: word.to_owned(),
            active_range_chars: None,
        })
    };
    window.event(preedit(""));
    window.run_steps(2);
    assert_eq!(
        text(&window, clip),
        "Title",
        "пустое событие ничего не стёрло"
    );
    for word in ["か", "かな"] {
        window.event(preedit(word));
        window.run_steps(2);
        assert_eq!(text(&window, clip), word);
    }
    window.event(preedit(""));
    window.event(Event::Ime(ImeEvent::Commit("仮名".into())));
    window.run_steps(2);
    assert_eq!(text(&window, clip), "仮名");
    type_in(&mut window, "!");
    assert_eq!(text(&window, clip), "仮名!");
}

#[test]
fn letters_are_cut_and_pasted() {
    let (mut window, clip) = typing_in("Title");
    window.event(Event::Cut);
    window.run_steps(3);
    assert_eq!(text(&window, clip), "");
    assert!(
        is_writing(window.state()),
        "в пустом титре можно печатать дальше"
    );
    window.event(Event::Paste("Раз\nдва".into()));
    window.run_steps(3);
    assert_eq!(text(&window, clip), "Раз\nдва");
}
