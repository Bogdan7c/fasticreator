//! Проверяем результат общей сборки кадра, а не только параметры UiBuilder.

use super::EditorApp;
use crate::config::AppConfig;
use crate::model::fixtures::{Fixture, FixtureId};
use crate::workspace::{PanelId, UiScale, Workspace, WorkspaceStore};
use egui::{Context, PanelState, Pos2, RawInput, Rect, Vec2};
use egui_kittest::Harness;

fn app(fixture: FixtureId, percent: u32) -> EditorApp {
    let mut app = EditorApp::for_tests_with_fixture(AppConfig::default(), Fixture::load(fixture));
    let directory = crate::test_support::TempDir::new("root-workspace");
    let path = directory.path().join("workspace.toml");
    std::fs::write(&path, format!("version = 1\nscale = \"{percent}\"\n")).unwrap();
    app.workspace = Workspace::load(WorkspaceStore::at(path), &app.config.layout);
    app
}

fn panel_bounds(context: &Context) -> Vec<Rect> {
    [PanelId::Library, PanelId::Inspector, PanelId::Timeline]
        .into_iter()
        .map(|panel| {
            PanelState::load(context, panel.panel_id())
                .unwrap()
                .outer_rect
        })
        .collect()
}

#[test]
fn shell_independent_compose_keeps_legacy_panel_bounds_and_zoom() {
    for fixture in [
        FixtureId::EmptyProject,
        FixtureId::Demo,
        FixtureId::MixedMedia,
    ] {
        for percent in [100, 125, 150] {
            for size in [Vec2::new(1360.0, 780.0), Vec2::new(1920.0, 1080.0)] {
                let context = Context::default();
                let mut legacy = app(fixture, percent);
                // Эталонный путь: compose_content напрямую в корневом Ui run_ui, без общей root-обёртки.
                for _ in 0..6 {
                    let mut output = context.run_ui(
                        RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                size / context.zoom_factor(),
                            )),
                            ..Default::default()
                        },
                        |ui| legacy.compose_content(ui),
                    );
                    output.textures_delta.clear();
                }
                let expected = panel_bounds(&context);
                let mut harness = Harness::builder()
                    .with_size(size)
                    .with_pixels_per_point(1.0)
                    .build_ui_state(|ui, app| app.compose(ui), app(fixture, percent));
                for _ in 0..6 {
                    harness.step();
                }
                assert_eq!(
                    panel_bounds(&harness.ctx),
                    expected,
                    "{fixture:?}, {percent}%, {size:?}"
                );
                assert_eq!(harness.ctx.zoom_factor(), context.zoom_factor());
                let mut labels = Vec::new();
                for clipped in &harness.output().shapes {
                    super::tests::collect_text(&clipped.shape, &mut labels);
                }
                // Название «Player» в самом узком окне уступает место кнопкам, а они есть всегда.
                assert!(labels.iter().any(|text| text == "Compare"));
                assert!(labels.iter().any(|text| text.contains("Fasticreator")));
                assert_eq!(harness.state().document(), legacy.document());
                assert_eq!(
                    harness.state().workspace.settings().scale,
                    match percent {
                        100 => UiScale::Percent100,
                        125 => UiScale::Percent125,
                        _ => UiScale::Percent150,
                    }
                );
            }
        }
    }
}

#[test]
fn shared_root_uses_full_viewport_bounds_and_clip_inside_margin_host() {
    let context = Context::default();
    let viewport = Rect::from_min_size(Pos2::new(20.0, 30.0), Vec2::new(1360.0, 780.0));
    let mut output = context.run_ui(
        RawInput {
            screen_rect: Some(viewport),
            ..Default::default()
        },
        |ui| {
            egui::Frame::NONE.outer_margin(8.0).show(ui, |ui| {
                assert_ne!(ui.max_rect(), viewport);
                super::root::show(ui.ctx(), |root| {
                    assert_eq!(root.max_rect(), viewport);
                    assert_eq!(root.clip_rect(), viewport);
                    assert_eq!(root.layer_id(), egui::LayerId::background());
                });
            });
        },
    );
    output.textures_delta.clear();
}
