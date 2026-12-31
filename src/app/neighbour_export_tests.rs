//! Видео, которое заказала чужая программа, и видео по кнопке в окне — одна и та же работа одного и того же помощника.
use super::{editing_tests::Window, neighbour_tests::Neighbour};
use crate::{
    editor::DocumentOrigin,
    export::{ExportPhase, RunEvent},
    model::{
        project::{ClipSpec, Project, TrackKind},
        time::{Time, TimeRange},
    },
    test_support::{DirectEdits, TempDir},
};
use protocol::Right;
use serde_json::json;
use std::time::{Duration, Instant};

/// Дольше этого помощника не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Окно с надписью вместо монтажа, готовое писать видео.
fn window_with_a_title() -> Window {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
    // Надпись, а не файл: потерянный файл остановил бы экспорт раньше помощника.
    let title = ClipSpec::text("Гость", "Гость", range);
    project.add_clip(track, title).unwrap();
    let mut window = Window::new();
    window.app().replace_document(project, DocumentOrigin::New);
    window.settle();
    let app = window.app();
    app.gets_ready_to_export();
    window
}

fn wait_for_starts(window: &mut Window, count: usize) {
    let deadline = Instant::now() + PATIENCE;
    while window.app().fake_exports.script().started.len() < count {
        assert!(Instant::now() < deadline, "экспорт не начался");
        std::thread::sleep(Duration::from_millis(5));
        window.settle();
    }
}

#[test]
fn a_neighbours_export_is_the_one_the_window_would_make() {
    let mut window = window_with_a_title();
    let folder = TempDir::new("neighbour-export");
    let rights = [Right::ReadProject, Right::Export, Right::WriteFiles];
    let mut neighbour = Neighbour::comes(&mut window, &rights);
    let path = folder.path().join("neighbour.mp4");
    neighbour
        .acts("export.video", json!({ "path": path }))
        .unwrap();
    wait_for_starts(&mut window, 1);

    window.app().open_export();
    let own = folder.path().join("own.mp4");
    window.app().export_ui.set_output(&own);
    window.settle();
    window.click("Export video");
    window.app().fake_exports.send(RunEvent::Finished);
    wait_for_starts(&mut window, 2);
    {
        let script = window.app().fake_exports.script();
        let [ordered, pressed] = &script.started[..] else {
            panic!("ждали двух экспортов");
        };
        // Отличается только имя файла: монтаж, размер, кодек, качество, полки и способ писать недостающее — те же.
        assert_eq!(ordered.request().output, path);
        assert_eq!(pressed.request().output, own);
        let [ordered, pressed] =
            [ordered, pressed].map(|own_film| own_film.clone().ordered_from_the_window(&own));
        assert_eq!(ordered, pressed);
    }
    // Человек видит чужой экспорт в своём списке и узнаёт, чем он кончился.
    let queue = window.app().exports.queue();
    let phases: Vec<_> = queue.jobs().iter().map(|job| job.phase().clone()).collect();
    let running = ExportPhase::Running { progress: 0.0 };
    assert_eq!(phases, [ExportPhase::Succeeded, running]);
}
