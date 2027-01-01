//! Окно свернули, едва рука что-нибудь заказала. Кадров у него нет, а работа доходит до конца; развернули — заказывать заново нечего.
//!
//! Рука здесь та же, что и в сравнении четырёх дорог, поэтому новая служба, у которой есть намерение, попадает и сюда.
use super::{
    intents, seconds,
    stand::{Stage, Way},
    start::Start,
};
use crate::{
    app::EditorApp, engine::cache_care::CacheKind, model::time::TimeRange,
    ui::{editor_request::RangeEdit, settings::SettingsAction},
};

/// Столько намерений точно ждут работы. Их стало меньше — значит, сворачивать окно негде, и проверка пустая.
const WAITING_AT_LEAST: usize = 15;

#[test]
fn every_work_comes_to_its_end_in_a_minimized_window() {
    let mut waiting = Vec::new();
    for intent in intents::all() {
        let start = (intent.start)();
        let mut stage = Stage::new(Way::Hand, &start);
        stage.window_of_hand().minimizes_to_wait();
        // Дождаться своего намерение обязано само, иначе падает здесь же. Отказ — тоже конец: его сверяет сравнение дорог.
        let _ = stage.perform(intent, &start);
        if stage.window_of_hand().times_minimized() > 0 {
            waiting.push(intent.name);
        }
    }
    println!("{waiting:#?}");
    assert!(waiting.len() >= WAITING_AT_LEAST, "{waiting:?}");
}

/// Работы, которые просит рука, а намерения у них ещё нет: они проходят той же дорогой.
#[test]
fn works_without_an_intent_end_there_too() {
    let asks: [(&str, fn(&mut EditorApp)); 2] = [
        ("уборка кеша", |app| {
            let clears = SettingsAction::ClearCache(CacheKind::CleanVoices);
            app.apply_setting(clears, &egui::Context::default());
        }),
        ("кадры отрезка", |app| {
            let range = TimeRange::new(seconds(1.0), seconds(2.0)).unwrap();
            app.state.select_range(range);
            app.edit_range(RangeEdit::Render);
        }),
    ];
    for (name, ask) in asks {
        let mut stage = Stage::new(Way::Hand, &Start::plain());
        let window = stage.window_of_hand();
        window.minimizes_to_wait();
        let before = window.app().controller.asked_times();
        ask(window.app());
        let asked = window.app().controller.asked_times();
        assert!(asked > before, "{name}: просьбы не было");
        window.wait_until(name, |window| {
            let works = &window.app().state.works;
            works.is_empty()
        });
    }
}
