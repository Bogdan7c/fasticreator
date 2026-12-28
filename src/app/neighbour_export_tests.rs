//! Видео, которое заказала чужая программа, и видео по кнопке в окне — одна и та же работа одного и того же помощника.
use super::{editing_tests::Window, neighbour_tests::Neighbour};
use crate::{
    editor::DocumentOrigin,
    engine::ports::exports::Finished,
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

/// Окно, которое отдало свою видеокарту клиентам и носит их экспорты в свою очередь.
fn window_with_a_card() -> Window {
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
    let gpu = media_engine::test_support::gpu();
    let prepared = app
        .workspace
        .settings()
        .render_cache
        .style(app.cache_desk.trials());
    app.lent_card.lend(&gpu, app.playback.shelves(), prepared);
    let host = app.controller.host().clone();
    app.engine_ports
        .carry_exports(&host, Finished::StaysListed)
        .unwrap();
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
    let mut window = window_with_a_card();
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
        // Отличаются имя файла и то, что чужое программа заменять не вправе: монтаж, размер, кодек, качество, полки и способ писать недостающее — те же.
        assert_eq!(ordered.request().output, path);
        assert_eq!(pressed.request().output, own);
        assert_eq!(ordered.clone().ordered_from_the_window(&own), *pressed);
    }
    // Человек видит чужой экспорт в своём списке и узнаёт, чем он кончился.
    let queue = window.app().exports.queue();
    let phases: Vec<_> = queue.jobs().iter().map(|job| job.phase().clone()).collect();
    let running = ExportPhase::Running { progress: 0.0 };
    assert_eq!(phases, [ExportPhase::Succeeded, running]);
}
