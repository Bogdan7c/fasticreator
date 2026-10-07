//! Ввод после egui-winit проверяется на настоящем UI, а не только translator helpers.
use super::tests::{pointer_events, raw_input, run_frame_output, text_center};
use super::*;
use crate::state::EditorInputZone;
use egui::{Context, Event, ImeEvent, Key, Modifiers, OutputCommand};

fn frame(
    context: &Context,
    app: &mut EditorApp,
    events: Vec<Event>,
    time: f64,
) -> egui::FullOutput {
    run_frame_output(context, app, raw_input(events, time))
}
fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            command: true,
            ..Modifiers::CTRL
        },
    }
}

#[test]
fn native_semantic_copy_paste_reaches_timeline_once_and_draws_the_new_clip() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let context = Context::default();
    let clip = app.document().tracks()[2].clips()[0].id();
    let before = app.document().clip_count();
    app.state.select_clip(clip);
    app.state.activate_input_zone(EditorInputZone::Timeline);
    frame(&context, &mut app, Vec::new(), 0.0);
    let output = frame(&context, &mut app, vec![key(Key::C), Event::Copy], 0.1);
    let copied: Vec<_> = output
        .platform_output
        .commands
        .iter()
        .filter_map(|command| match command {
            OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(copied, ["Fasticut clip selection"]);
    assert_eq!(
        app.document().clip_count(),
        before,
        "Copy is not a document edit"
    );
    app.state
        .player
        .place_playhead_for_tests(app.document().clip(clip).unwrap().end());
    frame(
        &context,
        &mut app,
        vec![key(Key::V), Event::Paste(copied[0].clone())],
        0.2,
    );
    assert_eq!(
        app.document().clip_count(),
        before + 1,
        "Key + semantic event must not paste twice"
    );
    assert!(app.controller.can_undo());
    // Новый clip лежит за прежним viewport. Настоящий Fit показывает обе плашки;
    // наличие произвольного UI mesh не было бы доказательством render нового clip.
    app.invoke_editor_action(editor_actions::EditorActionRequest::ZoomToFit, &context);
    let output = frame(&context, &mut app, Vec::new(), 0.3);
    let label = app.document().clip(clip).unwrap().name();
    let timeline = egui::PanelState::load(&context, crate::workspace::PanelId::Timeline.panel_id())
        .unwrap()
        .outer_rect;
    let mut texts = Vec::new();
    for shape in &output.shapes {
        // Inspector может повторять выбранное имя; считаем только timeline painter.
        if shape.clip_rect.min.y >= timeline.top() {
            super::tests::collect_text(&shape.shape, &mut texts);
        }
    }
    assert_eq!(
        texts.iter().filter(|text| text.as_str() == label).count(),
        2,
        "both original and pasted clip labels reach the timeline painter"
    );
    assert_eq!(app.document().clip_count(), before + 1);
}

#[test]
fn ime_text_copy_cut_paste_edit_the_search_field_without_editing_the_project() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let context = Context::default();
    let document = app.document().clone();
    let output = frame(&context, &mut app, Vec::new(), 0.0);
    let search = text_center(&output.shapes, "Search for file names, scenes, or dialogs")
        .expect("search is drawn");
    frame(&context, &mut app, pointer_events(search, true), 0.1);
    frame(&context, &mut app, pointer_events(search, false), 0.2);
    assert!(context.egui_wants_keyboard_input());
    frame(
        &context,
        &mut app,
        vec![Event::Ime(ImeEvent::Preedit {
            text: "пош".into(),
            active_range_chars: Some(0..3),
        })],
        0.3,
    );
    frame(
        &context,
        &mut app,
        vec![Event::Ime(ImeEvent::Commit("пошук".into()))],
        0.4,
    );
    assert_eq!(app.state.library.query.search, "пошук");
    frame(&context, &mut app, vec![key(Key::A)], 0.5);
    let output = frame(&context, &mut app, vec![Event::Copy], 0.6);
    assert!(
        output
            .platform_output
            .commands
            .iter()
            .any(|command| matches!(command, OutputCommand::CopyText(text) if text == "пошук"))
    );
    frame(&context, &mut app, vec![Event::Cut], 0.7);
    assert_eq!(app.state.library.query.search, "");
    frame(
        &context,
        &mut app,
        vec![Event::Paste("日本語".into()), Event::Text("!".into())],
        0.8,
    );
    assert_eq!(app.state.library.query.search, "日本語!");
    assert_eq!(app.document(), &document);
    assert!(
        app.clipboard.is_none(),
        "text clipboard did not copy montage selection"
    );
}

#[test]
fn modal_and_non_timeline_zone_do_not_consume_semantic_clipboard_as_montage() {
    for modal in [false, true] {
        let mut app = EditorApp::for_tests(AppConfig::default());
        let context = Context::default();
        let document = app.document().clone();
        app.state.select_clip(document.tracks()[2].clips()[0].id());
        app.state.activate_input_zone(if modal {
            EditorInputZone::Timeline
        } else {
            EditorInputZone::Preview
        });
        app.state.set_shortcuts_open(modal);
        frame(
            &context,
            &mut app,
            vec![Event::Copy, Event::Paste("other application text".into())],
            0.0,
        );
        assert_eq!(app.document(), &document);
        assert!(app.clipboard.is_none());
    }
}
