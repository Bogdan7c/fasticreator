//! Линия скорости на клипе и раздел скорости в инспекторе.

use super::{Evidence, evidence, harness_with, selected_video, settle};
use crate::app::EditorApp;
use crate::model::fixtures::FixtureId;
use crate::model::speed_curve::SpeedPreset;
use crate::state::player::TransportAction;
use crate::ui::editor_request::EditorActionRequest;
use egui::Vec2;
use egui_kittest::{Harness, kittest::Queryable as _};

pub(super) fn gallery(mode: Evidence) {
    let mut ui = ramped_window("version = 2\ntheme = \"dark\"\n");
    evidence(&mut ui, "speed-line", mode);
    let point = ui.get_by_label("Speed point 1").rect().center();
    for pressed in [true, false] {
        ui.event(egui::Event::PointerMoved(point));
        ui.event(egui::Event::PointerButton {
            pos: point,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        ui.step();
    }
    settle(&mut ui);
    evidence(&mut ui, "speed-point-menu", mode);

    let mut ui = ramped_window("version = 2\ntheme = \"light\"\n");
    evidence(&mut ui, "light-speed-line", mode);
}

/// Клип с замедлением на главном моменте; инспектор прокручен к разделу скорости.
fn ramped_window(settings: &str) -> Harness<'static, EditorApp> {
    let mut ui = harness_with(FixtureId::Demo, Vec2::new(1360.0, 780.0), settings);
    let clip = selected_video(&mut ui);
    let context = ui.ctx.clone();
    let app = ui.state_mut();
    let middle = app.document().clip(clip).unwrap();
    let middle =
        crate::model::time::Time::from_ticks((middle.start().ticks() + middle.end().ticks()) / 2);
    app.apply_transport_action(TransportAction::Seek(middle));
    app.invoke_editor_action(EditorActionRequest::ToggleSpeedLine, &context);
    settle(&mut ui);
    let tile = SpeedPreset::SlowMoment.label();
    ui.get_by_label(tile).scroll_to_me();
    settle(&mut ui);
    ui.get_by_label(tile).click();
    settle(&mut ui);
    ui
}
