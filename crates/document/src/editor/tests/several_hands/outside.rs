//! Документ за замком: долгую работу делают снаружи, а внутрь приносят готовое.
use super::{
    super::{
        dice::{Dice, random_command, random_place, reopened, runs},
        pairs::turn,
    },
    *,
};
use crate::{
    editor::{Chore, Direction, Done, GestureDraft, HistoryLimits, Opening, Outdated, StampError},
    model::{
        fixtures::{Fixture, FixtureId},
        keyframe::StyleParameter,
        knowledge::Knowledge,
    },
    test_support::heavy_work_done,
};
use std::num::NonZeroUsize;

fn faded(clip: ClipId, opacity: f64) -> EditorCommand {
    turn(clip, StyleParameter::Opacity, opacity)
}

/// Делает `work` и отвечает, сколько раз при этом обошли документ.
fn walks<T>(work: impl FnOnce() -> T) -> (u64, T) {
    let before = heavy_work_done();
    let done = work();
    (heavy_work_done() - before, done)
}

/// Владелец документа за замком: сюда входят на миг, а всё долгое делают снаружи. Каждый вход проверяет, что так и есть.
struct Behind(EditorController);

impl Behind {
    #[track_caller]
    fn enter<T>(&mut self, quick: impl FnOnce(&mut EditorController) -> T) -> T {
        let (walks, (done, leftovers)) = walks(|| {
            let done = quick(&mut self.0);
            (done, self.0.take_leftovers())
        });
        assert_eq!(walks, 0, "под замком обошли документ");
        drop(leftovers);
        done
    }

    fn finish_chores(&mut self) {
        while let Some(chore) = self.enter(|editor| editor.next_chore()) {
            let done = chore.work();
            self.enter(|editor| editor.accept(done));
        }
    }

    fn send(&mut self, author: Author, command: &EditorCommand) -> CommandOutcome {
        let stand = self.enter(|editor| editor.standpoint(author, editor.revision()).unwrap());
        let ready = stand.prepare(Place::MAIN, &[], |batch| {
            batch.run(command.clone()).map(|_| ())
        });
        let (ready, ()) = ready.unwrap();
        self.enter(|editor| editor.release(ready, &by(author)).unwrap())
    }

    fn step(&mut self, author: Author, direction: Direction) -> bool {
        let step = self.enter(|editor| editor.history_step(author, direction).unwrap());
        let Some(Ok(prepared)) = step.map(HistoryStep::prepare) else {
            return false;
        };
        self.enter(|editor| editor.release_step(prepared, &by(author)).unwrap());
        true
    }

    fn draft(&mut self, author: Author) -> GestureDraft {
        self.enter(|editor| editor.gesture_draft(author).unwrap())
    }

    fn show(&mut self, author: Author, command: &EditorCommand) {
        let mut draft = self.draft(author);
        draft
            .show(|batch| batch.take(command.clone()).map(|_| ()))
            .unwrap();
        self.enter(|editor| editor.put_gesture(draft).unwrap());
    }
}

/// Большой монтаж, восемь авторов, полная история: ни правка, ни отмена, ни жест, ни уборка прошлого, ни приход и уход
/// чужих не обходят документ внутри.
#[test]
fn nothing_long_is_done_inside() {
    let limits = HistoryLimits {
        states: NonZeroUsize::new(6).unwrap(),
        ..HistoryLimits::default()
    };
    let project = Fixture::load(FixtureId::ManyClips).into_project();
    let clips: Vec<_> = project.tracks()[0].clips().iter().map(Clip::id).collect();
    let mut table = Behind(EditorController::with_history(project, limits));
    table.enter(EditorController::begin_sharing);
    table.finish_chores();
    let authors: Vec<_> = (1..=8).map(Author::new).collect();
    for turn in 0..160_usize {
        let author = authors[turn % authors.len()];
        let outcome = table.send(author, &faded(clips[turn * 7 % 100], turn as f64 % 90.0));
        assert!(!outcome.touched().is_empty());
        if turn % 5 == 0 {
            table.finish_chores();
        }
        if turn % 11 == 3 {
            assert!(table.step(author, Direction::Back));
            assert!(table.step(author, Direction::Forward));
            assert!(table.step(author, Direction::Back));
        }
    }
    for (at, author) in authors.iter().enumerate() {
        table.enter(|editor| editor.begin_gesture_by(*author, Place::MAIN).unwrap());
        table.show(*author, &faded(clips[at], 5.0));
    }
    table.send(Author::OWNER, &faded(clips[50], 7.0));
    table.finish_chores();
    for author in &authors {
        let mut draft = table.draft(*author);
        draft.catch_up();
        let finished = draft.finish().unwrap();
        table.enter(|editor| editor.release_gesture(finished, &by(*author)).unwrap());
    }
    table.finish_chores();
    let size = table.0.history_size();
    assert!(size.states <= 5 * 9 + 1, "{size:?}");
    let next = Fixture::load(FixtureId::ManyClips).into_project();
    let opening = Opening::of(next, crate::editor::DocumentOrigin::New, None);
    let former = table.enter(|editor| editor.open(opening));
    drop(former);
    table.finish_chores();
    table.enter(EditorController::end_sharing);
    table.finish_chores();
    assert!(!table.0.is_shared());
}

