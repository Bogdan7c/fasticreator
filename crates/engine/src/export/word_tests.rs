//! Редактор жив, но слова о переезде не говорит: помощник ждёт не вечно и отказывает честно.
use super::{physics_tests::written_when, *};
use crate::{music_tests::opened, refusal::EngineRefusal};
use serde_json::json;
use std::{sync::mpsc::channel, time::Duration};

/// Столько канал держат открытым: помощник без своего срока дождался бы его конца и назвал бы это отменой.
const STILL_ALIVE: Duration = Duration::from_secs(60);

/// Ролик дописан, а ответа нет: в папке не остаётся ни его, ни черновика, и причина — молчание редактора, а не отмена.
#[test]
fn a_film_nobody_answers_about_is_refused_and_leaves_nothing() {
    let project = opened(json!([
        {"op": "clip.connect", "as": "box", "input": {"new": {
            "name": "box",
            "content": {"shape": {"kind": "rectangle", "values": {"width": 100, "height": 100}}},
            "timeline": {"start": "0s", "end": "2s"}}}}
    ]));
    let (say, heard) = channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(STILL_ALIVE);
        drop(say);
    });
    let word = EditorWord {
        heard,
        wait: Duration::from_millis(200),
    };
    let (outcome, left) = written_when(&project, &word);
    let silent = HelperFailure::Engine(EngineRefusal::EditorSilent);
    assert!(
        matches!(&outcome, Err(Stop::Failed(why)) if *why == silent),
        "{outcome:?}"
    );
    assert_eq!(left, [] as [&str; 0]);
}
