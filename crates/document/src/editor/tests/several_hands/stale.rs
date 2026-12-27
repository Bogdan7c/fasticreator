//! Команды от прежних версий. Последовательности — из рецензии контракта сессии: на каждой из них наивная проверка портила
//! документ или чужую работу.
use super::{
    super::{
        dice::reopened,
        pairs::{key, parent, text, turn},
    },
    *,
};
use crate::{
    editor::{Batch, Cause, Direction, Outdated, Standpoint, Unprepared},
    model::{
        clip_style::StyleEdit,
        difference::DocumentObject,
        keyframe::{KeyframeParameter, StyleParameter},
        lead::{KnobAddress, Lead},
        outside::OutsideValue,
        project::{Clip, LinkPolicy, OutsideEdit, Place, Reason},
        settings::SettingsEdit,
        sound_mix::{Balance, Volume},
        text::{TextInk, TextParameter},
    },
};
use std::cell::{Cell, RefCell};

/// 1.1. Оба видели место свободным, и обе команды прошли бы сами по себе.
#[test]
fn two_clips_do_not_land_on_one_spot() {
    let mut table = table();
    let main = table
        .document()
        .track_of_clip(table.scene.video)
        .unwrap()
        .id();
    let clips = table.document().track(main).unwrap().clips();
    let [one, other] = [clips[0].id(), clips[1].id()];
    let seen = table.editor.revision();
    let to = |clip, start| EditorCommand::MoveClip {
        clip,
        to_track: main,
        start: seconds(start),
    };
    table.send(ANN, seen, to(one, 10.0)).unwrap();
    let conflict = table.conflict(BOB, seen, to(other, 11.0));
    let cause = &conflict.contested[0].cause;
    assert!(matches!(cause, Cause::Refused), "{cause:?}");
    // На слоях наложение законно, но и там второй клип лёг бы на чужой вслепую.
    let layer = table
        .document()
        .track_of_clip(table.scene.title)
        .unwrap()
        .id();
    let seen = table.editor.revision();
    let titles = [table.scene.title, other_title(&table)];
    let row = |clip, start| EditorCommand::MoveClip {
        clip,
        to_track: layer,
        start: seconds(start),
    };
    table.send(ANN, seen, row(titles[0], 5.0)).unwrap();
    let conflict = table.conflict(BOB, seen, row(titles[1], 6.0));
    let cause = &conflict.contested[0].cause;
    assert_eq!(*cause, Cause::Together(Reason::SameSpot));
}

/// 1.2. Маркеры в двадцати миллисекундах и частота, при которой они в одном кадре: проект обязан открываться.
#[test]
fn a_lower_rate_and_a_close_marker_still_open() {
    let mut table = table();
    let rate = |fps| {
        let rate = FrameRate::new(fps, 1).unwrap();
        EditorCommand::EditProjectSettings {
            edits: vec![SettingsEdit::FrameRate(rate)],
        }
    };
    table.edit(ANN, rate(50));
    table.edit(ANN, EditorCommand::AddMarker { at: Time::ZERO });
    let seen = table.editor.revision();
    let close = EditorCommand::AddMarker { at: seconds(0.02) };
    table.send(ANN, seen, close).unwrap();
    table.send(BOB, seen, rate(25)).unwrap();
    assert_eq!(reopened(table.document()).as_ref(), Ok(table.document()));
}

/// 1.3. Красным красили слово, которого уже нет.
#[test]
fn a_color_does_not_land_on_other_letters() {
    let mut table = table();
    let title = table.scene.title;
    table.edit(ANN, text(title, TextEdit::Write("CAT DOG".to_owned())));
    let seen = table.editor.revision();
    let letters = |words: &str| text(title, TextEdit::Write(words.to_owned()));
    table.send(BOB, seen, letters("SUN DOG")).unwrap();
    let paint = TextEdit::PartColor {
        range: 0..3,
        color: RED,
    };
    let conflict = table.conflict(ANN, seen, text(title, paint));
    let contested = &conflict.contested[0];
    assert_eq!(contested.cause, Cause::Written);
    assert_eq!(contested.proposed.object, DocumentObject::Clip(title));
    assert_eq!(contested.written.as_ref().unwrap().author, BOB);
    // Все три ответа о споре читаются из снимков.
    let words = |document: &Project| match document.clip(title).unwrap().content() {
        ClipContent::Text { text } => text.clone(),
        _ => unreachable!(),
    };
    assert_eq!(words(&conflict.base), "CAT DOG");
    assert_eq!(words(&conflict.current), "SUN DOG");
    assert_eq!(words(&conflict.proposed), "CAT DOG");
    // Перечитали — и та же правка ложится на новое слово.
    let paint = TextEdit::PartColor {
        range: 0..3,
        color: RED,
    };
    let now = table.editor.revision();
    table.send(ANN, now, text(title, paint)).unwrap();
}

