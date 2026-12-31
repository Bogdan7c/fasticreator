//! Под замком — только указатели, сверки и публикация. По времени этого не поймать: оно зависит от машины. Поэтому считают
//! обходы документа, и на большом монтаже их внутри не бывает ни одного.
use super::*;
use document::editor::{Direction, EditorCommand, SaveTarget};
use document::model::{ids::ClipId, project::LinkPolicy};
use protocol::{
    Ask, DocumentState, GestureId, GestureStep, Read, Subscribe, Topic, Unit, VariantId,
};
use std::{sync::Mutex, time::SystemTime};

/// Три тысячи клипов, восемь клиентов, полная история, жесты поверх чужих правок, споры, чтения, отмены, сохранение, уход
/// чужих и другой проект — всё, что сессия умеет, хотя бы по разу. Каждый вход под замок сам проверил, что документа внутри
/// не обходили.
#[test]
fn nothing_long_happens_under_the_lock() {
    let history = HistoryLimits {
        states: NonZeroUsize::new(8).unwrap(),
        ..HistoryLimits::default()
    };
    let table = Table::new(FixtureId::ManyClips, history, Arc::new(NothingHere));
    let clips = table.clips();
    assert!(clips.len() > 3000);
    let links: Vec<Link> = (0..8)
        .map(|at| table.join(&format!("client-{at}")))
        .collect();
    for link in &links {
        let topics = vec![Topic::Document, Topic::Clients];
        table.ask(
            *link,
            Request::Subscribe(Subscribe {
                topics,
                after: None,
            }),
        );
    }
    let first = table.host.revision();
    let mut done = [0; 4];
    for turn in 0..160_usize {
        let link = links[turn % links.len()];
        let back = (turn % 5) as u64;
        let stale = Revision(table.host.revision().0.saturating_sub(back).max(first.0));
        // Соседи по очереди правят один клип: часть правок спорит.
        let clip = &clips[turn / 3 % 40];
        let mut own = edit(
            &format!("edit-{turn}"),
            stale,
            vec![fade(clip, (turn % 90) as f64)],
        );
        own.reads = vec![Unit {
            object: clips[turn % 40].parse().unwrap(),
            place: Place::root(VariantId::MAIN),
            part: Some("fades".to_owned()),
        }];
        match table.ask(link, Request::Edit(own)) {
            ServerMessage::Receipt { .. } => done[0] += 1,
            ServerMessage::Refused { refusal, .. } => {
                assert!(!refusal.conflicts.is_empty(), "{refusal:?}");
                done[1] += 1;
            }
            other => panic!("{other:?}"),
        }
        if turn % 6 == 2 {
            let step = |operation| Request::Undo {
                operation,
                variant: VariantId::MAIN,
                expected: table.host.revision(),
            };
            let answer = table.ask(link, step(operation(&format!("undo-{turn}"))));
            done[2] += usize::from(matches!(answer, ServerMessage::Receipt { .. }));
        }
        table.session.read_events(link, usize::MAX).unwrap();
    }
    for (at, link) in links.iter().enumerate() {
        let gesture = GestureId(1);
        let step = |step| table.ask(*link, Request::Gesture(step));
        step(GestureStep::Begin {
            gesture,
            expected: table.host.revision(),
            place: Place::root(VariantId::MAIN),
        });
        let commands = vec![fade(&clips[100 + at], 5.0)];
        let shown = step(GestureStep::Show {
            gesture,
            number: 1,
            commands,
        });
        assert!(matches!(shown, ServerMessage::Preview { .. }), "{shown:?}");
    }
    // Правка окна меняет те самые клипы, что под рукой, и все восемь жестов надо показать заново.
    let held = clips[100..100 + links.len()].iter();
    let held = held.map(|clip| clip.strip_prefix("clip:").unwrap().parse().unwrap());
    let held: Vec<ClipId> = held.map(ClipId::from_value).collect();
    table
        .session
        .run(table.window, &Package::default(), |batch| {
            batch
                .run(EditorCommand::SetClipsEnabled {
                    clips: held.clone(),
                    enabled: false,
                    links: LinkPolicy::IgnoreLinks,
                })
                .map(drop)
        })
        .unwrap();
    for link in &links {
        let commit = |number, key: &str| {
            let step = GestureStep::Commit {
                gesture: GestureId(1),
                number,
                operation: operation(key),
            };
            table.ask(*link, Request::Gesture(step))
        };
        // Под рукой чужая правка: первый ответ показывает новую пробу, второй её подтверждает.
        let recounted = commit(1, "commit");
        assert!(
            matches!(recounted, ServerMessage::Refused { .. }),
            "{recounted:?}"
        );
        let committed = commit(1, "commit again");
        done[3] += usize::from(matches!(committed, ServerMessage::Receipt { .. }));
    }
    assert!(done.iter().all(|count| *count > 0), "{done:?}");

    let begin = table
        .host
        .begin_save(SaveTarget::OwnFile, Cause::kernel())
        .unwrap();
    table
        .session
        .apply(
            table.window,
            Default::default(),
            EditorCommand::AddMarker {
                at: document::model::time::Time::from_ticks(35_280_000),
            },
        )
        .unwrap();
    assert!(
        table
            .host
            .complete_save(begin.ticket, SystemTime::UNIX_EPOCH)
    );
    for state in [
        DocumentState::Saved,
        DocumentState::Confirmed,
        DocumentState::WithMyPreview,
    ] {
        let read = Read {
            query: "clip.list".to_owned(),
            input: json!({}),
            place: Place::root(VariantId::MAIN),
            state,
            at: None,
            page: None,
        };
        let page = table.ask(links[0], Request::Read(read));
        assert!(matches!(page, ServerMessage::Page { .. }), "{page:?}");
    }
    let ask = Ask {
        place: Place::root(VariantId::MAIN),
        operations: vec!["clip.delete".to_owned()],
        objects: vec![clips[0].parse().unwrap()],
        at: None,
    };
    table.ask(links[0], Request::Availability(ask));
    table.ask(links[0], Request::Situation);
    for link in &links[1..] {
        table.session.disconnect(*link);
    }
    table.host.tick();
    table.host.open(opened(FixtureId::ManyClips)).unwrap();
    table
        .session
        .apply(
            table.window,
            Default::default(),
            EditorCommand::AddMarker {
                at: document::model::time::Time::from_ticks(35_280_000),
            },
        )
        .unwrap();
    table.session.undo(table.window).unwrap();
    let step = table.session.within(|inside, _| {
        let author = inside.author_of(table.window).unwrap();
        inside
            .branches
            .main()
            .editor
            .can_step(author, Direction::Forward)
    });
    assert!(step, "повтор на месте");
}

