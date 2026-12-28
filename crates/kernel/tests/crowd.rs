//! Толпа: окно и шесть клиентов правят один монтаж, отменяют своё, тянут жесты, теряют связь и ответы, а проект под ними дважды
//! меняют на другой. Порядок случаен, поэтому рядом ведут независимый счёт: что каждая принятая просьба должна была сделать.
//! В конце по событиям и этому счёту монтаж собирают заново и сверяют с настоящим.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    Dice,
    desk::{Client, Desk, clips, fade, film, mark, opened, package, settings, turn},
    mirror::Mirror,
};
use document::{
    editor::{
        Batch as Frames, DocumentRevision, EditorCommand, GestureOutcome, HistoryOutcome,
        SaveTarget,
    },
    model::{
        clip_style::StyleEdit,
        ids::ClipId,
        keyframe::StyleParameter,
        project::{Place as Address, Project},
    },
    project_file::{decode, encode},
};
use kernel::{Cause, NothingHere, Package, Refused, reasons};
use protocol::*;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, SystemTime},
};

const CLIENTS: u64 = 6;
const STEPS: u64 = 120;
/// Столько клипов делят все: тесно нарочно.
const SHARED_CLIPS: usize = 4;

/// Два маркера на один кадр не ставят.
const FRAMES_PER_SECOND: f64 = 30.0;

/// Одно место документа, которое кто-нибудь меняет.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Cell {
    Opacity(String),
    Rotation(String),
    /// Маркер на этом кадре.
    Marker(u64),
}

type Values = BTreeMap<Cell, f32>;

/// Что принятая просьба должна была сделать.
#[derive(Clone, Debug)]
enum Promise {
    Wrote(Vec<(Cell, f32)>),
    /// Отменила или вернула своё.
    Stepped,
}

struct Stage {
    desk: Desk,
    clips: Vec<String>,
    /// Принятое, по версии, которая из него вышла. Номера версий не повторяются и в другом проекте.
    accepted: Mutex<BTreeMap<u64, Promise>>,
    steps: AtomicU64,
    is_quiet: AtomicBool,
}

struct QuietAtTheEnd<'a>(&'a Stage);

impl Drop for QuietAtTheEnd<'_> {
    fn drop(&mut self) {
        self.0.is_quiet.store(true, Ordering::Release);
    }
}

impl Stage {
    fn note(&self, revision: u64, promise: Promise) {
        let former = self.accepted.lock().unwrap().insert(revision, promise);
        assert!(former.is_none(), "версию {revision} выпустили дважды");
    }

    /// Каждый шаг считают, и на двух из них проект меняют — кому выпадет.
    fn step(&self) {
        let all = (CLIENTS + 1) * STEPS;
        let step = self.steps.fetch_add(1, Ordering::SeqCst);
        if step == all / 3 || step == all * 2 / 3 {
            self.desk.host.open(opened(film())).unwrap();
        }
    }
}

struct Guest<'a> {
    stage: &'a Stage,
    client: Client,
    name: String,
    dice: Dice,
    keys: u64,
    last_value: u64,
    last_revision: Revision,
}

/// Последнее, что бывает с просьбой под ключом: её приняли или отказали.
type Answer = Result<Receipt, Refusal>;

fn reason(refusal: &Refusal) -> &str {
    refusal.reason.as_deref().unwrap_or_default()
}