/// Двое владельцев одного и того же монтажа получают одно и то же. Один доделывает всё сразу, у второго дела опаздывают,
/// путаются и приходят уже ненужными. Документы, отмены и споры у них одинаковые, а счёт памяти верен и посреди дел.
#[test]
fn late_chores_change_nothing() {
    let authors = [Author::OWNER, ANN, BOB];
    let limits = HistoryLimits {
        states: NonZeroUsize::new(5).unwrap(),
        ..HistoryLimits::default()
    };
    let (mut late, mut steps) = (0, 0);
    for run in runs() {
        let mut dice = Dice::new(run + 210_000);
        let start = super::super::dice::rich_document();
        let [mut prompt, mut lazy] =
            [(), ()].map(|()| EditorController::with_history(reopened(&start).unwrap(), limits));
        for editor in [&mut prompt, &mut lazy] {
            editor.share();
        }
        let mut held: Vec<Done> = Vec::new();
        for step in 0..60 {
            let author = authors[dice.roll(3)];
            let told = format!("прогон {run}, шаг {step}, {author:?}");
            if dice.roll(3) == 0 {
                let direction = [Direction::Back, Direction::Forward][dice.roll(2)];
                // Пока старое не забыто, шагов у ленивого больше: сверяют те, что есть у обоих.
                if !prompt.can_step(author, direction) {
                    continue;
                }
                let own = prompt.history_step(author, direction).unwrap().unwrap();
                let own = own
                    .prepare()
                    .map(|step| prompt.publish_step(step, &by(author)));
                let other = lazy.history_step(author, direction).unwrap().unwrap();
                let other = other.prepare();
                let other = other.map(|step| lazy.release_step(step, &by(author)));
                assert_eq!(own.is_ok(), other.is_ok(), "{told}");
                assert!(own.is_err() || (own.unwrap().is_ok() && other.unwrap().is_ok()));
                steps += 1;
            } else {
                let place = random_place(&mut dice, prompt.confirmed_document());
                let seen = prompt.confirmed_document();
                let Ok(seen) = seen.seen_from(place, &Knowledge::default()) else {
                    continue;
                };
                let Some(command) = random_command(&mut dice, &seen) else {
                    continue;
                };
                let send = |editor: &EditorController| {
                    let stand = editor.standpoint(author, editor.revision()).unwrap();
                    let ready =
                        stand.prepare(place, &[], |batch| batch.run(command.clone()).map(|_| ()));
                    ready.ok().map(|(ready, ())| ready)
                };
                let (own, other) = (send(&prompt), send(&lazy));
                assert_eq!(own.is_some(), other.is_some(), "{told}");
                if let Some((own, other)) = own.zip(other) {
                    prompt.publish(own, &by(author)).unwrap();
                    lazy.release(other, &by(author)).unwrap();
                }
            }
            for _ in 0..dice.roll(3) {
                held.extend(lazy.next_chore().map(Chore::work));
            }
            while !held.is_empty() && dice.roll(2) == 0 {
                let done = held.remove(dice.roll(held.len()));
                lazy.accept(done);
                late += 1;
            }
            assert_eq!(
                prompt.confirmed_document(),
                lazy.confirmed_document(),
                "{told}"
            );
            assert_eq!(prompt.revision(), lazy.revision(), "{told}");
            assert_eq!(lazy.history_size().bytes, lazy.recounted_bytes(), "{told}");
        }
        while let Some(chore) = lazy.next_chore() {
            lazy.accept(chore.work());
        }
        for editor in [&mut prompt, &mut lazy] {
            assert_eq!(editor.history_size().bytes, editor.recounted_bytes());
            editor.stop_sharing();
            assert_eq!(editor.history_size().bytes, editor.recounted_bytes());
        }
        let states = [&prompt, &lazy].map(|editor| editor.history_size().states);
        // Забытое позже могло и остаться: тем временем автор отменил своё и освободил место.
        let most = authors.len() * (limits.states.get() - 1) + 1;
        assert!(
            states[0] <= states[1] && states[1] <= most,
            "прогон {run}: {states:?}"
        );
    }
    assert!(late > 0 && steps > 0);
}

