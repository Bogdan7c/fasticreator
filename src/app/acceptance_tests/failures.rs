//! Ошибки и поздние ответы проверяются после пользовательского ввода, до нарисованного результата.

use super::*;
use crate::widgets::icons::IconKind;

#[test]
fn corrupt_open_and_real_save_failure_keep_document_and_draw_errors() {
    let directory = TempDir::new("acceptance-errors");
    let path = directory.file("broken.fcreator");
    std::fs::write(&path, b"{ broken project").unwrap();
    let mut app = EditorApp::for_tests(AppConfig::default());
    app.attach_save_flow(
        Box::new(AtomicProjectWriter::new()),
        Box::new(AcceptancePicker {
            project: path.clone(),
            source: directory.file("source.mp4"),
        }),
    );
    let before = app.document().clone();
    let mut input = Interaction::new();
    input.menu(&mut app, "Open Project…");
    app.wait_for_opening();
    assert_eq!(app.document(), &before);
    assert!(
        labels(&input.settle(&mut app))
            .iter()
            .any(|text| text.contains("Could not open"))
    );
    // Настоящая запись в каталог вместо файла отказывает на atomic replace, а не в fake writer.
    let destination = directory.file("destination.fcreator");
    std::fs::create_dir(&destination).unwrap();
    app.attach_save_flow(
        Box::new(AtomicProjectWriter::new()),
        Box::new(AcceptancePicker {
            project: destination,
            source: path,
        }),
    );
    input.menu(&mut app, "Save");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while app.controller.save_state() == SaveState::Saving && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
        input.frame(&mut app, Vec::new());
    }
    assert_eq!(app.controller.save_state(), SaveState::SaveFailed);
    assert!(app.controller.saved_at().is_none());
    assert_eq!(app.document(), &before);
    let texts = labels(&input.settle(&mut app));
    assert!(
        texts.iter().any(|text| text.contains("Save failed")),
        "{texts:?}"
    );
}

#[test]
fn offline_source_open_draws_offline_preview_without_dropping_clips() {
    let directory = TempDir::new("acceptance-offline");
    let missing = directory.file("missing.mp4");
    let project = crate::test_support::project_with_asset_path(missing.to_str().unwrap());
    let path = directory.file("offline.fcreator");
    crate::project_file::save_document(&project, &path, &AtomicProjectWriter::new()).unwrap();
    let mut app = EditorApp::for_tests(AppConfig::default());
    app.attach_save_flow(
        Box::new(AtomicProjectWriter::new()),
        Box::new(AcceptancePicker {
            project: path,
            source: missing,
        }),
    );
    let mut input = Interaction::new();
    input.menu(&mut app, "Open Project…");
    app.wait_for_opening();
    for _ in 0..8 {
        input.frame(&mut app, Vec::new());
    }
    assert_eq!(app.document(), &project);
    let texts = labels(&input.settle(&mut app));
    assert!(
        texts.iter().any(|text| text.contains("Offline")),
        "{texts:?}"
    );
    // Движок получил пропажу как пустой слой и не пытается открыть файл.
    assert!(matches!(
        app.fake_playback().state().timeline.visual_tracks[0].clips[0].content,
        media_engine::timeline::VisualContent::Missing
    ));
    // Недоступен только клип: за его концом превью снова работает.
    app.apply_transport_action(crate::state::player::TransportAction::GoToEnd);
    let texts = labels(&input.settle(&mut app));
    assert!(
        !texts.iter().any(|text| text == "Media file is missing"),
        "{texts:?}"
    );
    // Возвращение к началу снова честно показывает пропажу.
    app.apply_transport_action(crate::state::player::TransportAction::GoToStart);
    let texts = labels(&input.settle(&mut app));
    assert!(texts.iter().any(|text| text == "Media file is missing"));
}

/// Середина значка Play, если он нарисован и виден целиком. Значок узнаётся по имени текстуры.
fn visible_play(context: &Context, output: &FullOutput) -> Option<Pos2> {
    let play = fasticreator_ui::glyphs::for_icon(IconKind::Play).texture_name();
    let textures = context.tex_manager();
    let textures = textures.read();
    output.shapes.iter().find_map(|clipped| {
        let egui::Shape::Mesh(mesh) = &clipped.shape else {
            return None;
        };
        let is_play = textures.meta(mesh.texture_id)?.name == play;
        let rect = mesh.calc_bounds();
        (is_play && clipped.clip_rect.contains_rect(rect)).then(|| rect.center())
    })
}

#[test]
fn narrow_high_scale_transport_scrolls_to_play_and_presents_playback() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let mut input = Interaction::new();
    // 1200×640 при 150% — 800×426,67 логических точек; UI проходит полный app frame.
    let size = Vec2::new(800.0, 640.0 / 1.5);
    let mut frame = |events| {
        input.seconds += 0.05;
        let mut raw = raw_input(events, input.seconds);
        raw.screen_rect = Some(egui::Rect::from_min_size(Pos2::ZERO, size));
        run_frame_output(&input.context, &mut app, raw)
    };
    frame(Vec::new());
    let mut output = frame(Vec::new());
    let pointer = text_centers(&output.shapes, "00:00:00:00")
        .into_iter()
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .expect("transport timecode is painted");
    let mut play = visible_play(&input.context, &output);
    for _ in 0..8 {
        if play.is_some() {
            break;
        }
        // Полоса находится над timeline: колесо с горизонтальной осью прокручивает transport.
        output = frame(vec![
            Event::PointerMoved(pointer),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: Vec2::new(-80.0, 0.0),
                phase: TouchPhase::Move,
                modifiers: Modifiers::default(),
            },
        ]);
        for _ in 0..4 {
            output = frame(Vec::new());
        }
        play = visible_play(&input.context, &output);
    }
    let play = play.expect("horizontal overflow must let the user reach Play");
    frame(pointer_events(play, true));
    frame(pointer_events(play, false));
    for _ in 0..8 {
        frame(Vec::new());
    }
    assert!(app.state.player.is_playing());
    assert!(app.state.player.playhead() > crate::model::time::Time::ZERO);
    assert!(
        app.frames.current().is_some(),
        "playback must reach presentation"
    );
}