impl Guest<'_> {
    fn key(&mut self) -> String {
        self.keys += 1;
        format!("{}-{}", self.name, self.keys)
    }

    /// Ни у кого больше такого не будет: по значению видно, чья это работа.
    fn value(&mut self) -> f64 {
        self.last_value += 1;
        self.last_value as f64 / 1000.0
    }

    /// Кадр, на котором маркера ещё не было.
    fn frame(&mut self) -> u64 {
        self.last_value += 1;
        self.last_value
    }

    /// Правка одного или двух мест сразу и то, что из неё должно выйти.
    fn change(&mut self) -> (Vec<Command>, Vec<(Cell, f32)>) {
        let clip = self.dice.pick(&self.stage.clips).unwrap().clone();
        let value = self.value();
        let (mut commands, mut cells) = if self.dice.below(2) == 0 {
            (
                vec![fade(&clip, value)],
                vec![(Cell::Opacity(clip), value as f32)],
            )
        } else {
            (
                vec![turn(&clip, value)],
                vec![(Cell::Rotation(clip), value as f32)],
            )
        };
        if self.dice.below(3) == 0 {
            let frame = self.frame();
            commands.push(mark(frame as f64 / FRAMES_PER_SECOND));
            cells.push((Cell::Marker(frame), 1.0));
        }
        (commands, cells)
    }

    fn breaks(&mut self) -> bool {
        self.dice.below(4) == 0
    }

    /// Шлёт просьбу, иногда теряет ответ и тогда шлёт её же через новое подключение. Второй раз она не исполняется никогда.
    fn send(&mut self, request: &Request) -> Answer {
        let ask = |client: &Client| common::desk::receipt(client.ask(request.clone()));
        let mut first = ask(&self.client);
        if self.breaks() {
            self.client = self.client.comes_back(&self.name);
            let again = ask(&self.client);
            match (&first, again) {
                (Ok(first), Ok(again)) => {
                    assert!(again.repeated);
                    assert_eq!(again.revision, first.revision);
                }
                (Ok(_), Err(again)) => {
                    assert_eq!(reason(&again), reasons::OPERATION_OF_FORMER_PROJECT);
                }
                (Err(refusal), again) if refusal.may_retry() => first = again,
                (Err(refusal), Ok(_)) => panic!("отказанное исполнено: {refusal:?}"),
                (Err(_), Err(_)) => {}
            }
        }
        first
    }

    /// Записывает принятое. Пустая правка версии не выпускает, и записывать за ней нечего.
    fn accept(&mut self, answer: &Answer, promise: Promise) {
        match answer {
            Ok(receipt) if receipt.touched.is_empty() => {}
            Ok(receipt) => {
                self.stage.note(receipt.revision.0, promise);
                self.last_revision = receipt.revision;
            }
            Err(refusal) => {
                let expected = [
                    RefusalCode::Conflict,
                    RefusalCode::Busy,
                    // Отменять уже или ещё нечего.
                    RefusalCode::NotAllowedHere,
                    // Ответ помнили для прежнего проекта.
                    RefusalCode::OutcomeUnknown,
                    // Жест кончился вместе со связью или с проектом.
                    RefusalCode::NotFound,
                ];
                assert!(expected.contains(&refusal.code), "{refusal:?}");
            }
        }
    }

    fn edit(&mut self) {
        // Иногда правят по тому, что видели давно.
        let seen = if self.dice.below(3) == 0 {
            self.last_revision
        } else {
            self.client.revision()
        };
        let (commands, cells) = self.change();
        let key = self.key();
        let answer = self.send(&Request::Edit(package(&key, seen, commands)));
        self.accept(&answer, Promise::Wrote(cells));
    }

    fn try_out(&mut self) {
        let (commands, _) = self.change();
        let key = self.key();
        let edit = Edit {
            mode: EditMode::DryRun,
            ..package(&key, self.client.revision(), commands)
        };
        if let Ok(receipt) = self.client.edit(edit) {
            assert_eq!(receipt.mode, EditMode::DryRun);
        }
    }

    fn turn_back(&mut self) {
        let operation = common::operation(&self.key());
        let (variant, expected) = (common::desk::MAIN, self.client.revision());
        let request = if self.dice.below(3) == 0 {
            Request::Redo {
                operation,
                variant,
                expected,
            }
        } else {
            Request::Undo {
                operation,
                variant,
                expected,
            }
        };
        let answer = self.send(&request);
        self.accept(&answer, Promise::Stepped);
    }

    fn drag(&mut self) {
        let gesture = self.dice.below(1 << 30);
        if let Err(refusal) = self.client.begin(gesture) {
            // Проект сменили, пока клиент целился: в новом он нажал бы не на то.
            assert_eq!(reason(&refusal), reasons::PROJECT_REPLACED, "{refusal:?}");
            return;
        }
        let mut cells = Vec::new();
        let frames = 1 + self.dice.below(4);
        for number in 1..=frames {
            let (commands, shown) = self.change();
            match self.client.show(gesture, number, commands) {
                Ok(preview) => assert_eq!(preview.number, number),
                Err(refusal) => {
                    // Проект сменили, а с ним и жест.
                    assert_eq!(reason(&refusal), reasons::GESTURE_OVER, "{refusal:?}");
                    return;
                }
            }
            cells = shown;
        }
        if self.dice.below(5) == 0 {
            self.cancel(gesture);
            return;
        }
        loop {
            let operation = common::operation(&self.key());
            let step = GestureStep::Commit {
                gesture: GestureId(gesture),
                number: frames,
                operation,
            };
            let answer = self.send(&Request::Gesture(step));
            if let Err(refusal) = &answer
                && reason(refusal) == reasons::GESTURE_RECOUNTED
            {
                // Чужая правка под рукой: клиент посмотрел новую пробу и согласен.
                continue;
            }
            self.accept(&answer, Promise::Wrote(cells));
            break;
        }
        self.cancel(gesture);
    }

    fn cancel(&self, gesture: u64) {
        let gesture = GestureId(gesture);
        self.client
            .ask(Request::Gesture(GestureStep::Cancel { gesture }));
    }

    /// Своё принятое видно в любом чтении после него.
    fn look(&self) {
        let situation = self.client.situation();
        assert!(situation.revision >= self.last_revision);
        assert_eq!(situation.gesture, None);
    }

    fn work(mut self) {
        for _ in 0..STEPS {
            match self.dice.below(10) {
                0..=3 => self.edit(),
                4..=5 => self.turn_back(),
                6..=7 => self.drag(),
                8 => self.try_out(),
                _ => self.look(),
            }
            self.stage.step();
        }
    }
}

