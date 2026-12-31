//! Поле, открытое щелчком, забирает клавиатуру тем же кадром: набранное сразу после щелчка достаётся ему, а не монтажу. `m` здесь не
//! случайна: вне поля она ставит маркер.
use super::{
    EditorApp,
    editing_tests::{PRIMARY, Window, seconds},
    effect_list_tests::{graded, header, layout},
    music_handle_tests::number_place,
    note_tests::window_with,
    speech_edit_tests::{FIRST, heard, place_of},
    table_tests::Studio,
    tests::ruler_band,
};
use egui::{Event, ImeEvent, Key, Modifiers, Pos2, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT as _, Queryable as _},
};

/// Буква так, как её присылает окно: клавиша, сама буква, отпускание.
pub(super) fn letter(key: Key, text: &str) -> Vec<Event> {
    let pressed = |pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    vec![pressed(true), Event::Text(text.to_owned()), pressed(false)]
}

/// Один щелчок: указатель пришёл, кнопку нажали и отпустили.
pub(super) fn click(at: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![Event::PointerMoved(at), button(true), button(false)]
}

/// Всё это приходит самым ближайшим кадром: сам по себе фокус поле взять ещё не успело.
pub(super) fn at_once(window: &mut Harness<'static, EditorApp>, events: Vec<Event>) {
    window.input_mut().events.extend(events);
    window.step();
}

/// Ждёт, чтобы следующий щелчок не сложился с прежними в тройной.
fn pause(window: &mut Harness<'static, EditorApp>) {
    for _ in 0..12 {
        window.step();
    }
}

/// Как набирают после щелчка: сразу следующим кадром или тем же самым, когда окно притормозило.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Pace {
    NextFrame,
    SameFrame,
}

pub(super) const PACES: [Pace; 2] = [Pace::NextFrame, Pace::SameFrame];

/// Двойной щелчок в точке и тут же буква.
pub(super) fn double_click_and_type(
    window: &mut Harness<'static, EditorApp>,
    at: Pos2,
    pace: Pace,
) {
    pause(window);
    let mut clicks = [click(at), click(at)].concat();
    let typed = letter(Key::M, "m");
    match pace {
        Pace::NextFrame => {
            at_once(window, clicks);
            at_once(window, typed);
        }
        Pace::SameFrame => {
            clicks.extend(typed);
            at_once(window, clicks);
        }
    }
    window.run_steps(3);
}

fn markers(window: &mut Window) -> usize {
    window.app().document().markers().len()
}

fn typed_into(window: &Window, label: &str) -> Option<String> {
    let role = Role::TextInput;
    let field = window.harness.query_by_role_and_label(role, label)?;
    field.accesskit_node().value()
}

#[test]
fn a_pattern_name_takes_what_is_typed_right_after_the_double_click() {
    for pace in PACES {
        let mut window = window_with("Bell");
        let name = window
            .harness
            .get_by_role_and_label(Role::Button, "Pattern name");
        let at = name.rect().center();
        double_click_and_type(&mut window.harness, at, pace);
        let typed = typed_into(&window, "Pattern name");
        assert_eq!(typed.as_deref(), Some("m"), "{pace:?}");
        assert_eq!(markers(&mut window), 0, "{pace:?}");
    }
}

#[test]
fn a_folder_name_takes_what_is_typed_right_after_the_double_click() {
    for pace in PACES {
        let (mut window, clip) = graded();
        let correction = window
            .harness
            .get_by_role_and_label(Role::RadioButton, "Color correction");
        let correction = correction.rect().center();
        window.click_at(correction, PRIMARY, Modifiers::NONE);
        window.click("Folder");
        let at = header(&window, "Folder").center();
        double_click_and_type(&mut window.harness, at, pace);
        window.press(Modifiers::NONE, Key::Enter);
        assert_eq!(layout(&window, clip)[2], "m/Color correction", "{pace:?}");
        assert_eq!(markers(&mut window), 0, "{pace:?}");
    }
}

#[test]
fn a_marker_name_takes_what_is_typed_right_after_the_double_click() {
    for pace in PACES {
        let mut window = Window::new();
        window.seek(4.0);
        window.press(Modifiers::NONE, Key::M);
        let shapes = window.harness.output().shapes.clone();
        let config = window.app().config.clone();
        let (.., ruler) = ruler_band(&shapes, &config).expect("линейки нет");
        let at = Pos2::new(window.point_at(4.0).x, ruler);
        double_click_and_type(&mut window.harness, at, pace);
        window.press(Modifiers::NONE, Key::Enter);
        assert_eq!(markers(&mut window), 1, "{pace:?}");
        let marker = &window.app().document().markers()[0];
        assert_eq!(marker.name(), Some("m"), "{pace:?}");
    }
}

