//! Сквозная приёмка export: действие шапки → modal → app owner → media events → task state.

use eframe::egui::Context;

use crate::config::AppConfig;
use crate::export::{
    ExportAudio, ExportContainer, ExportFormat, ExportPhase, ExportQuality, ExportRequest,
};
use crate::model::time::{Time, TimeRange};
use crate::ui::export::ExportUiAction;
use crate::ui::top_bar::TopBarAction;

use super::tests::run_frame;
use super::*;

#[test]
fn export_modal_uses_a_snapshot_and_completes_only_after_media_events() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let context = Context::default();
    // Шапка только просит открыть export; app owner подставляет document defaults и capabilities.
    app.apply_top_bar_actions(vec![TopBarAction::OpenExport], &context);
    // Area-based modal measures on the first frame and paints its content on the next one.
    run_frame(&context, &mut app, Vec::new(), 0.0);
    let texts = run_frame(&context, &mut app, Vec::new(), 0.01);
    assert!(texts.iter().any(|text| text == "Export"), "texts={texts:?}");
    assert!(
        texts
            .iter()
            .any(|text| text.contains("Simulation only — no video file will be created.")),
        "texts={texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text.contains("Production export unavailable")),
        "texts={texts:?}"
    );

    let project_before_later_edit = app.document().clone();
    let settings = app.document().settings();
    let request = ExportRequest::new(
        "/tmp/fasticut-export-ui-never-writes.mp4".to_owned(),
        TimeRange::new(Time::ZERO, app.document().content_duration()).unwrap(),
        settings.frame_size(),
        settings.frame_rate(),
        ExportFormat::new(ExportContainer::Mp4, crate::export::ExportCodec::H264),
        ExportQuality::Standard,
        ExportAudio::Include,
    );
    // Та же app-action граница, которую возвращает modal после локальной проверки формы.
    app.apply_export_actions(vec![ExportUiAction::StartSimulation(request)]);
    assert_eq!(app.exports.jobs().len(), 1);
    assert_eq!(app.exports.jobs()[0].phase(), ExportPhase::Running);
    assert_eq!(
        app.exports.jobs()[0].snapshot().project(),
        &project_before_later_edit
    );

    // Обычная command-перемена документа не может изменить уже созданный export snapshot.
    let changed =
        settings.with_frame_size(crate::model::settings::FrameSize::new(1080, 1920).unwrap());
    app.apply_export_actions(vec![ExportUiAction::SetProjectSettings(changed)]);
    assert_ne!(app.document(), &project_before_later_edit);
    assert_eq!(
        app.exports.jobs()[0].snapshot().project(),
        &project_before_later_edit
    );

    // Мок присылает progress и terminal result во время обычного UI frame, без блокировки.
    run_frame(&context, &mut app, Vec::new(), 1.0);
    assert_eq!(app.exports.jobs()[0].phase(), ExportPhase::Succeeded);
    assert!(
        !std::path::Path::new("/tmp/fasticut-export-ui-never-writes.mp4").exists(),
        "simulation must not claim an encoded video file"
    );
}
