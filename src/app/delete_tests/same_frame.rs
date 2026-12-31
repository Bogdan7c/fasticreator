//! Щелчок и клавиша пришли в одном кадре: медленный кадр копит несколько нажатий. Delete и Cut берут то, что выбрали к тому нажатию,
//! а не раньше и не позже него: порядок нажатий — порядок выбора.
use super::EditorApp;
use crate::{
    app::{
        editing_tests::{PRIMARY, Window, seconds},
        note_tests::{place, score, window_with},
        pin_tests::{places, with_a_chosen_pin},
        tests::ruler_band,
    },
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        media::{MediaSourceSpec, MediaStreams},
    },
    state::last_choice::LastChoice,
};
use egui::{Event, Key, Modifiers, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;

const NONE: Modifiers = Modifiers::NONE;

/// Щелчок в точке: указатель пришёл, кнопку нажали и отпустили.
fn click(at: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PRIMARY,
        pressed,
        modifiers: NONE,
    };
    vec![Event::PointerMoved(at), button(true), button(false)]
}

/// Клавишу нажали и отпустили. Модификаторы приходят своими событиями, как от настоящего окна.
fn stroke(modifiers: Modifiers, key: Key) -> Vec<Event> {
    let pressed = |pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    vec![
        Event::ModifiersChanged(modifiers),
        pressed(true),
        pressed(false),
        Event::ModifiersChanged(NONE),
    ]
}

/// Всё это окно получает разом, одним кадром. Очередь нажатий раздаёт его по нескольким, и все они успевают пройти.
fn at_once(window: &mut Window, parts: &[Vec<Event>]) {
    let events = parts.iter().flatten().cloned();
    window.harness.input_mut().events.extend(events);
    window.settle();
    window.settle();
}

/// Ролик, разрезанный на четвёртой секунде, и маркер на седьмой. Щелчком выбрана первая половина.
struct Desk {
    window: Window,
    halves: [ClipId; 2],
    /// Середины половин на дорожке и маркер на линейке.
    on_half: [Pos2; 2],
    on_marker: Pos2,
}

impl Desk {
    fn new() -> Self {
        let mut window = Window::new();
        let clip = window.video(0);
        window.app().state.select_clip(clip);
        window.seek(4.0);
        window.press(Modifiers::CTRL, Key::B);
        let marker = EditorCommand::AddMarker { at: seconds(7.0) };
        window
            .app()
            .apply_actions(vec![EditorAction::Command(marker)]);
        window.settle();
        let halves = [0, 1].map(|index| window.video(index));
        let on_half = [2.0, 6.0].map(|at| window.point_at(at));
        let shapes = window.harness.output().shapes.clone();
        let config = window.app().config.clone();
        let (.., ruler) = ruler_band(&shapes, &config).expect("линейки нет");
        let on_marker = Pos2::new(window.point_at(7.0).x, ruler);
        window.click_at(on_half[0], PRIMARY, NONE);
        let mut desk = Self {
            window,
            halves,
            on_half,
            on_marker,
        };
        assert_eq!(desk.lit(), [true, false], "выбрана не первая половина");
        desk
    }

    fn app(&mut self) -> &mut EditorApp {
        self.window.app()
    }

    fn lit(&mut self) -> [bool; 2] {
        let halves = self.halves;
        halves.map(|clip| self.app().state.is_clip_selected(clip))
    }

    fn standing(&mut self) -> [bool; 2] {
        let halves = self.halves;
        halves.map(|clip| self.app().document().clip(clip).is_some())
    }

    fn markers(&mut self) -> usize {
        self.app().document().markers().len()
    }
}

#[test]
fn a_marker_clicked_before_delete_in_one_frame_is_what_goes() {
    for keys in [(NONE, Key::Delete), (Modifiers::SHIFT, Key::Delete)] {
        let mut desk = Desk::new();
        let marker = click(desk.on_marker);
        at_once(&mut desk.window, &[marker, stroke(keys.0, keys.1)]);
        assert_eq!(desk.standing(), [true, true], "стёрт клип: {keys:?}");
        assert_eq!(desk.markers(), 0, "маркер цел: {keys:?}");
    }
}

