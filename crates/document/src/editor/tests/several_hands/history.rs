//! Записи и отмена, когда авторов двое: каждый отменяет своё, а чужого не трогает и не воскрешает.
use super::{
    super::pairs::{graphic_with_a_look, parent, text, turn},
    *,
};
use crate::{
    editor::{
        AutosaveBegin, AutosaveScope, Cause, CountBegin, Direction, HistoryOutcome, LastWrite,
        Operation, SaveState, Signature,
    },
    model::{
        ids::EffectId,
        keyframe::StyleParameter,
        knowledge::Knowledge,
        project::{Clip, Place, Reason, Rule},
    },
    project_file::{AtomicProjectWriter, InFile, load_document, raise_counter, save_document},
    test_support::TempDir,
};
use std::time::SystemTime;

/// Забытой версии не выдумывают: документ надо перечитать.
#[test]
fn a_forgotten_version_is_told_as_forgotten() {
    let limits = crate::editor::HistoryLimits {
        states: std::num::NonZeroUsize::new(4).unwrap(),
        ..Default::default()
    };
    let scene = scene();
    let mut editor = EditorController::with_history(scene.document.clone(), limits);
    let first = editor.revision();
    let opacity = unit_of_knob(scene.title, StyleParameter::Opacity);
    assert_eq!(
        editor.records().last_write(opacity),
        LastWrite::NotSince(first)
    );
    let turned = turn(scene.title, StyleParameter::Opacity, 10.0);
    editor.apply_by(&by(ANN), Place::MAIN, turned).unwrap();
    let written = editor.records().last_write(opacity);
    assert!(matches!(written, LastWrite::Known(write) if write.author == ANN));
    for at in 0..5 {
        let marker = EditorCommand::AddMarker {
            at: seconds(f64::from(at) + 0.5),
        };
        editor.apply_by(&by(BOB), Place::MAIN, marker).unwrap();
    }
    assert!(editor.standpoint(ANN, first).is_none());
    // Запись Анны вытеснена. «Не писали» было бы неправдой.
    let told = editor.records().last_write(opacity);
    assert!(
        matches!(told, LastWrite::NotSince(since) if since > first),
        "{told:?}"
    );
}

/// Записи помнят автора и операцию, и отмена с повтором — тоже записи.
#[test]
fn undo_and_redo_are_writes_too() {
    let mut table = table();
    let opacity = unit_of_knob(table.scene.title, StyleParameter::Opacity);
    let signed = |name: &str| Signature::named(ANN, Operation::new(name));
    let last = |table: &Table| match table.editor.records().last_write(opacity) {
        LastWrite::Known(write) => write,
        LastWrite::NotSince(_) => panic!("писали только что"),
    };
    let turned = turn(table.scene.title, StyleParameter::Opacity, 10.0);
    let edit = signed("edit");
    table.editor.apply_by(&edit, Place::MAIN, turned).unwrap();
    assert_eq!(last(&table).operation, edit.operation);
    let undo = signed("undo");
    table.editor.undo_by(&undo).unwrap();
    assert_eq!(last(&table).operation, undo.operation);
    assert_eq!(last(&table).revision, table.editor.revision());
    let redo = signed("redo");
    table.editor.redo_by(&redo).unwrap();
    assert_eq!(last(&table).operation, redo.operation);
    // Убрать объект — записать в каждую его часть.
    table.edit(BOB, delete(table.scene.title));
    assert_eq!(last(&table).author, BOB);

    // Те же записи подряд: чья версия, какой операцией выпущена и что в ней занято.
    let records = table.editor.records();
    let told = records.written().map(|(write, claims)| {
        let operation = write.operation.map(|name| name.as_str().to_owned());
        let is_opacity = claims.iter().any(|claim| claim.unit == opacity);
        (write.author, operation, is_opacity)
    });
    let ann = |name: &str| (ANN, Some(name.to_owned()), true);
    let expected = [ann("edit"), ann("undo"), ann("redo"), (BOB, None, false)];
    assert_eq!(told.collect::<Vec<_>>(), expected);
}

