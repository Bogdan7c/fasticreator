//! Окно свернули, едва рука что-нибудь заказала. Кадров у него нет, а работа доходит до конца; развернули — заказывать заново нечего.
//!
//! Рука здесь та же, что и в сравнении четырёх дорог, поэтому новая служба, у которой есть намерение, попадает и сюда.
use super::{
    intents,
    stand::{Stage, Way},
};

/// Столько намерений точно ждут работы. Их стало меньше — значит, сворачивать окно негде, и проверка пустая.
const WAITING_AT_LEAST: usize = 15;

/// Эти намерения кончаются правкой, которую кладёт само окно по ответу не из ядра. Каждое названо в `docs/core/pump.md` среди того, что без кадра стоит. Список только убывает.
const EDITED_BY_THE_WINDOW: &[&str] = &[
    // Метка сохранённого шаблона ложится в проект по ответу полки.
    "шаблон",
];

#[test]
fn every_work_comes_to_its_end_in_a_minimized_window() {
    // Исключение без намерения — забытая строка: под тем же именем потом спряталась бы чужая правка.
    for name in EDITED_BY_THE_WINDOW {
        assert!(
            intents::all().any(|intent| intent.name == *name),
            "исключение без намерения: {name}"
        );
    }
    let mut waiting = Vec::new();
    for intent in intents::all() {
        // Виден только у упавшей проверки: по нему находят намерение.
        println!("намерение: {}", intent.name);
        let start = (intent.start)();
        let mut stage = Stage::new(Way::Hand, &start);
        stage.window_of_hand().minimizes_to_wait();
        if EDITED_BY_THE_WINDOW.contains(&intent.name) {
            stage.window_of_hand().expects_own_edit();
        }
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
