//! Снимки в началах веток держат вместе с историей: предел у прошлого один, а с забытой правкой уходит и её снимок.
use super::*;
use crate::session::variants::{ACCEPT, MAKE};
use document::model::ids::ClipId;
use protocol::{Action, ObjectId};

/// Столько памяти у прошлого всего проекта. Половина его — главной ветки.
const BUDGET: usize = 1 << 18;
/// Строка титра: каждая правка приносит ещё одну такую.
const LETTERS: usize = 8_000;
const ROUNDS: usize = 40;

fn act(table: &Table, key: &str, action: &str, input: serde_json::Value) -> serde_json::Value {
    let action = Action {
        operation: operation(key),
        action: action.to_owned(),
        input,
        seen: Some(EventNumber(0)),
    };
    match table.ask(table.window, Request::Act(action)) {
        ServerMessage::Done { output, .. } => output,
        other => panic!("{key}: {other:?}"),
    }
}

/// Принять всё из ветки в той версии, в какой она сейчас.
fn all_of(table: &Table, made: VariantId) -> serde_json::Value {
    let at = table.session.within(|inside, _| inside.revision(made));
    json!({ "from": made, "at": at.unwrap() })
}

/// Главная ветка держит переходов столько, сколько правок ещё помнит, и вместе с ними укладывается в предел.
#[test]
fn accepted_work_is_paid_for_from_the_budget_of_the_past() {
    let limits = HistoryLimits {
        bytes: BUDGET,
        ..HistoryLimits::default()
    };
    let table = Table::new(FixtureId::MixedMedia, limits, Arc::new(NothingHere));
    let document = table.document();
    let mut clips = document.tracks().iter().flat_map(|track| track.clips());
    let title = clips
        .find(|clip| clip.text_presentation().is_some())
        .unwrap();
    let title = format!("clip:{}", title.id().value());
    act(&table, "make", MAKE, json!({ "name": "bright" }));
    let made = VariantId(2);
    let mut most = 0;
    for round in 0..ROUNDS {
        let words = char::from(b'a' + (round % 26) as u8)
            .to_string()
            .repeat(LETTERS);
        let command = Command {
            op: "title.write".to_owned(),
            input: json!({ "clip": title, "text": words }),
            created_as: None,
        };
        let revision = table
            .session
            .within(|inside, _| inside.revision(made).unwrap());
        let edit = Edit {
            place: Place::root(made),
            ..edit(&format!("write {round}"), revision, vec![command])
        };
        let done = table.ask(table.window, Request::Edit(edit));
        assert!(matches!(done, ServerMessage::Receipt { .. }), "{done:?}");
        act(
            &table,
            &format!("accept {round}"),
            ACCEPT,
            all_of(&table, made),
        );
        table.host.tick();
        let (kept, known, size) = table.session.within(|inside, _| {
            let main = &inside.branches.main().editor;
            let grown = inside.branches.grown(made).unwrap();
            (
                grown.base.steps_kept(),
                main.past().count(),
                main.history_size(),
            )
        });
        assert!(size.bytes <= BUDGET / 2, "круг {round}: {}", size.bytes);
        assert!(kept <= known, "круг {round}: {kept} из {known}");
        most = most.max(kept);
    }
    assert!((2..ROUNDS / 2).contains(&most), "держали {most}");
}

fn write(table: &Table, key: &str, variant: VariantId, command: Command) {
    let revision = table.session.within(|inside, _| inside.revision(variant));
    let edit = Edit {
        place: Place::root(variant),
        ..edit(key, revision.unwrap(), vec![command])
    };
    let done = table.ask(table.window, Request::Edit(edit));
    assert!(matches!(done, ServerMessage::Receipt { .. }), "{done:?}");
}

/// Отменяет и возвращает последнее своё в главной ветке.
fn undo_and_redo(table: &Table, link: Link, key: &str) {
    let variant = VariantId::MAIN;
    let expected = table.host.revision();
    let undo = Request::Undo {
        operation: operation(&format!("undo {key}")),
        variant,
        expected,
    };
    let done = table.ask(link, undo);
    assert!(matches!(done, ServerMessage::Receipt { .. }), "{done:?}");
    let redo = Request::Redo {
        operation: operation(&format!("redo {key}")),
        variant,
        expected: table.host.revision(),
    };
    let done = table.ask(link, redo);
    assert!(matches!(done, ServerMessage::Receipt { .. }), "{done:?}");
    table.host.tick();
}

