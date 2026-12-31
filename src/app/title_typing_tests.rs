//! Набор титра прямо в просмотре: от двойного щелчка до текста в документе.
use super::tests::{Window, press, seconds, title, undo, window};
use crate::{
    app::{
        EditorApp,
        open_field_tests::{PACES, double_click_and_type},
    },
    editor::EditorCommand,
    library::LibraryTab,
    model::{
        ids::ClipId,
        motion::{Edge, MotionKind, MovePreset, Subject},
        project::{ClipContent, MotionEdit, Project},
    },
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
pub(in crate::app) fn typing_in(letters: &str) -> (Window, ClipId) {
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
    let kind = MotionKind::Move {
        edge: Edge::In,
        movement: MovePreset::Rise.movement(Subject::Letters),
    };
    let command = EditorCommand::EditClipMotion {
        clip,
        edit: MotionEdit::Add(kind),
    };
    window
        .state_mut()
        .apply_actions(vec![crate::editor::EditorAction::Command(command)]);
    let middle = frame_middle(&window);
    double_tap(&mut window, middle);
    let motions = |project: &Project| project.clip(clip).unwrap().motions().as_slice().len();
    let shown = window
        .state()
        .preview
        .as_ref()
        .expect("титр показан стоящим");
    assert_eq!(
        motions(&shown.applied_to(
            window.state().controller.stored_document(),
            window.state().controller.place(),
            window.state().controller.knowledge()
        )),
        0
    );
    assert_eq!(
        motions(window.state().document()),
        1,
        "в монтаже движение цело"
    );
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

/// Щелчок по числу рядом с ползунком открывает его для ввода.
fn edit_size(window: &mut Window) {
    let slider = window.get_by_role_and_label(Role::Slider, "Size").rect();
    let number = Pos2::new(slider.right() + 30.0, slider.center().y);
    tap(window, number, Modifiers::NONE);
    window.run_steps(4);
}

/// Enter, которым закончили ввод в другом поле, заменял выделенный титр новой строкой.
#[test]
fn enter_in_another_field_does_not_reach_the_title() {
    let (mut window, clip) = typing_in("Title");
    edit_size(&mut window);
    window.event(Event::Text("80".into()));
    window.run_steps(2);
    key(&mut window, Modifiers::NONE, Key::Enter);
    assert_eq!(title(&window, clip).style().format.size, 80.0);
    assert_eq!(text(&window, clip), "Title");
    assert!(is_writing(window.state()));

    press(&mut window, Role::ComboBox, "Font");
    window.event(Event::Text("Inter".into()));
    window.run_steps(6);
    key(&mut window, Modifiers::NONE, Key::Enter);
    assert_eq!(text(&window, clip), "Title");
    // Клавиатура вернулась к титру: следующая буква уже его.
    type_in(&mut window, "A");
    assert_eq!(text(&window, clip), "A");
}

#[test]
fn letters_chosen_in_the_inspector_are_the_ones_styled() {
    let (mut window, _) = typing_in("Раз два");
    window.get_by_role(Role::MultilineTextInput).focus();
    window.run_steps(3);
    window.key_press(Key::End);
    window.run_steps(2);
    for _ in 0..3 {
        window.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
        window.run_steps(1);
    }
    window.run_steps(3);
    assert!(is_writing(window.state()));
    assert!(window.query_by_label("Styling “два”").is_some());
}

/// Пустая строка под буквами — тоже текст: там стоит курсор.
#[test]
fn a_click_on_an_empty_line_goes_on_typing() {
    let (mut window, clip) = typing_in("Title");
    key(&mut window, Modifiers::NONE, Key::End);
    key(&mut window, Modifiers::NONE, Key::Enter);
    let app = window.state();
    let clip_now = app.document().clip(clip).unwrap();
    let presentation = clip_now.text_presentation().unwrap();
    let frame = app.document().settings().frame_size();
    let (set, origin) = crate::engine::titles::letters_on_frame(
        "Title\n",
        presentation,
        presentation.style(),
        frame,
    );
    let caret = set.caret_place(set.caret_before("Title\n".len()), 0.0);
    let below = f64::from(caret.top + caret.bottom) / 2.0 + origin[1];
    // Кадр вписан в просмотр по высоте или по ширине; середины у них общие.
    let stage = window.get_by_label("Title on the frame").rect();
    let (width, height) = (frame.width() as f32, frame.height() as f32);
    let scale = (stage.width() / width).min(stage.height() / height);
    let middle = stage.center();
    let at = Pos2::new(middle.x, middle.y + (below as f32 - height / 2.0) * scale);
    tap(&mut window, at, Modifiers::NONE);
    window.run_steps(2);
    assert!(is_writing(window.state()));
    type_in(&mut window, "x");
    assert_eq!(text(&window, clip), "Title\nx");
}

/// Ручки маски занимают просмотр: недопечатанный титр остался бы без анимации навсегда.
#[test]
fn opening_a_mask_ends_the_typing() {
    let (mut window, clip) = typing_in("Title");
    // Маски в самом низу длинного инспектора титра.
    window.get_by_label("Add mask").scroll_to_me();
    window.run_steps(6);
    window.get_by_label("Add mask").click();
    window.run_steps(6);
    window.get_by_label("Rectangle").click();
    window.run_steps(6);
    assert!(window.query_by_label("Mask on the frame").is_some());
    assert!(!is_writing(window.state()));
    assert_eq!(text(&window, clip), "Title");
}

/// Набранное сразу после двойного щелчка встаёт вместо выделенного титра, а не ставит маркер (`m`).
#[test]
fn a_title_takes_what_follows_the_double_click_at_once() {
    for pace in PACES {
        let (mut window, clip) = window("Привет");
        let middle = frame_middle(&window);
        double_click_and_type(&mut window, middle, pace);
        assert_eq!(text(&window, clip), "m", "{pace:?}");
        let markers = window.state().document().markers();
        assert!(markers.is_empty(), "{pace:?}");
    }
}
