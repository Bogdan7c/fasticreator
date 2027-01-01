//! Полоса работ внизу окна: чего ждёт человек, сколько сделано и чем это остановить.
//!
//! Работы настоящие: службы стоят в своём ряду, а не подставлены в состояние окна.
use super::{Evidence, evidence_at_work, harness, settle};
use crate::{
    app::EditorApp,
    model::fixtures::FixtureId,
    session::works::fake::{ENDLESS, voice},
    state::works::WorkStage,
    test_support::TempDir,
    workspace::UiScale,
};
use egui::Vec2;
use egui_kittest::{Harness, kittest::Queryable as _};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(30);

fn wait_for(ui: &mut Harness<'_, EditorApp>, what: &str, is_so: impl Fn(&EditorApp) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_so(ui.state()) {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(2));
        settle(ui);
    }
}

/// Скачивание идёт, а файл, который проверяют, диск не отдаёт. Вторая работа стоит в списке, и он открыт.
pub(super) fn gallery(mode: Evidence) {
    let folder = TempDir::new("visual-works");
    let file = folder.file(&format!("{ENDLESS}.wav"));
    std::fs::create_dir_all(folder.path()).unwrap();
    std::fs::copy(voice(), &file).unwrap();
    let mut ui = harness(
        FixtureId::Demo,
        Vec2::new(1360.0, 780.0),
        UiScale::Percent100,
    );
    let app = ui.state_mut();
    let media = app.document().media_sources()[0].id();
    app.tracking_network.fetch(&app.controller);
    let models = app.fake_models.clone();
    models.wait_for("edgetam");
    models.bring("edgetam", 30_000_000);
    let appears_after = ui.state().config.layout.works.appears_after;
    wait_for(&mut ui, "доли", |app| {
        let first = app.state.works.first();
        let is_told = |stage: &WorkStage| matches!(stage, WorkStage::Underway { share: Some(share) } if *share > 0.0);
        first.is_some_and(|own| is_told(&own.stage) && own.age > appears_after)
    });
    settle(&mut ui);
    evidence_at_work(&mut ui, "awaited-work", mode);
    ui.state_mut().request_relink(media, &file);
    wait_for(&mut ui, "второй работы", |app| {
        let second = app.state.works.get(1);
        second.is_some_and(|own| {
            own.stage == WorkStage::Underway { share: None } && own.age > appears_after
        })
    });
    settle(&mut ui);
    ui.get_by_label("1 more running").click();
    ui.remove_cursor();
    settle(&mut ui);
    evidence_at_work(&mut ui, "awaited-works", mode);
}