/// Вырезать маркер нельзя, а клип, выбранный раньше него, уже не цель. Ctrl+X окно присылает и клавишей, и своим событием.
#[test]
fn a_marker_clicked_before_cut_in_one_frame_keeps_the_clip() {
    for cut in [stroke(Modifiers::CTRL, Key::X), vec![Event::Cut]] {
        let mut desk = Desk::new();
        let marker = click(desk.on_marker);
        at_once(&mut desk.window, &[marker, cut.clone()]);
        assert_eq!(desk.standing(), [true, true], "вырезан клип: {cut:?}");
        assert!(desk.app().clipboard.is_none(), "{cut:?}");
        assert_eq!(desk.markers(), 1, "{cut:?}");
    }
}

#[test]
fn a_clip_clicked_before_delete_in_one_frame_is_what_goes() {
    let mut desk = Desk::new();
    let second = click(desk.on_half[1]);
    at_once(&mut desk.window, &[second, stroke(NONE, Key::Delete)]);
    assert_eq!(desk.standing(), [true, false]);
}

/// Нажали в обратном порядке: стирают то, что было выбрано к нажатию Delete, а щелчок после него только выбирает.
#[test]
fn a_clip_clicked_after_delete_in_one_frame_is_only_chosen() {
    let mut desk = Desk::new();
    let second = click(desk.on_half[1]);
    at_once(&mut desk.window, &[stroke(NONE, Key::Delete), second]);
    assert_eq!(desk.standing(), [false, true]);
    assert_eq!(desk.lit(), [false, true], "щелчок после Delete пропал");
}

#[test]
fn delete_between_two_clicks_takes_the_first_of_them() {
    let mut desk = Desk::new();
    let parts = [
        click(desk.on_half[1]),
        stroke(NONE, Key::Delete),
        click(desk.on_half[0]),
    ];
    at_once(&mut desk.window, &parts);
    assert_eq!(desk.standing(), [true, false]);
    assert!(desk.lit()[0], "последний щелчок пропал");
}

/// Щёлкнули и нажали Delete уже в следующем кадре: выбранного ещё не успели нарисовать, но выбрал его человек, и стирают его.
#[test]
fn delete_in_the_very_next_frame_still_takes_the_click() {
    let mut desk = Desk::new();
    let second = click(desk.on_half[1]);
    desk.window.harness.input_mut().events.extend(second);
    desk.window.harness.step();
    desk.window.press_at_once(Key::Delete);
    assert_eq!(desk.standing(), [true, false]);
}

/// То же с карточкой библиотеки: материал, который нигде не стоит, уходит, а выбранный клип остаётся.
#[test]
fn a_card_clicked_before_delete_in_one_frame_is_what_goes() {
    let mut desk = Desk::new();
    let streams = MediaStreams {
        video: true,
        audio: false,
    };
    let spec = MediaSourceSpec::new("spare.mp4", streams, seconds(3.0));
    let source = EditorCommand::AddMediaSource { spec };
    desk.app()
        .apply_actions(vec![EditorAction::Command(source)]);
    desk.window.settle();
    let card = desk.window.harness.get_all_by_label_contains("spare.mp4");
    let on_card = card.map(|node| node.rect().center()).next().unwrap();
    at_once(
        &mut desk.window,
        &[click(on_card), stroke(NONE, Key::Delete)],
    );
    assert_eq!(desk.standing(), [true, true], "стёрт клип");
    assert_eq!(desk.app().document().media_sources().len(), 1);
}

/// Выбор клавишей — тоже выбор, и порядок у него тот же.
#[test]
fn select_all_and_delete_in_one_frame_keep_their_order() {
    let all = stroke(Modifiers::CTRL, Key::A);
    let delete = stroke(NONE, Key::Delete);

    let mut desk = Desk::new();
    at_once(&mut desk.window, &[all.clone(), delete.clone()]);
    assert_eq!(desk.standing(), [false, false], "выбрали всё и стёрли");

    let mut desk = Desk::new();
    at_once(&mut desk.window, &[delete, all]);
    assert_eq!(
        desk.standing(),
        [false, true],
        "стёрли раньше, чем выбрали всё"
    );
}