/// Чужая версия вышла, пока жест двигали в стороне. Сделанное рукой не пропало, жест догнал документ, а подтвердить можно
/// только новый кадр.
#[test]
fn a_gesture_moved_aside_catches_up() {
    let mut table = Behind(table().editor);
    let titles = super::super::dice::clips_where(table.0.confirmed_document(), |clip| {
        clip.text_presentation().is_some()
    });
    let video = super::super::dice::clips_where(table.0.confirmed_document(), |clip| {
        clip.text_presentation().is_none()
    });
    let (title, video) = (titles[0], video[0]);
    table.enter(|editor| editor.begin_gesture_by(ANN, Place::MAIN).unwrap());
    let mut draft = table.draft(ANN);
    table.send(BOB, &turn(video, StyleParameter::Rotation, 30.0));
    let drag = faded(title, 40.0);
    draft
        .show(|batch| batch.take(drag.clone()).map(|_| ()))
        .unwrap();
    let seen = draft.stamp();
    table.enter(|editor| editor.put_gesture(draft).unwrap());
    let opacity = |document: &Project| document.clip(title).unwrap().style().opacity;
    assert_eq!(opacity(table.0.document_for(ANN)), 40.0, "сделанное цело");

    table.finish_chores();
    let shown = table.0.document_for(ANN);
    assert_eq!(opacity(shown), 40.0);
    let turned = shown.clip(video).unwrap().style().rotation;
    assert_eq!(turned, 30.0, "и чужое под ним");
    let refused = table.0.commit_previewed(&by(ANN), seen);
    let Err(StampError::Recounted(now)) = refused else {
        panic!("под рукой уже другое: {refused:?}");
    };
    let done = table.0.commit_previewed(&by(ANN), now).unwrap();
    assert!(matches!(done, GestureOutcome::Committed(_)));
}

/// Две копии одного жеста: вторая не затирает того, что сделала первая. Готовый к подтверждению жест тоже стареет.
#[test]
fn a_copy_never_overwrites_a_newer_move() {
    let Table { scene, editor } = table();
    let mut table = Behind(editor);
    table.enter(|editor| editor.begin_gesture_by(ANN, Place::MAIN).unwrap());
    let (mut one, mut two) = (table.draft(ANN), table.draft(ANN));
    let show = |draft: &mut GestureDraft, opacity: f64| {
        let drag = faded(scene.title, opacity);
        draft
            .show(|batch| batch.take(drag.clone()).map(|_| ()))
            .unwrap();
    };
    show(&mut one, 40.0);
    show(&mut two, 60.0);
    table.enter(|editor| editor.put_gesture(one).unwrap());
    assert_eq!(table.0.put_gesture(two), Err(Outdated));
    let ready = table.draft(ANN).finish().unwrap();
    table.show(ANN, &faded(scene.title, 20.0));
    let late = table.0.release_gesture(ready, &by(ANN));
    assert_eq!(late, Err(Outdated));
    let ready = table.draft(ANN).finish().unwrap();
    table.send(BOB, &turn(scene.video, StyleParameter::Rotation, 9.0));
    assert_eq!(table.0.release_gesture(ready, &by(ANN)), Err(Outdated));
    let ready = table.draft(ANN).finish().unwrap();
    table.enter(|editor| editor.release_gesture(ready, &by(ANN)).unwrap());
    let title = table.0.confirmed_document().clip(scene.title).unwrap();
    assert_eq!(title.style().opacity, 20.0);
    assert!(table.0.gesture_draft(ANN).is_none(), "жест кончился");
}

