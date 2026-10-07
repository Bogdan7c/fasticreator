//! Config/CLI boundary и прежний headless compose без оконного lifecycle.
use super::*;
use crate::{
    app::EditorApp,
    config::AppConfig,
    model::fixtures::{CliRequest, parse_args},
};

#[test]
fn native_selection_is_explicit_and_unknown_host_keeps_cause() {
    use super::settings::validate_host_override;
    validate_host_override(Some("native")).unwrap();
    validate_host_override(None).unwrap();
    assert!(
        validate_host_override(Some("legacy"))
            .unwrap_err()
            .to_string()
            .contains("legacy host removed")
    );
    assert!(
        validate_host_override(Some("bad-host"))
            .unwrap_err()
            .to_string()
            .contains("bad-host")
    );
}

#[test]
fn cli_and_config_reach_undecorated_window_without_mutating_request() {
    let args = [
        "--fixture",
        "empty",
        "--window",
        "1280x720",
        "--workspace",
        "/tmp/s19-workspace.toml",
    ]
    .map(String::from);
    let CliRequest::Run(request) = parse_args(&args).unwrap() else {
        panic!("run expected")
    };
    let original = request.clone();
    let config = AppConfig::default();
    let settings = WindowSettings::from_request(&config, &request).unwrap();
    let attributes = settings.attributes();
    assert!(!attributes.decorations);
    assert_eq!(attributes.title, config.copy.app_name);
    assert_eq!(settings.start_size, egui::vec2(1280.0, 720.0));
    assert_eq!(settings.minimum_size, config.layout.min_window_size);
    assert_eq!(request, original);
    assert_eq!(
        request.workspace_path.unwrap(),
        std::path::PathBuf::from("/tmp/s19-workspace.toml")
    );
    assert_eq!(
        parse_args(&["--list-fixtures".into()]).unwrap(),
        CliRequest::ShowFixtures
    );
}

#[test]
fn empty_and_demo_still_produce_renderable_ui_without_a_native_window() {
    for fixture in ["empty", "demo"] {
        let CliRequest::Run(request) = parse_args(&["--fixture".into(), fixture.into()]).unwrap()
        else {
            panic!("run expected")
        };
        let fixture = crate::model::fixtures::Fixture::load(request.fixture.unwrap());
        let mut editor = EditorApp::for_tests_with_fixture(AppConfig::default(), fixture);
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1360.0, 780.0),
                )),
                ..Default::default()
            },
            |ui| editor.compose(ui),
        );
        assert!(!output.textures_delta.set.is_empty());
        assert!(
            !context
                .tessellate(output.shapes, output.pixels_per_point)
                .is_empty()
        );
        output.textures_delta.clear();
    }
}