/// Окно правит теми же местами, но своими типами, и время от времени пишет файл.
fn work_in_the_window(stage: &Stage) {
    let (session, window) = (&stage.desk.session, stage.desk.window);
    let mut dice = Dice::new(77);
    let style = |clip: &str, value: f64| {
        let clip = ClipId::from_value(clip.strip_prefix("clip:").unwrap().parse().unwrap());
        let edits = vec![StyleEdit::Number(StyleParameter::Opacity, value)];
        EditorCommand::EditClipStyle { clip, edits }
    };
    let note = |revision: DocumentRevision, promise| stage.note(revision.value(), promise);
    for step in 0..STEPS {
        let clip = dice.pick(&stage.clips).unwrap().clone();
        let value = 90.0 + step as f64 / 1000.0;
        let wrote = |value: f64| Promise::Wrote(vec![(Cell::Opacity(clip.clone()), value as f32)]);
        let put = |batch: &mut Frames, value| batch.take(style(&clip, value)).map(drop);
        match dice.below(6) {
            0..=1 => match session.apply(window, Address::MAIN, style(&clip, value)) {
                Ok(outcome) => note(outcome.revision(), wrote(value)),
                Err(refused) => check_refused(refused),
            },
            2 => {
                let package = Package::at(Address::MAIN);
                match session.run(window, &package, |batch| put(batch, value)) {
                    Ok((outcome, ())) => note(outcome.revision(), wrote(value)),
                    Err(refused) => check_refused(refused),
                }
            }
            3 => match session.undo(window) {
                Ok(HistoryOutcome::Restored(outcome)) => note(outcome.revision(), Promise::Stepped),
                Ok(HistoryOutcome::NothingToDo | HistoryOutcome::Disputed(_)) => {}
                Err(refusal) => assert!(is_of_former_project(&refusal), "{refusal:?}"),
            },
            4 => {
                session.begin_gesture(window, Address::MAIN).unwrap();
                let mut is_shown = true;
                for frame in 0..3 {
                    let frame = value - f64::from(frame) / 10_000.0;
                    is_shown &= session.preview(window, |batch| put(batch, frame)).is_ok();
                }
                match session.commit_gesture(window) {
                    Ok(GestureOutcome::Committed(outcome)) => {
                        assert!(is_shown);
                        note(outcome.revision(), wrote(value - 2.0 / 10_000.0));
                    }
                    // Проект сменили, и жеста больше нет.
                    Ok(GestureOutcome::AlreadyClosed) => {}
                    Ok(other) => panic!("жест пропал: {other:?}"),
                    Err(refusal) => {
                        assert!(is_of_former_project(&refusal), "{refusal:?}");
                        session.cancel_gesture(window).unwrap();
                    }
                }
            }
            _ => {
                if let Some(begin) = stage
                    .desk
                    .host
                    .begin_save(SaveTarget::OwnFile, Cause::kernel())
                {
                    let written = encode(&*begin.snapshot).unwrap();
                    assert_eq!(decode(&written).unwrap(), *begin.snapshot);
                    stage
                        .desk
                        .host
                        .complete_save(begin.ticket, SystemTime::now());
                }
            }
        }
        stage.step();
    }
}

