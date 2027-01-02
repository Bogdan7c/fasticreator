//! Работа впрок в настоящем окне: начать, уступить видеокарту, показать итог.
use super::super::{
    cache_stand::{calm, does, ends, until, working},
    editing_tests::Window,
    steadiness::tests::{reply, wanted},
    tracking_desk::tests::opened_off_disk,
};
use crate::{
    cache_making::{CacheTask, Stop, fake::FakeState},
    engine::format_trials::{Broken, Verdict},
    engine::steady_making::fake::SteadyProgress,
    model::steadiness::EdgeCover,
    state::{player::TransportAction, settings_window::SettingsPage},
    test_support::TempDir,
};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    films::{FilmFormat, FilmQuality, FilmStyle},
    steady::{EdgePart, Steadied},
};
use std::sync::{Arc, MutexGuard};

fn maker(window: &mut Window) -> MutexGuard<'_, FakeState> {
    window.app().fake_cache_maker.state()
}

fn lacking_edges(window: &mut Window) -> Vec<EdgePart> {
    window.app().engine_ports.objects().steady().lacking_edges()
}

/// Окно, где стабилизация уже ответила, но краёв ещё нет. Отдаёт просьбу о них.
fn lacking() -> (Window, crate::model::ids::ClipId, EdgePart) {
    let (mut window, clip) = opened_off_disk();
    let part = lacks_edges(&mut window);
    (window, clip, part)
}

/// Просит у выделенного клипа плавности, и на края для неё ответа ещё нет.
fn lacks_edges(window: &mut Window) -> EdgePart {
    window.click("Smooth");
    let fill = wanted(window)[0].fill.clone();
    let part = EdgePart::covering(&fill.expect("края просят сами")).remove(0);
    window.app().fake_steady.state().lacking = vec![part.clone()];
    let path = Arc::new(Steadied::shifted([0.0; 2], 1.2, None));
    reply(window, SteadyProgress::Ready(path));
    part
}

/// Ждёт покоя, а за ним и помощника, который взялся за края.
fn begun(window: &mut Window) -> CacheTask {
    calm(window);
    let is_about_edges = |task: &CacheTask| matches!(task, CacheTask::Edges { .. });
    working(window, "краёв", |task| {
        is_about_edges(task).then(|| task.clone())
    })
}

#[test]
fn edges_are_made_when_edits_calm_down_and_the_clip_says_so() {
    let (mut window, _, part) = lacking();
    assert!(
        maker(&mut window).started.is_empty(),
        "правка только что была"
    );
    window
        .harness
        .get_by_label("Zoomed in 20% to hide the edges");
    window.harness.get_by_label("Filling the edges… 0%");
    let task = CacheTask::edges(&part, FilmStyle::default());
    assert_eq!(begun(&mut window), task);
    does(&mut window, 0.43);
    until(&mut window, "доли", |window| {
        let told = window.harness.query_by_label("Filling the edges… 43%");
        told.is_some()
    });
    window.app().fake_steady.state().lacking.clear();
    ends(&mut window, Ok(()));
    until(&mut window, "края: о куске знают", |window| {
        lacking_edges(window).is_empty()
    });
    assert!(window.harness.query_by_label_contains("Filling").is_none());
    calm(&mut window);
    assert_eq!(maker(&mut window).started.len(), 1);
}

#[test]
fn playback_makes_the_work_wait() {
    let (mut window, ..) = lacking();
    begun(&mut window);
    assert!(!maker(&mut window).is_held);
    let play = TransportAction::TogglePlayback;
    window.app().apply_transport_action(play);
    until(&mut window, "паузы", |window| maker(window).is_held);
}

#[test]
fn an_export_takes_the_card_for_itself() {
    let (mut window, clip) = opened_off_disk();
    window.app().gets_ready_to_export();
    window.app().state.select_clip(clip);
    window.settle();
    lacks_edges(&mut window);
    begun(&mut window);
    assert_eq!(maker(&mut window).started.len(), 1);
    let folder = TempDir::new("edges-export");
    let output = folder.path().join("film.mp4");
    window.click("Export");
    window.app().export_ui.set_output(&output);
    window.app().export_ui.accept();
    window.click("Export video");
    window.app().waits_for_exports();
    until(&mut window, "места для экспорта", |window| {
        maker(window).dropped == 1
    });
    calm(&mut window);
    assert_eq!(
        maker(&mut window).started.len(),
        1,
        "пока идёт экспорт, края ждут"
    );
}