/// Две работы приняли двое, и один без конца отменяет и возвращает своё. Снимков от этого больше не становится, и прошлое не
/// тяжелеет: иначе история начала бы забывать правки раньше срока.
#[test]
fn undoing_and_redoing_an_acceptance_costs_nothing() {
    let limits = HistoryLimits {
        states: NonZeroUsize::new(8).unwrap(),
        ..HistoryLimits::default()
    };
    for is_last in [true, false] {
        let table = Table::new(FixtureId::MixedMedia, limits, Arc::new(NothingHere));
        let ann = table.join("ann");
        let clips = table.clips();
        act(&table, "make", MAKE, json!({ "name": "bright" }));
        let made = VariantId(2);
        let hands = if is_last {
            [ann, table.window]
        } else {
            [table.window, ann]
        };
        for (at, link) in hands.into_iter().enumerate() {
            write(&table, &format!("fade {at}"), made, fade(&clips[at], 40.0));
            let accept = Action {
                operation: operation(&format!("accept {at}")),
                action: ACCEPT.to_owned(),
                input: all_of(&table, made),
                seen: Some(EventNumber(0)),
            };
            let done = table.ask(link, Request::Act(accept));
            assert!(matches!(done, ServerMessage::Done { .. }), "{done:?}");
        }
        let size = || {
            table.session.within(|inside, _| {
                let main = &inside.branches.main().editor;
                (main.past().count(), main.history_size().bytes)
            })
        };
        // Помнит прошлое и версии документа, а каждый круг приносит ещё две. Дальше прежние уходят, и вес стоит на месте.
        for round in 0..limits.states.get() {
            undo_and_redo(&table, table.window, &format!("early {round}"));
        }
        let settled = size();
        for round in 0..100 {
            undo_and_redo(&table, table.window, &format!("{round}"));
            assert_eq!(size(), settled, "круг {round}, последней: {is_last}");
        }
    }
}

/// Принял один и замолчал, а другой принимает без конца. Своё первый ещё может снять, поэтому поздние приёмы помнят, хотя история их уже
/// забыла. Снял — в начале остаётся всё, что принесли остальные. Забыли и его — помнить больше нечего.
#[test]
fn forgotten_acceptances_wait_for_the_old_one_before_them() {
    let limits = HistoryLimits {
        states: NonZeroUsize::new(4).unwrap(),
        ..HistoryLimits::default()
    };
    let table = Table::new(FixtureId::MixedMedia, limits, Arc::new(NothingHere));
    let ann = table.join("ann");
    let clips = table.clips();
    let was = opacity_in(&table.document(), &clips[0]);
    act(&table, "make", MAKE, json!({ "name": "bright" }));
    let made = VariantId(2);
    let accept = |link, key: &str| {
        let accept = Action {
            operation: operation(key),
            action: ACCEPT.to_owned(),
            input: all_of(&table, made),
            seen: Some(EventNumber(0)),
        };
        let done = table.ask(link, Request::Act(accept));
        assert!(matches!(done, ServerMessage::Done { .. }), "{done:?}");
        table.host.tick();
    };
    write(&table, "ann's", made, fade(&clips[0], 40.0));
    accept(ann, "ann's work");
    for round in 1..=ROUNDS {
        let value = round as f64;
        write(&table, &format!("{round}"), made, fade(&clips[1], value));
        accept(table.window, &format!("accept {round}"));
    }
    let kept = || {
        table.session.within(|inside, _| {
            let grown = inside.branches.grown(made).unwrap();
            grown.base.steps_kept()
        })
    };
    assert_eq!(kept(), 1 + ROUNDS);
    let undo = Request::Undo {
        operation: operation("ann changes her mind"),
        variant: VariantId::MAIN,
        expected: table.host.revision(),
    };
    let done = table.ask(ann, undo);
    assert!(matches!(done, ServerMessage::Receipt { .. }), "{done:?}");
    let base = table.session.within(|inside, _| {
        let grown = inside.branches.grown(made).unwrap();
        grown.base.document().clone()
    });
    assert_eq!(opacity_in(&base, &clips[0]), was);
    assert_eq!(opacity_in(&base, &clips[1]), ROUNDS as f32);
    // Она взялась за другое, и её приём тоже забыли.
    for at in 0..limits.states.get() {
        let mark = Command {
            op: "marker.add".to_owned(),
            input: json!({ "at": format!("{at}s") }),
            created_as: None,
        };
        let edit = edit(&format!("mark {at}"), table.host.revision(), vec![mark]);
        let done = table.ask(ann, Request::Edit(edit));
        assert!(matches!(done, ServerMessage::Receipt { .. }), "{done:?}");
        table.host.tick();
    }
    assert!(kept() < limits.states.get(), "{}", kept());
}

fn opacity_in(document: &Project, clip: &str) -> f32 {
    let Ok(ObjectId::Clip(id)) = clip.parse() else {
        panic!("это клип: {clip}");
    };
    let clip = document.clip(ClipId::from_value(id)).unwrap();
    clip.style().opacity
}

/// Веток в проекте сотни, и открывают его всё равно под одним коротким входом: документов там не обходят.
#[test]
fn hundreds_of_branches_are_planted_without_a_walk() {
    let table = Table::small();
    let (whole, _) = table.host.work();
    let list = (2..500).map(|id| document::project_file::SavedVariant {
        id,
        name: format!("Try {id}"),
        parent: id - 1,
        made_by: None,
        base: whole.document.clone(),
        document: whole.document.clone(),
    });
    let opened = Opened {
        variants: document::project_file::Variants {
            shown: 1,
            next: 500,
            list: list.collect(),
        },
        ..Opened::new(whole.document.clone())
    };
    table.host.open(opened).unwrap();
    let count = table.session.within(|inside, _| inside.branches.count());
    assert_eq!(count, 498);
}
