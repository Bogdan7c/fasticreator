//! Снимки в началах веток держат вместе с историей: предел у прошлого один, а с забытой правкой уходит и её снимок.
use super::*;
use crate::session::variants::{ACCEPT, MAKE};
use protocol::Action;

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
        seen: EventNumber(0),
    };
    match table.ask(table.window, Request::Act(action)) {
        ServerMessage::Done { output, .. } => output,
        other => panic!("{key}: {other:?}"),
    }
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
            json!({ "from": made }),
        );
        table.host.tick();
        let (kept, known, size) = table.session.within(|inside, _| {
            let main = &inside.branches.main().editor;
            let grown = inside.branches.grown(made).unwrap();
            (
                grown.base.passages_kept(),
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

/// Веток в проекте сотни, и открывают его всё равно под одним коротким входом: документов там не обходят.
#[test]
fn hundreds_of_branches_are_planted_without_a_walk() {
    let table = Table::small();
    let whole = table.host.whole();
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
