//! Сквозные проверки creative panels: настоящий egui click → app route → controller document.

use eframe::egui::Context;

use crate::config::AppConfig;
use crate::library::LibraryTab;
use crate::model::creative::{EffectKind, SubtitleOrigin, TextKind};
use crate::model::fixtures::{Fixture, FixtureId};
use crate::model::media::MediaKind;

use super::EditorApp;
use super::tests::{raw_input, run_frame, run_frame_output, run_headless_click, text_center};

#[test]
fn text_and_mock_subtitle_catalog_entries_create_distinct_document_data() {
    let mut app =
        EditorApp::for_tests_with_fixture(AppConfig::default(), Fixture::load(FixtureId::Demo));
    let context = Context::default();

    app.state.library.select_tab(LibraryTab::Text);
    let frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let title = text_center(&frame.shapes, "Manual title").expect("text catalog entry is drawn");
    run_headless_click(&context, &mut app, title);
    let title_clip = app
        .state
        .selection()
        .primary()
        .expect("new title is selected");
    assert!(matches!(
        app.document()
            .clip(title_clip)
            .unwrap()
            .text_presentation()
            .unwrap()
            .kind(),
        TextKind::Title
    ));

    app.state.library.select_tab(LibraryTab::Subtitles);
    let frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.2));
    let mock = text_center(&frame.shapes, "Auto captions (synthetic mock)")
        .expect("subtitle catalog exposes explicit mock result");
    let clips_before_caption = app.document().clip_count();
    run_headless_click(&context, &mut app, mock);
    assert_eq!(
        app.document().clip_count(),
        clips_before_caption,
        "click only queues the synthetic task; it cannot claim completion immediately"
    );
    // Mock emits four progress events and TaskFinished without blocking a UI frame.
    run_frame(&context, &mut app, Vec::new(), 0.25);
    let subtitle = app
        .state
        .selection()
        .primary()
        .expect("new subtitle is selected");
    assert_eq!(
        app.document()
            .clip(subtitle)
            .unwrap()
            .text_presentation()
            .unwrap()
            .kind(),
        TextKind::Subtitle {
            origin: SubtitleOrigin::AutoCaptionMock
        }
    );
}

#[test]
fn effect_catalog_click_reaches_the_saved_instance_not_a_fake_applied_notice() {
    let mut app =
        EditorApp::for_tests_with_fixture(AppConfig::default(), Fixture::load(FixtureId::Demo));
    let video = app
        .document()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .find(|clip| {
            matches!(clip.content(), crate::model::project::ClipContent::Media(_))
                && clip.stream() == MediaKind::Video
        })
        .expect("fixture has a visual clip")
        .id();
    app.state.select_clip(video);
    app.state.library.select_tab(LibraryTab::Effects);
    let context = Context::default();
    let frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let effect = text_center(&frame.shapes, "Test tint").expect("effect provider entry is drawn");
    run_headless_click(&context, &mut app, effect);

    assert_eq!(
        app.document().clip(video).unwrap().effects().instances()[0].kind(),
        &EffectKind::TestTint {
            strength_percent: 35
        }
    );
    assert_ne!(
        app.state.last_notice.as_deref(),
        Some("Applied successfully"),
        "renderer is absent, so UI must not claim a rendered result"
    );
}