/// Escape после Delete не меняет того, что стёрли: выбрана была булавка, она и уходит, а не клип под ней.
#[test]
fn escape_after_delete_in_one_frame_does_not_move_delete_to_the_clip() {
    let (mut window, clip) = with_a_chosen_pin();
    let parts = [stroke(NONE, Key::Delete), stroke(NONE, Key::Escape)];
    at_once(&mut window, &parts);
    let document = window.app().document();
    assert!(document.clip(clip).is_some(), "стёрт клип вместо булавки");
    assert!(places(&window, clip).is_empty(), "булавка цела");
}

/// Кнопка «Delete» на полке таймлайна. Подсказка кнопки называет и клавиши.
fn delete_button(window: &Window) -> Pos2 {
    let button = window.harness.get_by_label_contains("Delete (");
    button.rect().center()
}

/// Два щелчка в разных местах, пришедшие разом: оба остаются там, где сделаны, и кнопка стирает выбранное первым.
#[test]
fn a_marker_clicked_before_the_delete_button_in_one_frame_is_what_goes() {
    let mut desk = Desk::new();
    let marker = click(desk.on_marker);
    let button = click(delete_button(&desk.window));
    at_once(&mut desk.window, &[marker, button]);
    assert_eq!(desk.standing(), [true, true], "стёрт клип");
    assert_eq!(desk.markers(), 0, "маркер цел");
}

#[test]
fn a_clip_clicked_before_the_delete_button_in_one_frame_is_what_goes() {
    let mut desk = Desk::new();
    let second = click(desk.on_half[1]);
    let button = click(delete_button(&desk.window));
    at_once(&mut desk.window, &[second, button]);
    assert_eq!(desk.standing(), [true, false]);
}

/// Щёлкнули и только повели мышь к кнопке: щелчок не переезжает на неё вслед за указателем.
#[test]
fn a_click_stays_where_it_was_made_when_the_pointer_moves_on() {
    let mut desk = Desk::new();
    let marker = click(desk.on_marker);
    let moved = vec![Event::PointerMoved(delete_button(&desk.window))];
    at_once(&mut desk.window, &[marker, moved]);
    assert_eq!(desk.standing(), [true, true], "стёрт клип");
    assert_eq!(desk.markers(), 1, "стёрт маркер");
    let last = desk.app().state.last_choice();
    assert!(matches!(last, LastChoice::Marker(_)), "{last:?}");
}

/// Удержанный Ctrl+X присылает одно «вырезать» за другим. Они не копятся в очередь, и щелчок после них не ждёт каждого.
#[test]
fn a_held_cut_does_not_queue_up() {
    let mut desk = Desk::new();
    let second = click(desk.on_half[1]);
    let events = std::iter::repeat_n(Event::Cut, 6).chain(second);
    desk.window.harness.input_mut().events.extend(events);
    desk.window.harness.step();
    desk.window.harness.step();
    assert_eq!(desk.standing(), [false, true], "не вырезан выбранный");
    assert_eq!(desk.lit(), [false, true], "щелчок всё ещё ждёт");
}

/// Повтор удерживаемой отмены возвращает клип и выбирает его. Delete, нажатый следом, ждёт, пока вернувшееся покажут.
#[test]
fn a_held_undo_shows_what_it_brought_back_before_delete_takes_it() {
    let mut desk = Desk::new();
    desk.window.press(NONE, Key::Delete);
    let marker = EditorCommand::AddMarker { at: seconds(8.0) };
    desk.app()
        .apply_actions(vec![EditorAction::Command(marker)]);
    desk.window.settle();
    let undo = |pressed| Event::Key {
        key: Key::Z,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::CTRL,
    };
    // Нажали и держат: отпускания нет.
    let held = [Event::ModifiersChanged(Modifiers::CTRL), undo(true)];
    desk.window.harness.input_mut().events.extend(held);
    desk.window.harness.step();
    // Ещё кадр без нажатий: очередь уже не помнит, что перед повтором что-то выбирали.
    desk.window.harness.step();
    assert_eq!(desk.markers(), 1, "первая отмена не прошла");

    let repeat = [undo(true), undo(false), Event::ModifiersChanged(NONE)];
    let events = repeat.into_iter().chain(stroke(NONE, Key::Delete));
    desk.window.harness.input_mut().events.extend(events);
    desk.window.harness.step();
    assert_eq!(desk.standing(), [true, true], "стёрт раньше, чем показан");
    desk.window.settle();
    assert_eq!(desk.standing(), [false, true], "Delete пропал");
}