/// 3.1. Другой увёл значение и вернул его: выбор уже его, и отменять нечего.
#[test]
fn a_value_returned_by_another_is_still_his() {
    let mut table = table();
    let title = table.scene.title;
    let opacity = |value| turn(title, StyleParameter::Opacity, value);
    table.edit(ANN, opacity(50.0));
    table.edit(BOB, opacity(70.0));
    table.edit(BOB, opacity(50.0));
    let HistoryOutcome::Disputed(conflict) = table.undo(ANN) else {
        panic!("значение вернул Боб, и оно теперь его");
    };
    assert_eq!(conflict.contested[0].written.as_ref().unwrap().author, BOB);
    assert_eq!(table.opacity(), 50.0);
    // То же, когда вернул он его отменой: снимок совпал бы до указателя.
    table.undo(BOB);
    table.undo(BOB);
    assert!(matches!(table.undo(ANN), HistoryOutcome::Disputed(_)));
    assert_eq!(table.opacity(), 50.0);
}

/// 3.2. Отмена возвращает своё, а отменённое другим не воскрешает.
#[test]
fn undo_does_not_bring_back_what_another_undid() {
    let mut table = table();
    let (title, video) = (table.scene.title, table.scene.video);
    table.edit(ANN, turn(title, StyleParameter::Opacity, 50.0));
    table.edit(BOB, turn(video, StyleParameter::Rotation, 30.0));
    assert!(table.undo(ANN).is_restored());
    assert_eq!((table.opacity(), table.rotation_of_video()), (100.0, 30.0));
    assert!(table.undo(BOB).is_restored());
    assert_eq!((table.opacity(), table.rotation_of_video()), (100.0, 0.0));
    assert_eq!(*table.document(), table.scene.document);
}

/// 3.3. В созданное другой успел положить своё.
#[test]
fn creation_is_not_undone_together_with_anothers_work() {
    let mut table = table();
    let spec = ClipSpec::text("New", "New", range(9.0, 11.0));
    table.edit(ANN, EditorCommand::ConnectClip { spec });
    let clips = table
        .document()
        .tracks()
        .iter()
        .flat_map(|track| track.clips());
    let clip = clips.map(Clip::id).max().unwrap();
    table.edit(BOB, blurred(clip));
    assert!(matches!(table.undo(ANN), HistoryOutcome::Disputed(_)));
    let effects = |table: &Table| -> Vec<EffectId> {
        let clip = table.document().clip(clip).unwrap();
        clip.effects()
            .instances()
            .iter()
            .map(|it| it.id())
            .collect()
    };
    assert_eq!(effects(&table).len(), 1);
    // Боб убрал своё сам — и всё равно успел записать: спорят о записи, а не о значении.
    table.undo(BOB);
    assert!(effects(&table).is_empty());
    assert!(matches!(table.undo(ANN), HistoryOutcome::Disputed(_)));
}

/// 3.4. Повтор возвращает своё, а отменённое другим остаётся отменённым.
#[test]
fn redo_does_not_bring_back_what_another_undid() {
    let mut table = table();
    let (title, video) = (table.scene.title, table.scene.video);
    table.edit(ANN, turn(title, StyleParameter::Opacity, 50.0));
    table.edit(BOB, turn(video, StyleParameter::Rotation, 30.0));
    table.undo(ANN);
    table.undo(BOB);
    assert!(table.redo(ANN).is_restored());
    assert_eq!((table.opacity(), table.rotation_of_video()), (50.0, 0.0));
    assert!(table.redo(BOB).is_restored());
    assert_eq!((table.opacity(), table.rotation_of_video()), (50.0, 30.0));
}

/// Чужая правка моего повтора не стирает, а моя новая — стирает, как и всегда.
#[test]
fn only_own_edit_forgets_the_undone() {
    let mut table = table();
    let title = table.scene.title;
    table.edit(ANN, turn(title, StyleParameter::Opacity, 50.0));
    table.undo(ANN);
    table.edit(BOB, EditorCommand::AddMarker { at: seconds(1.0) });
    assert!(table.editor.can_step(ANN, Direction::Forward));
    assert!(!table.editor.can_step(BOB, Direction::Forward));
    table.edit(ANN, EditorCommand::AddMarker { at: seconds(2.0) });
    assert!(!table.editor.can_step(ANN, Direction::Forward));
}