#[test]
fn a_new_variant_name_keeps_what_is_typed_before_the_field_is_drawn() {
    let mut window = Window::new();
    window.click("File");
    window.harness.get_by_label("New Variant…").click();
    window.harness.step();
    at_once(&mut window.harness, letter(Key::M, "m"));
    window.settle();
    assert_eq!(typed_into(&window, "Variant name").as_deref(), Some("m"));
    assert_eq!(markers(&mut window), 0);
}

#[test]
fn a_cell_takes_what_is_typed_right_after_the_click() {
    let mut studio = Studio::new();
    studio.write("City;People\nKyiv;2 950 000\n");
    studio.import();
    studio.stop_following();
    studio.window.harness.get_by_label("Cell 1:1").click();
    studio.window.harness.step();
    at_once(&mut studio.window.harness, letter(Key::M, "m"));
    studio.window.settle();
    studio.window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(studio.rows()[1], "m|2 950 000");
    assert_eq!(markers(&mut studio.window), 0);
}

#[test]
fn a_heard_word_takes_what_is_typed_right_after_the_double_click() {
    for pace in PACES {
        let mut window = heard();
        let at = place_of(&window, FIRST, "два");
        double_click_and_type(&mut window.harness, at, pace);
        window.press(Modifiers::NONE, Key::Enter);
        assert_eq!(markers(&mut window), 0, "{pace:?}");
        let shown = window.harness.query_all_by_label_contains(" m ").count();
        assert!(shown > 0, "слово не заменено: {pace:?}");
    }
}

#[test]
fn the_timecode_takes_what_is_typed_right_after_the_click() {
    for pace in PACES {
        let mut window = Window::new();
        let fields = window.harness.query_all_by_role(Role::TextInput);
        let mut fields = fields.filter(|field| {
            let value = field.accesskit_node().value();
            value.as_deref() == Some("00:00:00:00")
        });
        let at = fields.next().expect("поле времени").rect().center();
        drop(fields);
        let mut events = click(at);
        let mut typed = vec![Event::Text("00:00:02:00".to_owned())];
        typed.extend(letter(Key::Enter, ""));
        if pace == Pace::NextFrame {
            at_once(&mut window.harness, events);
            events = typed;
        } else {
            events.extend(typed);
        }
        at_once(&mut window.harness, events);
        window.settle();
        let playhead = window.app().state.player.playhead();
        assert_eq!(playhead, seconds(2.0), "{pace:?}");
    }
}

/// Щёлкнули по числу и тут же набрали новое: оно встаёт вместо старого, а не приписывается к нему.
#[test]
fn a_number_takes_what_is_typed_right_after_the_click_instead_of_the_old_one() {
    for pace in PACES {
        let mut window = window_with("Bell");
        let mut events = click(number_place(&window, "Beats in a bar"));
        let mut typed = letter(Key::Num3, "3");
        typed.extend(letter(Key::Enter, ""));
        if pace == Pace::NextFrame {
            at_once(&mut window.harness, events);
            events = typed;
        } else {
            events.extend(typed);
        }
        at_once(&mut window.harness, events);
        window.settle();
        let beats = window.app().document().music().meter().beats();
        assert_eq!(beats, 3, "{pace:?}");
    }
}

/// Набрали в поле и тем же медленным кадром щёлкнули другое: набранное остаётся за тем полем, где его набирали. Другое поле нарисовано раньше и забрало бы фокус до
/// того, как первое набранное увидит. Набирают и клавишами, и через метод ввода.
#[test]
fn a_number_keeps_what_was_typed_just_before_a_click_on_another_field() {
    let composed = vec![Event::Ime(ImeEvent::Commit("3".to_owned()))];
    for typed in [letter(Key::Num3, "3"), composed] {
        let mut window = window_with("Bell");
        let tempo = number_place(&window, "Tempo");
        let beats = click(number_place(&window, "Beats in a bar"));
        at_once(&mut window.harness, beats);
        window.settle();
        let mut events = typed.clone();
        events.extend(click(tempo));
        at_once(&mut window.harness, events);
        window.settle();
        let beats = window.app().document().music().meter().beats();
        assert_eq!(beats, 3, "{typed:?}");
    }
}

/// Щёлкнули по числу, набрали своё и тут же дважды щёлкнули по имени узора. Щелчок в другом месте в двойной не входит, и поле имени открывается.
#[test]
fn a_double_click_opens_the_name_right_after_a_click_elsewhere() {
    let mut window = window_with("Bell");
    let name = window
        .harness
        .get_by_role_and_label(Role::Button, "Pattern name");
    let name = name.rect().center();
    let beats = number_place(&window, "Beats in a bar");
    pause(&mut window.harness);
    at_once(&mut window.harness, click(beats));
    let mut typed = letter(Key::Num3, "3");
    typed.extend(letter(Key::Enter, ""));
    at_once(&mut window.harness, typed);
    at_once(&mut window.harness, [click(name), click(name)].concat());
    window.settle();
    assert!(typed_into(&window, "Pattern name").is_some());
    assert_eq!(window.app().document().music().meter().beats(), 3);
}