/// Фокус ушёл, пока стирающая клавиша ждала своего кадра: что человек видел к этому времени, уже не узнать.
#[test]
fn a_waiting_delete_is_forgotten_when_the_window_loses_focus() {
    let lost = vec![Event::WindowFocused(false)];
    for erase in [stroke(NONE, Key::Delete), vec![Event::Cut]] {
        let mut desk = Desk::new();
        let second = click(desk.on_half[1]);
        at_once(&mut desk.window, &[second, erase.clone(), lost.clone()]);
        assert_eq!(desk.standing(), [true, true], "{erase:?}");
        assert_eq!(desk.lit(), [false, true], "щелчок пропал: {erase:?}");
    }
}

/// То же, когда фокус ушёл уже после того, как щелчок разобрали, а Delete остался ждать.
#[test]
fn a_delete_still_waiting_is_forgotten_by_a_later_focus_loss() {
    let mut desk = Desk::new();
    let second = click(desk.on_half[1]);
    let events = [second, stroke(NONE, Key::Delete)].concat();
    desk.window.harness.input_mut().events.extend(events);
    desk.window.harness.step();
    let lost = Event::WindowFocused(false);
    desk.window.harness.input_mut().events.push(lost);
    desk.window.settle();
    desk.window.settle();
    assert_eq!(desk.standing(), [true, true]);
}

/// Отпускание ушло в другое окно. Вернулись, щёлкнули и нажали снова: это новое нажатие, а не повтор прежнего.
#[test]
fn a_key_released_elsewhere_is_not_taken_for_a_held_one() {
    let mut desk = Desk::new();
    desk.window.click_at(desk.on_marker, PRIMARY, NONE);
    let pressed = Event::Key {
        key: Key::Delete,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: NONE,
    };
    desk.window.harness.input_mut().events.push(pressed.clone());
    desk.window.harness.step();
    assert_eq!(desk.markers(), 0);
    desk.window.click_at(desk.on_half[0], PRIMARY, NONE);
    let back = vec![Event::WindowFocused(false), Event::WindowFocused(true)];
    let second = click(desk.on_half[1]);
    at_once(&mut desk.window, &[back, second, vec![pressed]]);
    assert_eq!(desk.standing(), [true, false], "стёрт выбранный до щелчка");
}

/// Щёлкнули у самой границы ноты, рука после отпускания уехала на пару точек к соседней и нажала Delete, всё одним кадром: стирают ту,
/// по которой щёлкнули.
#[test]
fn a_hand_that_drifted_after_a_click_does_not_move_the_delete_to_the_neighbor() {
    let mut window = window_with("Bell");
    for quarter in [1.2, 1.7] {
        let at = place(&window, quarter, 0);
        window.click_at(at, PRIMARY, NONE);
    }
    assert_eq!(score(&window), [(1.0, 1.5, 60.0), (1.5, 2.0, 60.0)]);
    let border = place(&window, 1.5, 0);
    let drift = Vec2::new(2.0, 0.0);
    let mut events = click(border - drift);
    events.push(Event::PointerMoved(border + drift));
    at_once(&mut window, &[events, stroke(NONE, Key::Delete)]);
    assert_eq!(score(&window), [(1.5, 2.0, 60.0)]);
}

/// Окно перестало рисоваться, пока Delete ждал своего кадра: вернувшись через минуту, оно ничего не стирает.
#[test]
fn a_delete_left_waiting_while_nothing_was_drawn_erases_nothing() {
    let mut desk = Desk::new();
    let second = click(desk.on_half[1]);
    let harness = &mut desk.window.harness;
    harness.input_mut().time = Some(1.0);
    let events = [second, stroke(NONE, Key::Delete)].concat();
    harness.input_mut().events.extend(events);
    harness.step();
    harness.input_mut().time = Some(60.0);
    desk.window.settle();
    desk.window.settle();
    assert_eq!(desk.lit(), [false, true], "щелчок прошёл");
    assert_eq!(desk.standing(), [true, true]);
}