fn is_of_former_project(refusal: &Refusal) -> bool {
    [reasons::PROJECT_REPLACED, reasons::GESTURE_OVER].contains(&reason(refusal))
}

fn check_refused(refused: Refused) {
    let Refused::ByKernel(refusal) = refused else {
        panic!("окну отказал документ: {refused:?}");
    };
    assert!(is_of_former_project(&refusal), "{refusal:?}");
}

/// Записывает все события нынешнего проекта подряд.
fn witness(stage: &Stage) -> Vec<Arc<Event>> {
    let client = stage.desk.editor("witness");
    client.listen(&[Topic::Document]);
    let mut ear = stage.desk.session.ear(client.link).unwrap();
    let mut heard = Vec::new();
    let mut last = EventNumber(0);
    loop {
        let was_quiet = stage.is_quiet.load(Ordering::Acquire);
        let batch = client.hear();
        if let Some(gap) = batch.gap {
            assert!(gap.project.is_some(), "очередь не переполнялась: {gap:?}");
            heard.clear();
        }
        for event in batch.events {
            assert!(event.number > last, "событие повторилось");
            last = event.number;
            heard.push(event);
        }
        if was_quiet {
            return heard;
        }
        ear.wait_for_news(Duration::from_millis(5));
    }
}

/// Ведёт копию по событиям. Отвечает, сколько раз пришлось начинать заново.
fn follow(stage: &Stage) -> Mirror {
    let client = stage.desk.editor("mirror");
    let mut ear = stage.desk.session.ear(client.link).unwrap();
    let mut copy = Mirror::read(&client);
    client.listen_after(&[Topic::Document], Some(copy.up_to));
    loop {
        let was_quiet = stage.is_quiet.load(Ordering::Acquire);
        let batch = client.hear();
        if copy.follow(&client, &batch).is_err() {
            copy = Mirror::read(&client);
            client.listen_after(&[Topic::Document], Some(copy.up_to));
            continue;
        }
        if was_quiet {
            return copy;
        }
        ear.wait_for_news(Duration::from_millis(5));
    }
}

fn values_of(document: &Project, clips: &[String]) -> Values {
    let mut values = Values::new();
    for clip in clips {
        let id = clip.strip_prefix("clip:").unwrap().parse().unwrap();
        let style = document.clip(ClipId::from_value(id)).unwrap().style();
        values.insert(Cell::Opacity(clip.clone()), style.opacity);
        values.insert(Cell::Rotation(clip.clone()), style.rotation);
    }
    for marker in document.markers() {
        let frame = marker.at().as_secs_f64() * FRAMES_PER_SECOND;
        values.insert(Cell::Marker(frame.round() as u64), 1.0);
    }
    values
}

type Change = (Cell, Option<f32>, Option<f32>);

fn put(values: &mut Values, cell: &Cell, value: Option<f32>) -> Option<f32> {
    match value {
        Some(value) => values.insert(cell.clone(), value),
        None => values.remove(cell),
    }
}

/// Собирает монтаж заново: версии по порядку, а что в каждой, говорят обещания, а не ядро.
fn recount(start: Values, events: &[Arc<Event>], promises: &BTreeMap<u64, Promise>) -> Values {
    let mut values = start;
    let mut done: BTreeMap<OperationId, Vec<Change>> = BTreeMap::new();
    let mut last: Option<u64> = None;
    for event in events {
        let (revision, touched) = match &event.body {
            EventBody::Edited {
                revision, touched, ..
            }
            | EventBody::Undone {
                revision, touched, ..
            } => (revision.0, touched),
            _ => continue,
        };
        assert!(
            last.is_none_or(|last| revision == last + 1),
            "версия без события"
        );
        last = Some(revision);
        assert!(!touched.is_empty());
        let promise = promises.get(&revision);
        let promise = promise.unwrap_or_else(|| panic!("версию {revision} никто не заказывал"));
        let changes: Vec<Change> = match (promise, &event.body) {
            (Promise::Wrote(cells), EventBody::Edited { .. }) => {
                let cells = cells.iter();
                cells
                    .map(|(cell, new)| (cell.clone(), values.get(cell).copied(), Some(*new)))
                    .collect()
            }
            (Promise::Stepped, EventBody::Undone { undone, .. }) => {
                let changes = done[undone].iter();
                changes
                    .map(|(cell, before, after)| (cell.clone(), *after, *before))
                    .collect()
            }
            (promise, body) => panic!("обещали {promise:?}, а вышло {body:?}"),
        };
        for (cell, before, after) in &changes {
            let former = put(&mut values, cell, *after);
            assert_eq!(
                former, *before,
                "{cell:?}: версия {revision} сняла чужую работу"
            );
        }
        done.insert(event.operation.clone().unwrap(), changes);
    }
    values
}

