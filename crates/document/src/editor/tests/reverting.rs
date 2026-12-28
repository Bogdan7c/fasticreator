//! Владелец отменяет работу другого клиента: одну правку или всё с какой-то версии. Своё и чужое несвязанное цело.
use super::{
    dice::{Dice, random_command, random_place, reopened, runs},
    merging::{random_base, written},
    pairs::{scene, text, turn},
    *,
};
use crate::{
    editor::{Author, DocumentRevision, HistoryOutcome, Operation, Signature, Unwanted},
    model::{
        difference::DocumentObject, keyframe::StyleParameter, knowledge::Knowledge, project::Place,
    },
};
use std::collections::BTreeSet;

const ANN: Author = Author::new(1);
const BOB: Author = Author::new(2);
const OPACITY: StyleParameter = StyleParameter::Opacity;
const TURN: StyleParameter = StyleParameter::Rotation;

fn named(author: Author, name: &str) -> Signature {
    Signature::named(author, Operation::new(name)).labelled(name)
}

struct Table {
    editor: EditorController,
}

impl Table {
    /// Правка и версия, которой она вышла.
    fn edit(&mut self, signature: &Signature, command: EditorCommand) -> DocumentRevision {
        let done = self.editor.apply_by(signature, Place::MAIN, command);
        done.unwrap().revision()
    }

    /// Владелец отменяет чужое. `Err` — части, за которые что-то держится.
    fn revert(&mut self, whose: Author, what: Unwanted) -> Result<(), Vec<DocumentObject>> {
        let work = self.editor.work_of(whose, what, Author::OWNER).unwrap();
        let reverted = work.prepare().map_err(|conflict| {
            let contested = conflict.contested.iter();
            contested.map(|one| one.proposed.object).collect::<Vec<_>>()
        })?;
        let by = named(Author::OWNER, "revert");
        self.editor.release_revert(reverted, &by).unwrap();
        Ok(())
    }

    fn style(&self, clip: ClipId) -> (f64, f64) {
        let style = self.editor.confirmed_document().clip(clip).unwrap().style();
        (f64::from(style.opacity), f64::from(style.rotation))
    }
}

#[test]
fn one_edit_or_all_of_them_go_and_the_rest_stays() {
    let it = scene();
    let mut table = Table {
        editor: EditorController::new(it.document.clone()),
    };
    let first = table.edit(&named(ANN, "first"), turn(it.title, OPACITY, 70.0));
    let second = table.edit(&named(ANN, "second"), turn(it.title, TURN, 15.0));
    table.edit(&named(BOB, "bobs"), turn(it.other_title, OPACITY, 30.0));
    table.edit(&Signature::OWNER, turn(it.video, OPACITY, 50.0));
    table.edit(&named(ANN, "third"), turn(it.other_title, TURN, 25.0));
    let one = Unwanted::Edit(first);
    table.revert(ANN, one).unwrap();
    assert_eq!(table.style(it.title), (100.0, 15.0));
    // Второй раз отменять нечего.
    assert!(table.editor.work_of(ANN, one, Author::OWNER).is_none());
    let before = table.editor.confirmed_document().clone();
    table.revert(ANN, Unwanted::From(second)).unwrap();
    assert_eq!(table.style(it.title), (100.0, 0.0));
    assert_eq!(table.style(it.other_title), (30.0, 0.0));
    assert_eq!(table.style(it.video), (50.0, 0.0));
    // Одна запись владельца: его отмена возвращает всё разом, а у автора этих правок больше нет.
    assert!(!table.editor.can_step(ANN, crate::editor::Direction::Back));
    assert!(table.editor.undo().unwrap().is_restored());
    assert_eq!(*table.editor.confirmed_document(), before);
    let told: Vec<_> = table.editor.past().filter(|one| one.is_standing).collect();
    let told = told
        .iter()
        .map(|one| one.signature.author)
        .collect::<Vec<_>>();
    assert_eq!(told, [BOB, Author::OWNER, Author::OWNER]);
}

/// За чужую правку держится чужая ручная: отмены нет ни для чего, и названо, что мешает.
#[test]
fn what_others_built_on_top_is_not_torn_down() {
    let it = scene();
    let mut table = Table {
        editor: EditorController::new(it.document.clone()),
    };
    let words = table.edit(
        &named(ANN, "words"),
        text(it.title, TextEdit::Write("Ann".to_owned())),
    );
    table.edit(&named(ANN, "look"), turn(it.video, OPACITY, 70.0));
    // Человек тут же поправил непрозрачность, а потом вернул: его выбор всё равно его.
    table.edit(&Signature::OWNER, turn(it.video, OPACITY, 10.0));
    table.edit(&Signature::OWNER, turn(it.video, OPACITY, 70.0));
    let before = table.editor.confirmed_document().clone();
    let refused = table.revert(ANN, Unwanted::From(words)).unwrap_err();
    assert_eq!(refused, [DocumentObject::Clip(it.video)]);
    assert_eq!(*table.editor.confirmed_document(), before);
    table.revert(ANN, Unwanted::Edit(words)).unwrap();
    // Более поздняя правка того же автора в ту же часть держит прежнюю.
    let one = table.edit(&named(ANN, "one"), turn(it.title, OPACITY, 20.0));
    let two = table.edit(&named(ANN, "two"), turn(it.title, OPACITY, 30.0));
    let refused = table.revert(ANN, Unwanted::Edit(one));
    assert_eq!(refused, Err(vec![DocumentObject::Clip(it.title)]));
    table.revert(ANN, Unwanted::Edit(two)).unwrap();
    assert_eq!(table.style(it.title).0, 20.0);
}