/// 4. Родители по кругу и связь с пропавшим: порознь обе правки верны.
#[test]
fn undo_that_would_break_a_rule_is_disputed() {
    let mut table = table();
    let (title, other) = (table.scene.title, other_title(&table));
    table.edit(ANN, parent(title, other));
    table.undo(ANN);
    table.edit(BOB, parent(other, title));
    let HistoryOutcome::Disputed(conflict) = table.redo(ANN) else {
        panic!("повтор замкнул бы круг");
    };
    let cause = &conflict.contested[0].cause;
    assert_eq!(*cause, Cause::Together(Reason::Broken(Rule::TieCircle)));
}

/// Просьба дописать один счёт номеров, если он отстал от файла.
fn begin_count(editor: &mut EditorController) -> Option<CountBegin> {
    match editor.begin_autosave(AutosaveScope::Counter)? {
        AutosaveBegin::Counter(begin) => Some(begin),
        AutosaveBegin::Project(_) => panic!("просили один счёт"),
    }
}

/// 6. Проект сохранили, объект завели и отменили: содержимое в файле, а номер уже выдан.
#[test]
fn an_issued_number_reaches_the_file_without_a_word() {
    let mut table = table();
    let directory = TempDir::new("issued-numbers");
    let path = directory.file("film.fcreator");
    let writer = AtomicProjectWriter::new();
    assert!(!table.editor.has_unkept_numbers(), "файла ещё нет");
    let begin = table.editor.begin_save(SaveTarget::OwnFile).unwrap();
    let saved = save_document(&*begin.snapshot, &path, &writer).unwrap();
    assert!(table.editor.complete_save(begin.ticket, saved.written_at));
    assert!(!table.editor.has_unkept_numbers());
    assert!(begin_count(&mut table.editor).is_none(), "писать нечего");

    table.edit(ANN, EditorCommand::AddMarker { at: seconds(1.0) });
    let issued = table.document().markers().iter().map(|marker| marker.id());
    let issued = issued.max().unwrap();
    assert!(
        begin_count(&mut table.editor).is_none(),
        "счёт уйдёт вместе с маркером"
    );
    table.undo(ANN);
    assert!(table.editor.has_unkept_numbers());

    let begin = begin_count(&mut table.editor).unwrap();
    assert!(begin_count(&mut table.editor).is_none(), "уже пишут");
    // Человеку говорить не о чем: ни до записи, ни пока она идёт, ни когда она сорвалась.
    let is_quiet = |editor: &EditorController| {
        let time = editor.saved_at() == Some(saved.written_at);
        time && editor.save_state() == SaveState::Saved && !editor.save_in_progress()
    };
    assert!(is_quiet(&table.editor));
    assert!(table.editor.fail_save(begin.ticket));
    assert!(is_quiet(&table.editor));
    assert!(begin_count(&mut table.editor).is_none(), "снова не пробуют");

    table.edit(ANN, EditorCommand::AddMarker { at: seconds(1.0) });
    table.undo(ANN);
    let begin = begin_count(&mut table.editor).unwrap();
    let known = InFile {
        document: &begin.in_file,
        print: saved.print,
    };
    let raised = raise_counter(&path, (known, begin.reached), &writer);
    let written_at = raised.unwrap().written_at;
    assert!(table.editor.complete_save(begin.ticket, written_at));
    assert!(is_quiet(&table.editor), "время сохранения прежнее");
    assert!(!table.editor.has_unkept_numbers());
    let mut editor = EditorController::new(load_document(&path).unwrap().document);
    let marker = EditorCommand::AddMarker { at: seconds(1.0) };
    editor.apply(Place::MAIN, marker).unwrap();
    let markers = editor.confirmed_document().markers().iter();
    assert!(markers.map(|marker| marker.id()).all(|id| id != issued));
}

/// 6. Двое печатают в одном титре: буквы одного не уходят вместе с отменой другого.
#[test]
fn letters_of_two_are_two_entries() {
    let mut table = table();
    let title = table.scene.title;
    let write = |words: &str| text(title, TextEdit::Write(words.to_owned()));
    let states = table.editor.history_size().states;
    table.edit(ANN, write("A"));
    table.edit(ANN, write("AB"));
    assert_eq!(table.editor.history_size().states, states + 1, "один набор");
    table.edit(BOB, write("ABC"));
    table.edit(ANN, write("ABCD"));
    assert_eq!(table.editor.history_size().states, states + 3);
    // Последняя буква Анны — её, а «C» под ней уже чужая.
    assert!(table.undo(ANN).is_restored());
    let ClipContent::Text { text } = table.title().content() else {
        unreachable!()
    };
    assert_eq!(text, "ABC");
    assert!(matches!(table.undo(ANN), HistoryOutcome::Disputed(_)));
}