/// Пакет под рукой: вторая команда правит созданное первой, и после чужой правки созданное зовётся по-прежнему.
#[test]
fn a_package_in_hand_keeps_its_names() {
    let Table { scene, editor } = table();
    let mut table = Behind(editor);
    let names = |document: &Project| -> Vec<_> {
        let markers = document.markers().iter();
        markers
            .map(|marker| (marker.id(), marker.name().map(str::to_owned)))
            .collect()
    };
    table.enter(|editor| editor.begin_gesture_by(ANN, Place::MAIN).unwrap());
    let mut draft = table.draft(ANN);
    let known = names(draft.document()).len();
    let (_, ghost) = draft
        .show(|batch| {
            batch.take(EditorCommand::AddMarker { at: seconds(1.0) })?;
            let marker = batch.document()?.markers();
            let marker = marker.iter().find(|marker| marker.at() == seconds(1.0));
            let marker = marker.unwrap().id();
            batch.take(EditorCommand::RenameMarker {
                marker,
                name: "Drop".to_owned(),
            })?;
            Ok::<_, CommandError>(marker)
        })
        .unwrap();
    assert!(
        draft
            .numbers()
            .iter()
            .any(|run| run.contains(&ghost.value()))
    );
    table.enter(|editor| editor.put_gesture(draft).unwrap());
    table.send(BOB, &EditorCommand::AddMarker { at: seconds(2.0) });
    table.finish_chores();
    let shown = names(table.0.document_for(ANN));
    assert_eq!(shown.len(), known + 2, "свой и чужой");
    assert!(shown.contains(&(ghost, Some("Drop".to_owned()))));
    let ready = table.draft(ANN).finish().unwrap();
    table.enter(|editor| editor.release_gesture(ready, &by(ANN)).unwrap());
    let kept = names(table.0.confirmed_document());
    assert!(kept.contains(&(ghost, Some("Drop".to_owned()))));
    assert!(scene.document.markers().len() + 2 == kept.len());
}

/// Операция, которую обращает шаг: отмена снимает правку, а повтор — саму отмену.
#[test]
fn a_step_names_the_operation_it_reverses() {
    let Table { scene, mut editor } = table();
    let named = |name: &str| Signature::named(ANN, Operation::new(name));
    let edit = faded(scene.title, 40.0);
    editor.apply_by(&named("paint"), Place::MAIN, edit).unwrap();
    for (direction, own, reversed) in [
        (Direction::Back, "undo", "paint"),
        (Direction::Forward, "redo", "undo"),
        (Direction::Back, "undo again", "redo"),
    ] {
        let step = editor.history_step(ANN, direction).unwrap().unwrap();
        let step = step.prepare().unwrap();
        assert_eq!(step.operation().unwrap().as_str(), reversed);
        editor.publish_step(step, &named(own)).unwrap();
    }
}

/// Файл пишут, пока другой правит дальше. Внутрь входят на миг, а сохранено ли всё, выясняют снаружи: ответ тот же, что у
/// окна, и до сверки за него не выдают догадку.
#[test]
fn what_is_in_the_file_is_found_outside() {
    use crate::editor::{SaveState, SaveTarget};
    use std::time::SystemTime;
    let Table { scene, editor } = table();
    let mut table = Behind(editor);
    let write = |table: &mut Behind| {
        table.enter(|editor| editor.begin_save_naming(SaveTarget::OwnFile, None).unwrap())
    };
    let first = write(&mut table);
    table.send(BOB, &faded(scene.title, 40.0));
    let done = |table: &mut Behind, ticket| {
        assert!(table.enter(|editor| editor.accept_save(ticket, SystemTime::UNIX_EPOCH)));
    };
    done(&mut table, first.ticket);
    assert_eq!(table.0.has_unsaved(), None, "ещё не сверяли");
    table.finish_chores();
    assert_eq!(table.0.has_unsaved(), Some(true));
    assert_eq!(**table.0.document_in_file().unwrap(), scene.document);

    let second = write(&mut table);
    done(&mut table, second.ticket);
    table.finish_chores();
    assert_eq!(table.0.has_unsaved(), Some(false));
    // Увели и вернули: содержимое то же, а части его уже другие. Это тоже видно только сверкой.
    table.send(ANN, &faded(scene.title, 10.0));
    table.send(ANN, &faded(scene.title, 40.0));
    assert_eq!(table.0.has_unsaved(), Some(false));
    let third = write(&mut table);
    table.send(ANN, &faded(scene.title, 10.0));
    assert!(table.enter(|editor| editor.refuse_save(third.ticket)));
    table.finish_chores();
    assert_eq!(table.0.save_state(), SaveState::SaveFailed);
}

