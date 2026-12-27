//! Трое за одним документом, и делают они что попало.
use super::{
    super::dice::{Dice, random_command, random_place, reopened, runs},
    *,
};
use crate::{
    editor::{Author, Direction, HistoryOutcome, Unprepared},
    model::knowledge::Knowledge,
};

/// Трое правят, отменяют, повторяют и тянут как попало. Документ всегда верен, а если ни одна отмена не задела чужого, то
/// отменённое всеми до конца возвращает начало.
#[test]
fn random_hands_never_break_the_document() {
    let authors = [Author::OWNER, ANN, BOB];
    let (mut clean, mut disputes, mut stale) = (0, 0, 0);
    for run in runs() {
        let mut dice = Dice::new(run + 90_000);
        let start = super::dice::rich_document();
        let mut editor = EditorController::new(start);
        let start = editor.confirmed_document().clone();
        let mut has_dispute = false;
        for step in 0..40 {
            let author = authors[dice.roll(3)];
            let told = format!("прогон {run}, шаг {step}, {author:?}");
            match dice.roll(10) {
                0 | 1 => {
                    let direction = [Direction::Back, Direction::Forward][dice.roll(2)];
                    let done = match direction {
                        Direction::Back => editor.undo_by(&by(author)),
                        Direction::Forward => editor.redo_by(&by(author)),
                    };
                    let is_disputed = matches!(done, Ok(HistoryOutcome::Disputed(_)));
                    has_dispute |= is_disputed;
                    disputes += usize::from(is_disputed);
                }
                2 => {
                    let place = random_place(&mut dice, editor.confirmed_document());
                    if editor.begin_gesture_by(author, place).is_ok() {
                        let seen = editor.confirmed_document();
                        let seen = seen.seen_from(place, &Knowledge::default()).unwrap();
                        if let Some(command) = random_command(&mut dice, &seen) {
                            let _ = editor.preview_by(author, command);
                        }
                    }
                }
                3 => {
                    if let Some(stamp) = editor.gesture_stamp(author) {
                        editor.commit_previewed(&by(author), stamp).unwrap();
                    }
                }
                4 => {
                    editor.cancel_gesture_by(author);
                }
                _ => {
                    let back = dice.roll(4);
                    let mut expected = editor.revision();
                    for older in editor.records().revisions().rev().take(back) {
                        expected = older;
                    }
                    let stand = editor.standpoint(author, expected).unwrap();
                    let place = random_place(&mut dice, stand.document());
                    let Ok(seen) = stand.document().seen_from(place, &Knowledge::default()) else {
                        continue;
                    };
                    let Some(command) = random_command(&mut dice, &seen) else {
                        continue;
                    };
                    let ready =
                        stand.prepare(place, &[], |batch| batch.run(command.clone()).map(|_| ()));
                    match ready {
                        Ok(ready) => {
                            editor.publish(ready, &by(author)).unwrap();
                        }
                        Err(Unprepared::Conflict(conflict)) => {
                            assert!(!conflict.contested.is_empty(), "{told}: спор без причины");
                            stale += 1;
                        }
                        Err(Unprepared::Refused(_)) => {}
                    }
                }
            }
            let document = editor.confirmed_document();
            assert_eq!(document.breaches(), [], "{told}");
            assert_eq!(reopened(document).as_ref(), Ok(document), "{told}");
        }
        for author in authors {
            editor.cancel_gesture_by(author);
        }
        // Отменяют по кругу, пока хоть кому-то есть что отменить.
        let mut has_more = true;
        while has_more && !has_dispute {
            has_more = false;
            for author in authors {
                match editor.undo_by(&by(author)).unwrap() {
                    HistoryOutcome::Restored(_) => has_more = true,
                    HistoryOutcome::Disputed(_) => has_dispute = true,
                    HistoryOutcome::NothingToDo => {}
                }
            }
        }
        if !has_dispute {
            clean += 1;
            // Имена «T2» и «T3» программа раздаёт сама, и достаться они могли другим дорожкам.
            let left = editor.confirmed_document().claims_since(&start);
            assert!(left.is_empty(), "прогон {run}: не вернулось {left:?}");
        }
    }
    assert!(
        clean > 0 && disputes + stale > 0,
        "{clean}, {disputes}, {stale}"
    );
}
