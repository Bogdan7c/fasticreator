//! Финальная приёмка: последовательные действия пользователя в настоящем egui-кадре.
//! Подменяется только выбор файлов и медиаработа; сохранение пишет реальный JSON.

use crate::widgets::timeline_icons::TimelineIconKind;
use std::{path::PathBuf, time::Duration};

use egui::{Context, Event, FullOutput, Key, Modifiers, MouseWheelUnit, Pos2, TouchPhase, Vec2};

use super::tests::{
    HEADLESS_WINDOW, clip_chip_rects, collect_text, diamond_centers, headless_panel_sizes,
    key_press, pointer_events, raw_input, run_frame_output, text_center, text_centers,
    toolbar_button_center,
};
use super::{EditorApp, picker::FilePicker};
use crate::config::AppConfig;
use crate::editor::SaveState;
use crate::export::{ExportPhase, RunEvent};
use crate::project_file::{AtomicProjectWriter, load_document};
use crate::test_support::TempDir;

mod failures;

struct AcceptancePicker {
    project: PathBuf,
    source: PathBuf,
}

impl FilePicker for AcceptancePicker {
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        Some(self.project.clone())
    }
    fn pick_project_to_save(&self, _: &std::path::Path) -> Option<PathBuf> {
        Some(self.project.clone())
    }
    fn pick_video_to_save(&self, _: &std::path::Path) -> Option<std::path::PathBuf> {
        None
    }
    fn pick_subtitles_to_save(&self, _: &std::path::Path) -> Option<std::path::PathBuf> {
        None
    }
    fn pick_font_file(&self) -> Option<std::path::PathBuf> {
        None
    }
    fn pick_lut_file(&self) -> Option<std::path::PathBuf> {
        None
    }

    fn pick_media_files(&self) -> Vec<PathBuf> {
        vec![self.source.clone()]
    }
}

/// Один контекст и монотонные часы на весь сценарий: egui сохраняет focus/drag между кадрами.
pub(super) struct Interaction {
    context: Context,
    seconds: f64,
    /// Окно свёрнуто: кадры идут, а на экране их нет.
    pub(super) is_hidden: bool,
}

impl Interaction {
    pub(super) fn new() -> Self {
        Self {
            context: Context::default(),
            seconds: 0.0,
            is_hidden: false,
        }
    }

    pub(super) fn frame(&mut self, app: &mut EditorApp, events: Vec<Event>) -> FullOutput {
        self.seconds += 0.05;
        let mut input = raw_input(events, self.seconds);
        let window = input.viewports.entry(input.viewport_id).or_default();
        window.minimized = Some(self.is_hidden);
        run_frame_output(&self.context, app, input)
    }

    pub(super) fn settle(&mut self, app: &mut EditorApp) -> FullOutput {
        self.frame(app, Vec::new());
        self.frame(app, Vec::new())
    }

    pub(super) fn click(&mut self, app: &mut EditorApp, point: Pos2) {
        self.frame(app, pointer_events(point, true));
        self.frame(app, pointer_events(point, false));
    }

    pub(super) fn label(&mut self, app: &mut EditorApp, label: &str) {
        let output = self.settle(app);
        let point = text_center(&output.shapes, label)
            .unwrap_or_else(|| panic!("label absent: {label}; {:?}", labels(&output)));
        self.click(app, point);
    }

    fn menu(&mut self, app: &mut EditorApp, label: &str) {
        self.label(app, "File");
        self.label(app, label);
    }

    fn drag(&mut self, app: &mut EditorApp, from: Pos2, to: Pos2) {
        self.frame(app, pointer_events(from, true));
        for step in 1..=4 {
            self.frame(
                app,
                vec![Event::PointerMoved(from.lerp(to, step as f32 / 4.0))],
            );
        }
        self.frame(app, pointer_events(to, false));
    }

    fn chip(&mut self, app: &mut EditorApp) -> egui::Rect {
        let output = self.settle(app);
        clip_chip_rects(&output.shapes, app.config.theme.clip_video)
            .into_iter()
            .max_by(|a, b| a.width().total_cmp(&b.width()))
            .expect("video chip must be painted")
    }

    fn wait_saved(&mut self, app: &mut EditorApp) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.controller.save_state() == SaveState::Saving
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(1));
            self.frame(app, Vec::new());
        }
        assert_eq!(app.controller.save_state(), SaveState::Saved);
    }
}