/// 1.4. «Выключаю этот, раз остаётся тот»: оба выключили бы всё. Основание решения называет сам клиент.
#[test]
fn a_named_ground_of_a_decision_is_watched() {
    let mut table = table();
    let [one, other] = [table.scene.title, table.scene.video];
    let off = |clip| EditorCommand::SetClipsEnabled {
        clips: vec![clip],
        enabled: false,
        links: LinkPolicy::IgnoreLinks,
    };
    let seen = table.editor.revision();
    let stays = |clip| unit(DocumentObject::Clip(clip), "enabled");
    table
        .send_reading(ANN, seen, &[stays(other)], vec![off(one)])
        .unwrap();
    let refused = table.send_reading(BOB, seen, &[stays(one)], vec![off(other)]);
    let Err(Unprepared::Conflict(conflict)) = refused else {
        panic!("другой уже выключил то, на что смотрели");
    };
    assert_eq!(conflict.contested[0].cause, Cause::Read);
    assert_eq!(conflict.contested[0].current, stays(one));
    // Без названного основания обе правки независимы: угадать его документ не может.
    table.send(BOB, seen, off(other)).unwrap();
}

/// 1.5. Удаляют то, что тем временем подписали.
#[test]
fn a_marker_renamed_by_another_is_not_deleted() {
    let mut table = table();
    let marker = table.scene.markers[0];
    let seen = table.editor.revision();
    let rename = EditorCommand::RenameMarker {
        marker,
        name: "Chorus".to_owned(),
    };
    table.send(BOB, seen, rename).unwrap();
    let conflict = table.conflict(ANN, seen, EditorCommand::DeleteMarker { marker });
    let contested = &conflict.contested[0];
    assert_eq!(contested.proposed.object, DocumentObject::Marker(marker));
    assert_eq!(
        contested.current,
        unit(DocumentObject::Marker(marker), "name")
    );
}

/// 2. Всё это независимо, и отказа здесь быть не должно.
#[test]
fn independent_edits_from_one_version_are_all_taken() {
    let mut table = table();
    let (title, track) = (table.scene.title, table.scene.audio_track);
    let state = |state| EditorCommand::SetTrackState { track, state };
    let seen = table.editor.revision();
    let title_at = |start| EditorCommand::ConnectClip {
        spec: ClipSpec::text("New", "New", range(start, start + 1.0)),
    };
    let edits = [
        state(TrackState::Volume(Volume::from_db(-6.0))),
        state(TrackState::Balance(Balance::from_percent(40.0))),
        key(title, StyleParameter::Rotation, 0.5, 10.0),
        key(title, StyleParameter::Rotation, 1.0, 90.0),
        text(title, TextEdit::Values(vec![(TextParameter::Size, 90.0)])),
        text(
            title,
            TextEdit::Ink {
                ink: TextInk::Fill,
                color: RED,
            },
        ),
        title_at(0.5),
        title_at(0.75),
    ];
    for (turn, edit) in edits.into_iter().enumerate() {
        let author = if turn % 2 == 0 { ANN } else { BOB };
        table.send(author, seen, edit).unwrap();
    }
    let names: std::collections::BTreeSet<_> = table
        .document()
        .tracks()
        .iter()
        .map(|track| track.name())
        .collect();
    assert_eq!(names.len(), table.document().tracks().len(), "{names:?}");
}

/// Титр, который крутится случайной формулой: её зерно зависит от его номера.
fn random_title(batch: &mut Batch) -> Result<(), CommandError> {
    let spec = ClipSpec::text("New", "New", range(9.0, 10.0));
    batch.run(EditorCommand::ConnectClip { spec })?;
    let tracks = batch.document()?.tracks().iter();
    let clips = tracks.flat_map(|track| track.clips()).map(Clip::id);
    let clip = clips.max().unwrap();
    let knob = KeyframeParameter::from(StyleParameter::Rotation);
    let formula = batch.document()?.usual_formula(KnobAddress { clip, knob });
    let formula = formula.unwrap();
    let formula = formula.rewritten("rand(1) * 90".to_owned(), Vec::new());
    batch.run(EditorCommand::LeadClipKnob {
        clip,
        parameter: knob,
        lead: Some(Box::new(Lead::by_formula(formula))),
    })?;
    Ok(())
}

/// 2. Зерно случайной формулы берут от номера клипа. Номер тем временем занял другой, и на двух версиях он всё равно один.
#[test]
fn a_formula_on_a_new_clip_does_not_depend_on_the_neighbours_numbers() {
    let mut table = table();
    let seen = table.editor.revision();
    let marker = EditorCommand::AddMarker { at: seconds(2.0) };
    table.send(BOB, seen, marker).unwrap();
    let stand = table.editor.standpoint(ANN, seen).unwrap();
    let ready = stand.prepare(Place::MAIN, &[], random_title);
    let (ready, ()) = ready.unwrap();
    // Пока её готовили, номера снова заняли: выпускать нечего, готовят заново.
    let marker = EditorCommand::AddMarker { at: seconds(3.0) };
    table.edit(BOB, marker);
    assert_eq!(table.editor.publish(ready, &by(ANN)).err(), Some(Outdated));
}

