//! Трое за одним документом, и делают они что попало.
use super::{
    super::dice::{Dice, random_command, random_place, reopened, rich_document_for, runs},
    *,
};
use crate::{
    editor::{Author, Contested, Direction, HistoryLimits, HistoryOutcome, Unprepared, Write},
    model::{
        difference::DocumentObject,
        dispute::{Claim, Part},
        knobs,
        knowledge::Knowledge,
        media::MediaKind,
    },
};

/// Трое правят, отменяют, повторяют и тянут как попало. Документ всегда верен, а если ни одна отмена не задела чужого, то
/// отменённое всеми до конца возвращает начало.
#[test]
fn random_hands_never_break_the_document() {
    // Чисто расходится один прогон из десяти, поэтому их здесь больше, чем у остальных проверок.
    let [clean, disputes, stale] = play_together(runs().flat_map(|run| run * 4..run * 4 + 4));
    assert!(
        clean > 0 && disputes + stale > 0,
        "{clean}, {disputes}, {stale}"
    );
}

/// Прогон, в котором отмена, сведённая с чужой правкой, завела новую половину графики и не заняла её номеров: с этого мига не
/// выходила ни одна правка. Остальные — те, где отмены разошлись на одной середине: в последнем она у графики под ключами.
#[test]
fn an_undo_that_makes_something_new_keeps_its_numbers() {
    play_together([11_318, 161_511, 563_827, 40_252_150]);
}

/// Сколько прогонов разошлось чисто, сколько в них споров отмен и правок от прежней версии.
fn play_together(runs: impl IntoIterator<Item = u64>) -> [usize; 3] {
    let authors = [Author::OWNER, ANN, BOB];
    let (mut clean, mut disputes, mut stale) = (0, 0, 0);
    for run in runs {
        let mut dice = Dice::new(run + 90_000);
        let start = rich_document_for(&dice);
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
                        Ok((ready, ())) => {
                            let done = editor.publish(ready, &by(author));
                            done.unwrap_or_else(|_| {
                                panic!("{told}: готовое не выходит {command:?}")
                            });
                        }
                        Err(
                            Unprepared::Conflict(conflict) | Unprepared::Overtaken { conflict, .. },
                        ) => {
                            assert!(!conflict.contested.is_empty(), "{told}: спор без причины");
                            stale += 1;
                        }
                        Err(Unprepared::Refused(_)) => {}
                    }
                }
            }
            let document = editor.confirmed_document();
            assert!(
                !document.has_unconfirmed_numbers(),
                "{told}: номера не заняты"
            );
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
        // Двое клали звук в одну графику. Когда первый свой убрал, копии понадобилась новая половина под звук второго, и завела её
        // программа: убрать её некому. Она пуста, и о ней помнит `docs/backlog.md`.
        let has_spare_half = {
            let montages = editor.confirmed_document().sequences();
            let mut clips = montages.flat_map(|(_, montage)| montage.clips().collect::<Vec<_>>());
            clips.any(|clip| {
                let is_new = start
                    .sequences()
                    .all(|(sequence, _)| start.clip_in(sequence, clip.id()).is_none());
                is_new && clip.compound().is_some() && clip.stream() == MediaKind::Audio
            })
        };
        if !has_dispute && !has_spare_half {
            clean += 1;
            // Имена «T2» и «T3» программа раздаёт сама, и достаться они могли другим дорожкам.
            let left = editor.confirmed_document().claims_since(&start);
            // Один сдвинул середину графики или титра, другой повернул или сжал его, и первый своё отменил: место поправили под
            // поворот, которого потом не стало. Об этом тоже помнит `docs/backlog.md`.
            let is_recentered = |claim: &Claim| {
                let DocumentObject::Clip(clip) = claim.unit.object else {
                    return false;
                };
                let known = start.clip_in(claim.unit.place.sequence, clip);
                let is_held = known.is_some_and(|clip| {
                    clip.compound().is_some() || clip.text_presentation().is_some()
                });
                is_held && claim.unit.part == Part::Knob("", knobs::POSITION.id())
            };
            // Опора сама ничего не меняет: её называют только вместе с переменой, которая на ней стоит.
            let left = left.iter().filter(|claim| claim.hold.is_write());
            let left: Vec<_> = left.filter(|claim| !is_recentered(claim)).collect();
            assert!(left.is_empty(), "прогон {run}: не вернулось {left:?}");
        }
    }
    [clean, disputes, stale]
}

/// Один и тот же труд троих при короткой памяти и при длинной. Пока шаг есть у обоих, отвечают они одинаково: забытая
/// версия не делает отмену ни смелее, ни пугливее.
#[test]
fn forgetting_does_not_change_an_answer() {
    let authors = [Author::OWNER, ANN, BOB];
    let short = HistoryLimits {
        states: std::num::NonZeroUsize::new(5).unwrap(),
        ..HistoryLimits::default()
    };
    let (mut steps, mut late_disputes) = (0, 0);
    for run in runs() {
        let mut dice = Dice::new(run + 130_000);
        let start = rich_document_for(&dice);
        let mut editors = [short, HistoryLimits::default()]
            .map(|limits| EditorController::with_history(reopened(&start).unwrap(), limits));
        for step in 0..60 {
            let author = authors[dice.roll(3)];
            let told = format!("прогон {run}, шаг {step}, {author:?}");
            if dice.roll(3) == 0 {
                let direction = [Direction::Back, Direction::Forward][dice.roll(2)];
                if !editors[0].can_step(author, direction) {
                    continue;
                }
                let done = editors.each_mut().map(|editor| match direction {
                    Direction::Back => editor.undo_by(&by(author)).unwrap(),
                    Direction::Forward => editor.redo_by(&by(author)).unwrap(),
                });
                match done {
                    [HistoryOutcome::Restored(_), HistoryOutcome::Restored(_)] => steps += 1,
                    [
                        HistoryOutcome::Disputed(own),
                        HistoryOutcome::Disputed(other),
                    ] => {
                        let oldest = editors[0].records().since();
                        assert_eq!(own.contested.len(), other.contested.len(), "{told}");
                        for (own, other) in own.contested.iter().zip(&other.contested) {
                            let parts =
                                |one: &Contested| (one.proposed, one.current, one.cause.clone());
                            assert_eq!(parts(own), parts(other), "{told}");
                            // Имя автора короткая память вправе не знать, только если версия забыта.
                            let is_forgotten = |write: &Write| write.revision <= oldest;
                            let has_to_know = !other.written.as_ref().is_none_or(is_forgotten);
                            if has_to_know || own.written.is_some() {
                                assert_eq!(own.written, other.written, "{told}");
                            }
                        }
                        let causes = own.contested.iter().filter_map(|one| one.written.clone());
                        let is_late = causes.map(|write| write.revision).any(|it| it <= oldest);
                        late_disputes += usize::from(is_late);
                    }
                    other => panic!("{told}: {other:?}"),
                }
            } else {
                let place = random_place(&mut dice, editors[0].confirmed_document());
                let seen = editors[0].confirmed_document();
                let seen = seen.seen_from(place, &Knowledge::default()).unwrap();
                if let Some(command) = random_command(&mut dice, &seen) {
                    let done = editors
                        .each_mut()
                        .map(|editor| editor.apply_by(&by(author), place, command.clone()));
                    assert_eq!(done[0].is_ok(), done[1].is_ok(), "{told}");
                }
            }
            let [own, other] = editors.each_ref().map(EditorController::confirmed_document);
            assert!(own == other, "{told}");
        }
    }
    assert!(steps > 0 && late_disputes > 0, "{steps}, {late_disputes}");
}
