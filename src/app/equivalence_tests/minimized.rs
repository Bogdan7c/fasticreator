//! Окно свернули, едва рука что-нибудь заказала. Кадров у него нет, а работа доходит до конца; развернули — заказывать заново нечего.
//!
//! Рука здесь та же, что и в сравнении четырёх дорог, поэтому новая служба, у которой есть намерение, попадает и сюда.
use super::{
    intents,
    stand::{Stage, Way},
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
        let window = stage.window_of_hand();
        if window.times_minimized() > 0 {
            waiting.push(intent.name);
        }
        window.stays_open();
    }
    println!("{waiting:#?}");
    assert!(waiting.len() >= WAITING_AT_LEAST, "{waiting:?}");
}