/// 6. Прежний проект ещё пишется, а открыли уже другой и тоже пишут. Ответ о прежнем нового не подтверждает.
#[test]
fn a_late_answer_about_another_project_confirms_nothing() {
    let mut table = table();
    let late = table.editor.begin_save(SaveTarget::OwnFile).unwrap().ticket;
    let next = scene().document;
    table.editor.replace_document(next, DocumentOrigin::New);
    let begin = table.editor.begin_save(SaveTarget::OwnFile).unwrap();
    assert!(!table.editor.complete_save(late, SystemTime::UNIX_EPOCH));
    assert!(!table.editor.fail_save(late));
    assert_eq!(table.editor.save_state(), SaveState::Saving);
    let is_own = table
        .editor
        .complete_save(begin.ticket, SystemTime::UNIX_EPOCH);
    assert!(is_own);
}

/// Чужая запись забыта, а своя правка в истории ещё есть: другой много раз отменял и повторял, и каждый раз выходила новая
/// версия. Задела ли запись чью-то отмену, выясняют прежде, чем её забыть, поэтому отмена спорит, а не затирает чужой выбор.
#[test]
fn undo_does_not_guess_about_forgotten_writes() {
    let limits = crate::editor::HistoryLimits {
        states: std::num::NonZeroUsize::new(4).unwrap(),
        ..Default::default()
    };
    let scene = scene();
    let editor = EditorController::with_history(scene.document.clone(), limits);
    let mut table = Table { scene, editor };
    let title = table.scene.title;
    let opacity = |value| turn(title, StyleParameter::Opacity, value);
    table.edit(ANN, opacity(50.0));
    table.edit(BOB, opacity(70.0));
    table.undo(BOB);
    table.edit(BOB, EditorCommand::AddMarker { at: seconds(1.0) });
    for _ in 0..3 {
        table.undo(BOB);
        table.redo(BOB);
    }
    let part = unit_of_knob(title, StyleParameter::Opacity);
    let known = table.editor.records().last_write(part);
    assert!(matches!(known, LastWrite::NotSince(_)), "{known:?}");
    let HistoryOutcome::Disputed(conflict) = table.undo(ANN) else {
        panic!("сюда писал другой, хоть версия и забыта");
    };
    let written = conflict.contested[0].written.as_ref().unwrap();
    assert_eq!(written.author, BOB);
    assert_eq!(table.opacity(), 50.0);
}

/// Анна повторила титр в виде графики, а потом Боб — в её основе. Видно в виде то же самое, но своего там больше нет: повтор
/// идёт от основы. Это тоже запись Боба, и отмена Анны о ней спорит, а не отвечает «отменено», ничего не поменяв.
#[test]
fn a_base_that_caught_up_with_a_look_is_a_write_in_it() {
    let scene = scene();
    let (document, [base, look]) = graphic_with_a_look(&scene);
    let editor = EditorController::new(document);
    let mut table = Table { scene, editor };
    let title = table.scene.title;
    for (author, place) in [(ANN, look), (BOB, base)] {
        let edit = CopiesEdit::Add(Box::default());
        let add = EditorCommand::EditCopies { clip: title, edit };
        table.editor.apply_by(&by(author), place, add).unwrap();
    }
    let HistoryOutcome::Disputed(conflict) = table.undo(ANN) else {
        panic!("повтор в виде теперь от Боба");
    };
    let contested = &conflict.contested[0];
    assert_eq!(
        (contested.proposed.place, contested.current.place),
        (look, look)
    );
    assert_eq!(contested.written.as_ref().unwrap().author, BOB);
    assert!(table.undo(BOB).is_restored());
    let is_repeated = |place| {
        let seen = table.document().seen_from(place, &Knowledge::default());
        seen.unwrap().clip(title).unwrap().copies().is_some()
    };
    assert_eq!([base, look].map(is_repeated), [false, true]);
}