/// Две пробы одной правки нумеруют созданное одинаково, даже если между ними номера занял другой: иначе разное зерно
/// выглядело бы спором там, где никто никому не мешал.
#[test]
fn both_trials_number_alike_whoever_works_beside() {
    let Table { scene, mut editor } = table();
    let seen = editor.revision();
    let marker = |at| EditorCommand::AddMarker { at: seconds(at) };
    editor.apply_by(&by(BOB), Place::MAIN, marker(2.0)).unwrap();
    let stand = editor.standpoint(ANN, seen).unwrap();
    let (editor, trials) = (RefCell::new(editor), Cell::new(0));
    let ready = stand.prepare(Place::MAIN, &[], |batch| {
        random_title(batch)?;
        trials.set(trials.get() + 1);
        let at = 3.0 + f64::from(trials.get()) / 2.0;
        let mut editor = editor.borrow_mut();
        editor
            .apply_by(&by(BOB), Place::MAIN, marker(at))
            .map(|_| ())
    });
    assert!(ready.is_ok(), "{:?}", ready.err());
    assert_eq!(trials.get(), 2);
    let done = editor.borrow_mut().publish(ready.unwrap().0, &by(ANN));
    assert_eq!(done.err(), Some(Outdated));
    assert!(
        editor
            .borrow()
            .confirmed_document()
            .clip(scene.title)
            .is_some()
    );
}

/// Та же команда на нынешней версии сделала бы другое: клип привязывают к родителю там, где тот стоит, а родителя тем
/// временем увели. Сама команда о месте родителя не говорит.
#[test]
fn an_edit_that_would_do_something_else_now_is_refused() {
    let mut table = table();
    let (title, other) = (table.scene.title, other_title(&table));
    let seen = table.editor.revision();
    let away = turn(other, StyleParameter::PositionX, 300.0);
    table.send(BOB, seen, away).unwrap();
    let conflict = table.conflict(ANN, seen, parent(title, other));
    let contested = &conflict.contested[0];
    assert_eq!(contested.cause, Cause::Differs);
    let belonging = unit(DocumentObject::Clip(title), "belonging");
    assert_eq!(contested.proposed, belonging);
}

/// Готовят вне замка: пока готовили, документ ушёл вперёд — готовое не выпускают.
#[test]
fn what_was_prepared_for_another_version_is_outdated() {
    let mut table = table();
    let title = table.scene.title;
    let seen = table.editor.revision();
    let opacity = turn(title, StyleParameter::Opacity, 40.0);
    let prepare = |table: &Table| {
        let stand = table.editor.standpoint(ANN, seen).unwrap();
        let ready = stand.prepare(Place::MAIN, &[], |batch| {
            batch.run(opacity.clone()).map(|_| ())
        });
        ready.unwrap().0
    };
    let ready = prepare(&table);
    assert_eq!(ready.document().clip(title).unwrap().style().opacity, 40.0);
    assert_eq!(table.opacity(), 100.0, "проба ничего не меняет");
    table.edit(BOB, EditorCommand::AddMarker { at: seconds(1.0) });
    assert_eq!(table.editor.publish(ready, &by(ANN)).err(), Some(Outdated));
    let ready = prepare(&table);
    table.editor.publish(ready, &by(ANN)).unwrap();
    assert_eq!(table.opacity(), 40.0);

    let step = table
        .editor
        .history_step(ANN, Direction::Back)
        .unwrap()
        .unwrap();
    let step = step.prepare().unwrap();
    table.edit(BOB, EditorCommand::AddMarker { at: seconds(2.0) });
    assert!(table.editor.publish_step(step, &by(ANN)).is_err());
    assert_eq!(table.opacity(), 40.0);
}

/// Отказ в середине пакета называет номер команды и не оставляет первой половины.
#[test]
fn a_batch_is_refused_as_a_whole() {
    let mut table = table();
    let (title, seen) = (table.scene.title, table.editor.revision());
    let gone = ClipId::from_value(9_999);
    let commands = vec![
        turn(title, StyleParameter::Opacity, 40.0),
        delete(gone),
        turn(title, StyleParameter::Rotation, 40.0),
    ];
    let refused = table.send_reading(ANN, seen, &[], commands);
    let Err(Unprepared::Refused(CommandError::Group { part, .. })) = refused else {
        panic!("второй команде править нечего");
    };
    assert_eq!(part, 1);
    assert_eq!(*table.document(), table.scene.document);
    assert_eq!(table.editor.revision(), seen);
}