/// Проверка выше чего-то стоит, только если обход внутри и правда замечают.
#[test]
#[should_panic(expected = "под замком обошли документ")]
fn a_walk_under_the_lock_is_noticed() {
    let table = Table::small();
    table.session.within(|inside, _| {
        let document = inside.branches.main().editor.confirmed_document();
        document.touched_since(document)
    });
}

/// Чужое, которое, уходя, берётся за замок того, кто спросил.
struct Grabby(Arc<Mutex<u32>>);

impl Drop for Grabby {
    fn drop(&mut self) {
        // Ждать здесь значило бы зависнуть навсегда; `try_lock` превращает зависание в число.
        if let Ok(mut taken) = self.0.try_lock() {
            *taken += 1;
        }
    }
}

/// О прошлом спрашивают посреди прохода рекордера, под его замком. Ничего чужого сессия при этом не отпускает: иначе оно могло бы
/// позвать рекордер и ждать его вечно. Отпустит следующий обычный вход.
#[test]
fn a_look_at_the_past_frees_nothing_that_is_not_its_own() {
    let history = HistoryLimits::default();
    let table = Table::new(FixtureId::ManyClips, history, Arc::new(NothingHere));
    let recorder = Arc::new(Mutex::new(0));
    let left = Grabby(Arc::clone(&recorder));
    table.session.0.lock.enter().spent.leave(left);
    let held = recorder.lock().unwrap();
    let past = table.host.whole_ago(Duration::ZERO);
    assert!(past.is_exact);
    assert_eq!(
        Arc::strong_count(&recorder),
        2,
        "чужое отпустили под замком"
    );
    drop(held);
    table.host.revision();
    assert_eq!(Arc::strong_count(&recorder), 1);
    assert_eq!(*recorder.lock().unwrap(), 1);
}
