//! Только что выбранное — ещё не значит видимое: таймлайн спрятали и выбрали всё клавишами. Стирают лишь то, что успели нарисовать
//! выбранным.
use crate::{app::editing_tests::Window, workspace::PanelId};
use egui::{Event, Key, Modifiers};

/// Ролик, разрезанный пополам, курсор за его концом, таймлайна на экране нет: клипы не видны нигде.
fn with_hidden_clips() -> Window {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::B);
    window.app().state.select_nothing();
    window.seek(9.0);
    window.app().workspace.toggle_panel(PanelId::Timeline);
    window.settle();
    window
}

/// Одно нажатие клавиши ровно одним кадром, без пустого кадра перед ним.
fn frame_with_key(window: &mut Window, modifiers: Modifiers, key: Key) {
    let pressed = |pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    let events = [
        Event::ModifiersChanged(modifiers),
        pressed(true),
        pressed(false),
        Event::ModifiersChanged(Modifiers::NONE),
    ];
    window.harness.input_mut().events.extend(events);
    window.harness.step();
}

#[test]
fn delete_right_after_select_all_leaves_hidden_clips_alone() {
    let roads = [
        (Modifiers::NONE, Key::Delete),
        (Modifiers::SHIFT, Key::Delete),
        (Modifiers::CTRL, Key::X),
    ];
    for (modifiers, key) in roads {
        let mut window = with_hidden_clips();
        let before = window.app().document().clone();
        frame_with_key(&mut window, Modifiers::CTRL, Key::A);
        assert_eq!(window.app().state.selection().clips().len(), 4);
        window.app().state.last_notice = None;
        frame_with_key(&mut window, modifiers, key);
        window.settle();
        assert!(*window.app().document() == before, "{modifiers:?} {key:?}");
        assert!(window.app().clipboard.is_none(), "{modifiers:?} {key:?}");
        assert!(
            window.app().state.last_notice.is_some(),
            "{modifiers:?} {key:?}"
        );
    }
}

/// Выбор пришёл не нажатием — так приходит готовый ответ службы — и в том же кадре нажали Delete: выбранного ещё не видел никто.
#[test]
fn delete_leaves_alone_what_was_chosen_but_not_shown() {
    let mut window = with_hidden_clips();
    let before = window.app().document().clone();
    let clips: Vec<_> = before
        .tracks()
        .iter()
        .flat_map(|track| track.clips().iter().map(|clip| clip.id()))
        .collect();
    window.app().state.set_selection(&clips, false);
    window.press_at_once(Key::Delete);
    assert!(*window.app().document() == before);
}
