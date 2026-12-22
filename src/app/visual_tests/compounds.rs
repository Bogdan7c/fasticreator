//! Составной клип снаружи и изнутри: плашка с кадрами, раздел инспектора, карточка, путь.

use super::{Evidence, evidence, harness_with, selected_video, settle};
use crate::app::EditorApp;
use crate::editor::EditorCommand;
use crate::model::fixtures::FixtureId;
use crate::model::project::ClipEdge;
use crate::model::time::Time;
use crate::ui::editor_request::EditorActionRequest;
use egui::Vec2;
use egui_kittest::Harness;

const DARK: &str = "version = 2\ntheme = \"dark\"\n";
const LIGHT: &str = "version = 2\ntheme = \"light\"\n";

pub(super) fn gallery(mode: Evidence) {
    let mut ui = compound_window(DARK);
    evidence(&mut ui, "compound-clip", mode);
    ui.state_mut().open_selected_compound();
    settle(&mut ui);
    evidence(&mut ui, "compound-inside", mode);

    let mut ui = compound_window(LIGHT);
    evidence(&mut ui, "light-compound-clip", mode);
}

/// Все клипы проекта в одном составном, обрезанном снаружи на последней четверти.
fn compound_window(settings: &str) -> Harness<'static, EditorApp> {
    let size = Vec2::new(1360.0, 780.0);
    let mut ui = harness_with(FixtureId::Demo, size, settings);
    selected_video(&mut ui);
    let context = ui.ctx.clone();
    let app = ui.state_mut();
    app.invoke_editor_action(EditorActionRequest::SelectAllClips, &context);
    app.compound_selection();
    let clip = app.state.selection().clips()[0];
    let end = app.document().clip(clip).unwrap().end().as_secs_f64();
    let trim = EditorCommand::TrimClip {
        clip,
        edge: ClipEdge::End,
        at: Time::try_from_secs_f64(end * 0.75).unwrap(),
    };
    app.controller.apply(trim).unwrap();
    settle(&mut ui);
    ui
}