/// Пока правку готовят в стороне, другие создают своё. Откуда она нумерует созданное, решено в начале: всё, что младше,
/// чужое или прежнее, и по этому месту новое отличают от знакомого.
#[test]
fn a_standpoint_counts_new_things_from_one_place() {
    let mut document = Behind(EditorController::new(
        Fixture::load(FixtureId::MixedMedia).into_project(),
    ));
    let marker = |second| EditorCommand::AddMarker {
        at: seconds(second),
    };
    let stand = document.enter(|editor| editor.standpoint(ANN, editor.revision()).unwrap());
    let first = stand.current().free_number();
    document.send(BOB, &marker(1.0));
    assert_eq!(stand.current().free_number(), first);
    let ready = stand.prepare(Place::MAIN, &[], |batch| batch.run(marker(2.0)).map(|_| ()));
    let (ready, ()) = ready.unwrap();
    assert_eq!(ready.document().unconfirmed_numbers(), first..first + 1);
    let taken = document.enter(|editor| editor.release(ready, &by(ANN)).is_err());
    assert!(taken, "номер за это время достался другому");

    // То же у пакета, который собирают прямо над снимком: шаблон графики перенумеровывают ещё до его первой команды.
    let snapshot = document.enter(|editor| editor.confirmed_document().clone());
    let knowledge = Knowledge::default();
    let mut batch = Batch::over(&snapshot, Place::MAIN, Basis::Final(&knowledge)).unwrap();
    let first = batch.document().unwrap().free_number();
    document.send(BOB, &marker(3.0));
    assert_eq!(batch.document().unwrap().free_number(), first);
}

/// Снимок освобождает тот, кто держал его последним, и под замком этим последним не оказывается никто: ни отвергнутая правка,
/// ни обращённая запись, ни брошенный жест, ни прежнее содержимое файла.
#[test]
fn the_last_holder_is_never_inside() {
    use crate::editor::SaveTarget;
    let table = || {
        let limits = HistoryLimits {
            states: NonZeroUsize::new(2).unwrap(),
            ..HistoryLimits::default()
        };
        let project = Fixture::load(FixtureId::MixedMedia).into_project();
        let clip = project.tracks()[0].clips()[0].id();
        let table = Behind(EditorController::with_history(project, limits));
        // Каждая правка кладёт своё значение: снимка, который ещё у кого-нибудь есть, так не выйдет.
        let mut value = 0;
        let change = move || {
            value += 1;
            faded(clip, f64::from(value))
        };
        (table, change)
    };
    let owner = Author::OWNER;

    // Поверх чужой работы отмена собирает новый документ. Шаг опоздал — документ пропал вместе с ним.
    let (mut document, mut change) = table();
    let clip = document.0.document().tracks()[0].clips()[0].id();
    let foreign = |value| turn(clip, StyleParameter::Rotation, value);
    document.send(owner, &change());
    document.send(ANN, &foreign(1.0));
    let step = document.enter(|editor| editor.history_step(owner, Direction::Back).unwrap());
    let step = step.unwrap().prepare().unwrap();
    document.send(ANN, &foreign(2.0));
    document.enter(|editor| editor.release_step(step, &by(owner)).unwrap_err());

    // Шаг прошёл. Снимки, между которыми он шагал, помнила одна эта запись: версии вокруг давно забыли.
    for value in 3..9 {
        document.send(ANN, &foreign(f64::from(value)));
        document.finish_chores();
    }
    assert!(document.step(owner, Direction::Back));
    assert!(document.step(owner, Direction::Forward));

    // Жест подтверждали, а его подвинули; потом бросили.
    let (mut document, mut change) = table();
    document.enter(|editor| editor.begin_gesture_by(ANN, Place::MAIN).unwrap());
    document.show(ANN, &change());
    let finished = document.draft(ANN).finish().unwrap();
    document.show(ANN, &change());
    document.enter(|editor| editor.release_gesture(finished, &by(ANN)).unwrap_err());
    document.enter(|editor| editor.cancel_gesture_by(ANN));

    // Файл записали дважды, а во второй раз — неудачно. Документ с тех пор ушёл, и история его прежним не помнит.
    let (mut document, mut change) = table();
    for is_written in [true, true, false] {
        document.send(owner, &change());
        let begin =
            document.enter(|editor| editor.begin_save_naming(SaveTarget::OwnFile, None).unwrap());
        let ticket = begin.ticket;
        drop(begin);
        for _ in 0..4 {
            document.send(owner, &change());
            document.finish_chores();
        }
        let is_own = document.enter(|editor| {
            if is_written {
                editor.accept_save(ticket, std::time::SystemTime::UNIX_EPOCH)
            } else {
                editor.refuse_save(ticket)
            }
        });
        assert!(is_own);
        // Сверяют, пока документ меняют дальше: снимок, с которым сверяли, остаётся у одного этого дела.
        let chore = document.enter(|editor| editor.next_chore()).unwrap();
        for _ in 0..4 {
            document.send(owner, &change());
            document.finish_chores();
        }
        let done = chore.work();
        document.enter(|editor| editor.accept(done));
        document.finish_chores();
    }
}