/// Пока отмену готовили, вышла другая версия или автор отменил сам: ложиться ей некуда.
#[test]
fn a_late_revert_is_prepared_again() {
    let it = scene();
    let mut editor = EditorController::new(it.document.clone());
    let edit = turn(it.title, OPACITY, 70.0);
    let first = editor.apply_by(&named(ANN, "first"), Place::MAIN, edit);
    let what = Unwanted::Edit(first.unwrap().revision());
    let work = editor.work_of(ANN, what, Author::OWNER).unwrap();
    let late = work.prepare().unwrap();
    assert!(matches!(
        editor.undo_by(&Signature::of(ANN)).unwrap(),
        HistoryOutcome::Restored(_)
    ));
    let before = editor.confirmed_document().clone();
    assert!(editor.release_revert(late, &Signature::OWNER).is_err());
    assert_eq!(*editor.confirmed_document(), before);
    assert!(editor.work_of(ANN, what, Author::OWNER).is_none());
}

/// Случайная работа троих вперемежку. Отменили одного — остальное, что можно назвать, на месте, документ верен, а отмена
/// отмены возвращает его в точности.
#[test]
fn random_work_of_one_goes_without_the_others() {
    let nothing = Knowledge::default();
    let (mut reverted, mut refused) = (0, 0);
    for run in runs() {
        let mut dice = Dice::new(run + 600_000);
        let document = random_base(&mut dice);
        for step in 0..15 {
            let mut editor = EditorController::new(document.clone());
            let start = editor.revision();
            let mut told = format!("прогон {run}, шаг {step}\n");
            for number in 0..2 + dice.roll(7) {
                let author = [Author::OWNER, ANN, BOB][dice.roll(3)];
                let place = random_place(&mut dice, editor.confirmed_document());
                let seen = editor.confirmed_document().seen_from(place, &nothing);
                let Some(command) = random_command(&mut dice, &seen.unwrap()) else {
                    continue;
                };
                told.push_str(&format!("{author:?} {place:?} {command:?}\n"));
                let by = named(author, &number.to_string());
                let _ = editor.apply_by(&by, place, command);
            }
            let Some(work) = editor.work_of(ANN, Unwanted::From(start), Author::OWNER) else {
                continue;
            };
            let before = editor.confirmed_document().clone();
            let Ok(prepared) = work.prepare() else {
                refused += 1;
                continue;
            };
            reverted += 1;
            editor.release_revert(prepared, &Signature::OWNER).unwrap();
            let after = editor.confirmed_document().clone();
            assert_eq!(after.breaches_since(&before), [], "{told}");
            assert_eq!(reopened(&after).as_ref(), Ok(&after), "{told}");
            // Ряд уходит и возвращается одним шагом, сколько бы раз по нему ни ходили.
            for _ in 0..2 {
                assert!(editor.undo().unwrap().is_restored(), "{told}");
                let back = written(&before.claims_since(editor.confirmed_document()));
                assert_eq!(back, BTreeSet::new(), "{told}");
                assert!(editor.redo().unwrap().is_restored(), "{told}");
                let again = written(&after.claims_since(editor.confirmed_document()));
                assert_eq!(again, BTreeSet::new(), "{told}");
            }
        }
    }
    assert!(reverted > 30 && refused > 3, "{reverted} и {refused}");
}

/// Документ любой правки из истории можно взять обратно и там, где версий не хранят: с него начинают ветку.
#[test]
fn the_past_can_be_taken_from_history() {
    let it = scene();
    let mut table = Table {
        editor: EditorController::new(it.document.clone()),
    };
    let first = table.edit(&Signature::OWNER, turn(it.title, OPACITY, 70.0));
    let then = table.editor.confirmed_document().clone();
    let second = table.edit(&Signature::OWNER, turn(it.title, OPACITY, 20.0));
    assert!(!table.editor.is_shared(), "версий сейчас не хранят");
    assert_eq!(table.editor.document_at(first), Some(then));
    let now = table.editor.confirmed_document().clone();
    assert_eq!(table.editor.document_at(second), Some(now));
    // Версии, которой не было, не выдумывают.
    let never = DocumentRevision::numbered(second.value() + 1);
    assert_eq!(table.editor.document_at(never), None);
}