pub(super) fn labels(output: &FullOutput) -> Vec<String> {
    let mut result = Vec::new();
    for clipped in &output.shapes {
        collect_text(&clipped.shape, &mut result);
    }
    result
}

#[test]
fn new_import_drop_edit_inspector_keyframes_save_open_history_preview_export() {
    let directory = TempDir::new("final-ui-route");
    let source = directory.file("acceptance-silent.mp4");
    // Файл существует для проверки offline при Open; mock не выдаётся за разбор этих байтов.
    std::fs::write(&source, b"synthetic source").unwrap();
    let project_path = directory.file("acceptance.fcreator");
    let mut app = EditorApp::for_tests(AppConfig::default());
    app.fake_files
        .answer(crate::session::works::fake::FileAnswer::Named);
    app.attach_save_flow(
        Box::new(AtomicProjectWriter::new()),
        Box::new(AcceptancePicker {
            project: project_path.clone(),
            source,
        }),
    );
    let mut input = Interaction::new();

    input.menu(&mut app, "New Project");
    assert_eq!(app.document().clip_count(), 0);
    assert_eq!(app.document().media_sources().len(), 0);
    let output = input.settle(&mut app);
    let import = text_centers(&output.shapes, "Import")
        .into_iter()
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .expect("import action is painted to the right of the sidebar");
    input.click(&mut app, import);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !app.asked_works.is_empty() {
        assert!(std::time::Instant::now() < deadline, "файл не прочитан");
        input.frame(&mut app, Vec::new());
    }
    assert_eq!(app.document().media_sources().len(), 1);
    let media = app.document().media_sources()[0].id();
    let output = input.settle(&mut app);
    assert!(
        text_center(&output.shapes, "acceptance-silent.mp4").is_some(),
        "imported source is visible"
    );
    let card = clip_chip_rects(&output.shapes, app.config.theme.media_bg)
        .first()
        .expect("source thumbnail is painted")
        .center();
    // Перенос на пустое поле создаёт дорожку через штатный receiver, без тестовой мутации.
    input.drag(&mut app, card, Pos2::new(320.0, 650.0));
    assert_eq!(app.document().clip_count(), 1);
    let clip = app.document().tracks()[0].clips()[0].id();
    assert_eq!(
        app.document().clip(clip).unwrap().media_source(),
        Some(media)
    );
    // Свободный перенос: магнит сам решал бы, где стоять единственному клипу.
    app.state.timeline.toggle_main_magnet();
    let chip = input.chip(&mut app);
    let before_move = app.document().clip(clip).unwrap().timeline();
    input.drag(
        &mut app,
        chip.center(),
        chip.center() + Vec2::new(60.0, 0.0),
    );
    assert_ne!(app.document().clip(clip).unwrap().timeline(), before_move);
    let chip = input.chip(&mut app);
    let before_trim = app.document().clip(clip).unwrap().duration();
    input.drag(
        &mut app,
        Pos2::new(chip.min.x + 2.0, chip.center().y),
        Pos2::new(chip.min.x + 35.0, chip.center().y),
    );
    assert!(app.document().clip(clip).unwrap().duration() < before_trim);

    let chip = input.chip(&mut app);
    input.click(&mut app, chip.center());
    let middle = app
        .document()
        .clip(clip)
        .unwrap()
        .timeline()
        .start()
        .checked_add(
            app.document()
                .clip(clip)
                .unwrap()
                .duration()
                .divided(crate::model::rational::Rational::whole(2))
                .unwrap(),
        )
        .unwrap();
    // Requested playhead принадлежит player; split всё равно выполняется клавиатурным UI-route.
    app.apply_transport_action(crate::state::player::TransportAction::Seek(middle));
    let mut split = key_press(Key::B);
    if let Event::Key { modifiers, .. } = &mut split[0] {
        *modifiers = Modifiers::CTRL;
    }
    input.frame(&mut app, split);
    assert_eq!(app.document().clip_count(), 2);
    let chip = input.chip(&mut app);
    input.click(&mut app, chip.center());
    let selected = app
        .state
        .selection()
        .primary()
        .expect("pointer selects a clip");
    let at = app.document().clip(selected).unwrap().timeline().start();
    app.apply_transport_action(crate::state::player::TransportAction::Seek(at));
    let output = input.settle(&mut app);
    let diamond = diamond_centers(&output.shapes, /* solid */ false)
        .into_iter()
        .find(|at| at.x > HEADLESS_WINDOW.x - headless_panel_sizes(&app.config).inspector)
        .expect("inspector diamond is visible");
    input.click(&mut app, diamond);
    assert!(
        app.document()
            .clip(selected)
            .unwrap()
            .keyframes()
            .is_animated()
    );

    input.menu(&mut app, "Save");
    input.wait_saved(&mut app);
    let saved = app.document().clone();
    assert_eq!(&load_document(&project_path).unwrap().document, &saved);
    input.menu(&mut app, "New Project");
    input.menu(&mut app, "Open Project…");
    app.wait_for_opening();
    assert_eq!(app.document(), &saved);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    let chip = input.chip(&mut app);
    input.click(&mut app, chip.center());
    assert!(app.state.selection().primary().is_some());
    let delete = toolbar_button_center(&input.context, TimelineIconKind::Delete);
    input.click(&mut app, delete);
    assert_eq!(app.document().clip_count(), 1);
    let undo = toolbar_button_center(&input.context, TimelineIconKind::Undo);
    assert!(app.controller.can_undo());
    assert!(!app.controller.gesture_active());
    input.settle(&mut app);
    input.click(&mut app, undo);
    assert_eq!(
        app.document().clip_count(),
        2,
        "undo at {undo:?}, time {}",
        input.seconds
    );
    assert_eq!(app.document(), &saved);
    let redo = toolbar_button_center(&input.context, TimelineIconKind::Redo);
    input.settle(&mut app);
    input.click(&mut app, redo);
    assert_eq!(app.document().clip_count(), 1);
    input.settle(&mut app);
    input.click(&mut app, undo);
    app.apply_transport_action(crate::state::player::TransportAction::Seek(at));
    for _ in 0..8 {
        input.frame(&mut app, Vec::new());
    }
    let frame = app.frames.current().expect("mock reaches presentation");
    assert_eq!(app.state.player.playhead(), at);
    assert!(frame.at() <= at);
    assert!(
        at.checked_sub(frame.at()).unwrap()
            < app.document().settings().frame_rate().frame_duration()
    );
    let texture = frame.texture().id;
    let output = input.settle(&mut app);
    assert!(input.context.tessellate(output.shapes, output.pixels_per_point).iter().any(|primitive| matches!(&primitive.primitive, egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == texture)), "preview must actually paint the delivered texture");
    app.gets_ready_to_export();
    let montage = app.document().clone();
    input.label(&mut app, "Export");
    app.export_ui.set_output(&directory.path().join("film.mp4"));
    input.label(&mut app, "Export video");
    app.waits_for_exports();
    assert_eq!(app.exports.queue().jobs()[0].snapshot().project(), &montage);
    app.fake_exports.send(RunEvent::Progress(0.5));
    app.fake_exports.send(RunEvent::Finished);
    app.waits_for_exports();
    let shown = labels(&input.settle(&mut app));
    assert_eq!(
        *app.exports.queue().jobs()[0].phase(),
        ExportPhase::Succeeded
    );
    assert!(shown.iter().any(|label| label == "Exported"), "{shown:?}");
}

#[test]
fn export_cancel_button_waits_for_executor_confirmation() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let home = TempDir::new("export-cancel");
    let mut input = Interaction::new();
    app.gets_ready_to_export();
    input.label(&mut app, "Export");
    app.export_ui.set_output(&home.path().join("film.mp4"));
    input.label(&mut app, "Export video");
    app.waits_for_exports();
    let document = app.document().clone();
    app.fake_exports.send(RunEvent::Progress(0.2));
    app.waits_for_exports();
    input.settle(&mut app);
    input.label(&mut app, "Cancel");
    input.settle(&mut app);
    assert_eq!(
        *app.exports.queue().jobs()[0].phase(),
        ExportPhase::Cancelling
    );
    app.fake_exports.send(RunEvent::Cancelled);
    app.waits_for_exports();
    let shown = labels(&input.settle(&mut app));
    assert_eq!(
        *app.exports.queue().jobs()[0].phase(),
        ExportPhase::Cancelled
    );
    assert_eq!(app.document(), &document);
    assert!(shown.iter().any(|label| label == "Cancelled"), "{shown:?}");
}