/// Команды пакета видят созданное прошлыми, а в истории он один шаг.
#[test]
fn a_batch_is_one_step_and_sees_its_own_work() {
    let mut table = table();
    let states = table.editor.history_size().states;
    let stand = table
        .editor
        .standpoint(ANN, table.editor.revision())
        .unwrap();
    let ready = stand.prepare(Place::MAIN, &[], |batch| {
        let spec = ClipSpec::text("New", "New", range(9.0, 11.0));
        batch.run(EditorCommand::ConnectClip { spec })?;
        let clips = batch
            .document()?
            .tracks()
            .iter()
            .flat_map(|track| track.clips());
        let clip = clips.map(Clip::id).max().unwrap();
        batch.run(blurred(clip))?;
        let edits = vec![StyleEdit::Number(StyleParameter::Opacity, 20.0)];
        batch.run(EditorCommand::EditClipStyle { clip, edits })?;
        Ok::<_, CommandError>(())
    });
    let outcome = table.editor.publish(ready.unwrap().0, &by(ANN)).unwrap();
    assert_eq!(table.editor.history_size().states, states + 1);
    let clip = outcome
        .created()
        .find_map(|object| match object {
            DocumentObject::Clip(clip) => table.document().clip(clip),
            _ => None,
        })
        .unwrap();
    assert_eq!(clip.effects().instances().len(), 1);
    assert_eq!(clip.style().opacity, 20.0);
    table.undo(ANN);
    assert_eq!(*table.document(), table.scene.document);
}

/// Слова отказа и рассказ о пакете — у того, кто его ведёт. На нынешней версии пакет уже не выполнить: вместе со спором
/// возвращаются эти слова, а не их пересказ.
#[test]
fn the_one_who_runs_a_batch_speaks_for_it() {
    #[derive(Debug, PartialEq)]
    struct Said(String);
    impl From<CommandError> for Said {
        fn from(cause: CommandError) -> Self {
            Self(format!("{cause:?}"))
        }
    }
    let mut table = table();
    let (title, seen) = (table.scene.title, table.editor.revision());
    let turned = |stand: &Standpoint| {
        stand.prepare(Place::MAIN, &[], |batch| {
            let known = batch.document()?.clip(title).is_some();
            let opacity = turn(title, StyleParameter::Opacity, 40.0);
            batch
                .take(opacity)
                .map_err(|_| Said("клипа уже нет".to_owned()))?;
            Ok::<_, Said>(known)
        })
    };
    let stand = table.editor.standpoint(ANN, seen).unwrap();
    let (_, known) = turned(&stand).unwrap();
    assert!(known);

    table.edit(BOB, delete(title));
    let stand = table.editor.standpoint(ANN, seen).unwrap();
    // Удалённое — чужая запись в занятое: спор находят раньше, чем дойдёт до исполнения.
    assert!(matches!(turned(&stand), Err(Unprepared::Conflict(_))));
    let stand = table
        .editor
        .standpoint(ANN, table.editor.revision())
        .unwrap();
    let refused = turned(&stand).err();
    let said = Said("клипа уже нет".to_owned());
    assert_eq!(refused, Some(Unprepared::Refused(said)));
}

/// Следующая команда опирается и на то, что из прошлой только вытекает: графика показывает текст наружу сама, и подписать
/// её можно тем же пакетом, которым её свернули.
#[test]
fn a_batch_sees_what_follows_from_its_own_work() {
    let mut table = table();
    let (title, seen) = (table.scene.title, table.editor.revision());
    let stand = table.editor.standpoint(ANN, seen).unwrap();
    let ready = stand.prepare(Place::MAIN, &[], |batch| {
        let fold = CompoundEdit::Fold {
            clips: vec![title],
            links: LinkPolicy::IgnoreLinks,
            center: None,
        };
        batch.run(EditorCommand::Compound(fold))?;
        let clips = batch
            .document()?
            .tracks()
            .iter()
            .flat_map(|track| track.clips());
        let graphic = clips
            .filter(|clip| clip.compound().is_some())
            .max_by_key(|clip| clip.id())
            .unwrap();
        let clip = graphic.id();
        let words = graphic.outside().unwrap().face()[0].id;
        let value = OutsideValue::Words("Подписано".to_owned());
        let edit = OutsideEdit::Put(vec![(words, value)]);
        batch.run(EditorCommand::EditOutside { clip, edit })?;
        Ok::<_, CommandError>(clip)
    });
    let (ready, clip) = ready.unwrap();
    table.editor.publish(ready, &by(ANN)).unwrap();
    let graphic = table.document().clip(clip).unwrap();
    assert_eq!(graphic.outside().unwrap().own_words(), Some("Подписано"));
}