#[test]
fn a_crowd_leaves_exactly_what_was_promised() {
    let mut settings = settings();
    settings.hub.clients.guests = 20;
    let desk = Desk::with(film(), settings, Arc::new(NothingHere));
    let clips: Vec<_> = clips(&desk.document())
        .into_iter()
        .take(SHARED_CLIPS)
        .collect();
    let stage = Stage {
        desk,
        clips,
        accepted: Mutex::default(),
        steps: AtomicU64::new(0),
        is_quiet: AtomicBool::new(false),
    };
    let (events, copy) = thread::scope(|threads| {
        let stage = &stage;
        let active = QuietAtTheEnd(stage);
        let witness = threads.spawn(|| witness(stage));
        let copy = threads.spawn(|| follow(stage));
        let guests = (0..CLIENTS).map(|at| {
            let name = format!("guest-{at}");
            let client = stage.desk.editor(&name);
            let guest = Guest {
                stage,
                last_revision: client.revision(),
                client,
                name,
                dice: Dice::new(at + 1),
                keys: 0,
                last_value: (at + 1) * 10_000,
            };
            threads.spawn(|| guest.work())
        });
        let guests: Vec<_> = guests.collect();
        work_in_the_window(stage);
        for guest in guests {
            guest.join().unwrap();
        }
        drop(active);
        (witness.join().unwrap(), copy.join().unwrap())
    });

    let desk = &stage.desk;
    let document = desk.document();
    let promises = stage.accepted.lock().unwrap();
    let versions = events.iter().filter(|event| {
        matches!(
            event.body,
            EventBody::Edited { .. } | EventBody::Undone { .. }
        )
    });
    let versions = versions.count() as u64;
    // Версия, с которой проект открыли в последний раз. Прежде неё — чужой мир.
    let first = desk.revision().0 - versions;
    let witness = desk.editor("late");
    let at = |revision| {
        let state = DocumentState::Confirmed;
        let read = witness.read_as(
            "project.get",
            serde_json::json!({}),
            state,
            Some(Revision(revision)),
        );
        read.err()
            .map(|refusal| refusal.reason.unwrap_or_default().into_string())
    };
    assert_ne!(at(first).as_deref(), Some(reasons::PROJECT_REPLACED));
    assert_eq!(at(first - 1).as_deref(), Some(reasons::PROJECT_REPLACED));

    let own = promises.range(first + 1..);
    assert_eq!(
        own.count() as u64,
        versions,
        "у каждой версии один заказчик"
    );
    let expected = recount(values_of(&film(), &stage.clips), &events, &promises);
    assert_eq!(values_of(&document, &stage.clips), expected);
    let kinds = [
        promises
            .values()
            .filter(|own| matches!(own, Promise::Wrote(_)))
            .count(),
        promises
            .values()
            .filter(|own| matches!(own, Promise::Stepped))
            .count(),
    ];
    assert!(
        kinds.iter().all(|count| *count > 50),
        "проверка пуста: {kinds:?}"
    );

    // Копия, которую вели только по событиям, равна документу.
    assert_eq!(copy.revision, desk.revision());
    assert_eq!(copy.objects, Mirror::read(&desk.editor("reader")).objects);

    // И всё это ложится в файл и открывается из него равным.
    let begin = desk
        .host
        .begin_save(SaveTarget::OwnFile, Cause::kernel())
        .unwrap();
    let written = encode(&*begin.snapshot).unwrap();
    assert!(desk.host.complete_save(begin.ticket, SystemTime::now()));
    assert_eq!(*begin.snapshot, document);
    desk.host.open(opened(decode(&written).unwrap())).unwrap();
    assert_eq!(desk.document(), document);
}