#[test]
fn a_part_that_failed_is_not_tried_again_and_an_unwanted_one_is_dropped() {
    let (mut window, ..) = lacking();
    begun(&mut window);
    ends(&mut window, Err(Stop::from("No space".to_owned())));
    // Виноват мог быть формат, поэтому его пробуют. Он исправен — значит, дело в самом куске.
    let trial = CacheTask::Trial {
        format: FilmFormat::Hevc,
    };
    ends(&mut window, Ok(()));
    assert_eq!(maker(&mut window).started[1..], [trial]);
    until(&mut window, "ответа о формате", |window| {
        !window.app().engine_ports.ahead().films.is_in_doubt()
    });
    window
        .harness
        .get_by_label("The edges cannot be filled, so the picture is zoomed in.");
    calm(&mut window);
    assert_eq!(maker(&mut window).started.len(), 2);

    let (mut window, clip, _) = lacking();
    begun(&mut window);
    let switch = window
        .harness
        .get_by_role_and_label(Role::CheckBox, "Fill edges");
    switch.click();
    window.settle();
    let document = window.harness.state().document();
    let wish = document.clip(clip).unwrap().steadiness().unwrap();
    assert_eq!(wish.edges(), EdgeCover::Zoom);
    assert!(wanted(&mut window)[0].fill.is_none());
    until(&mut window, "ответа без краёв", |window| {
        lacking_edges(window).is_empty()
    });
    until(
        &mut window,
        "конца ненужного дела",
        |window| maker(window).dropped == 1,
    );
}

/// Кончает идущее задание так, как если бы помощник не справился.
fn fail(window: &mut Window) {
    ends(window, Err(Stop::from("No such encoder".to_owned())));
}

#[test]
fn a_format_the_card_cannot_write_gives_way_to_the_next_one() {
    let (mut window, _, part) = lacking();
    begun(&mut window);
    // Не вышел кусок, а следом и проба формата: значит, дело в нём.
    fail(&mut window);
    window.harness.get_by_label("Filling the edges… 0%");
    fail(&mut window);
    until(&mut window, "ответа о формате", |window| {
        !window.app().engine_ports.ahead().films.is_in_doubt()
    });
    let next = FilmStyle {
        format: FilmFormat::Av1,
        ..FilmStyle::default()
    };
    assert_eq!(begun(&mut window), CacheTask::edges(&part, next));
}

fn open_page(window: &mut Window) {
    window.app().state.settings.page = SettingsPage::RenderCache;
    window.app().state.settings.open();
    window.settle();
}

#[test]
fn the_page_measures_formats_once_and_a_broken_one_cannot_be_chosen() {
    let mut window = Window::new();
    open_page(&mut window);
    for (number, format) in (1..).zip(FilmFormat::ALL) {
        until(&mut window, "пробы", |window| {
            maker(window).started.last() == Some(&CacheTask::Trial { format })
        });
        window
            .harness
            .get_by_label_contains(&format!(", {number} of 8…"));
        fail(&mut window);
    }
    until(&mut window, "конца проб", |window| {
        window.app().measuring().is_none()
    });
    assert_eq!(maker(&mut window).started.len(), 8, "по одному разу");
    // Помощник каждый раз погибал. О форматах это не говорит ничего, и негодными они не названы.
    let trials = window.app().format_trials.clone();
    for format in FilmFormat::ALL {
        assert_eq!(trials.of(format), None);
        assert_eq!(trials.broken(format), Some(Broken::SaysNothing));
    }
    window.harness.get_by_label("not measured yet");
    // А этот формат видеокарте не дался.
    trials.remember(FilmFormat::Av1, Verdict::Fails);
    window.settle();
    window.harness.get_by_label("measured on this computer");
    let row = Role::RadioButton;
    window.harness.get_by_role_and_label(row, "AV1").click();
    window.settle();
    let settings = window.app().workspace().settings().render_cache;
    assert_eq!(settings.video, None);
    window.click("Measure again");
    until(&mut window, "новых проб", |window| {
        maker(window).started.len() == 9
    });
    window.harness.get_by_label("measuring HEVC, 1 of 8…");
}

#[test]
fn frames_are_made_the_way_the_page_says() {
    let (mut window, _, part) = lacking();
    open_page(&mut window);
    window.click("High");
    let row = Role::RadioButton;
    // Таблица ниже видимой части страницы.
    let format = window.harness.get_by_role_and_label(row, "APV 422");
    format.scroll_to_me();
    window.settle();
    window.harness.get_by_role_and_label(row, "APV 422").click();
    window.settle();
    // Пробы ещё идут, а ждать их здесь незачем.
    window.app().stop_measuring();
    until(&mut window, "конца проб", |window| {
        !window.app().awaits_trials()
    });
    window.app().state.settings.close();
    let style = FilmStyle {
        format: FilmFormat::Apv,
        quality: FilmQuality::High,
    };
    assert_eq!(begun(&mut window), CacheTask::edges(&part, style));
}

#[test]
fn without_background_rendering_edges_wait_for_the_export() {
    let (mut window, ..) = lacking();
    open_page(&mut window);
    let switch = window
        .harness
        .get_by_role_and_label(Role::CheckBox, "Render in background");
    switch.click();
    window.settle();
    assert!(
        !window
            .app()
            .workspace()
            .settings()
            .render_cache
            .in_background
    );
    window.app().state.settings.close();
    // Пробы ещё идут, а ждать их здесь незачем.
    window.app().stop_measuring();
    until(&mut window, "конца проб", |window| {
        !window.app().awaits_trials()
    });
    let before = maker(&mut window).started.len();
    calm(&mut window);
    assert_eq!(maker(&mut window).started.len(), before);
    window
        .harness
        .get_by_label("Background rendering is off, so the edges are filled on export.");
}
