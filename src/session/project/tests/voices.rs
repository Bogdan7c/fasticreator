//! Отметка «ещё не в проекте» рядом с записью голоса: убирают её только по доказательству.
use super::*;
use media_engine::recording::{is_unplaced, leave_restored};

/// Программа заканчивает и проект уже записала, а дубль встал мигом позже: в файле его нет, и отметка остаётся. Записали и его — уходит. Подменили файл, пока расставались, — остаётся тоже.
#[test]
fn a_mark_goes_only_when_the_file_really_has_the_take() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    let lands = |name: &str, at: f64| {
        let take = leave_restored(&desk.file(name), 1);
        // Дубль сперва меняет проект.
        desk.mark(at);
        desk.home.has_voices([take.clone()]);
        take
    };
    let ends = |reached| desk.home.is_done_with_voices(&desk.host, reached);
    let before = desk.home.reached(&desk.host);
    let first = lands("first", 1.0);
    ends(before);
    assert!(is_unplaced(&first), "в файл он не вошёл");
    desk.act(SAVE, json!({})).unwrap();
    ends(desk.home.reached(&desk.host));
    assert!(!is_unplaced(&first));
    let second = lands("second", 2.0);
    desk.act(SAVE, json!({})).unwrap();
    std::fs::write(&film, "not ours any more").unwrap();
    ends(desk.home.reached(&desk.host));
    assert!(is_unplaced(&second), "файла проекта больше нет");
}
