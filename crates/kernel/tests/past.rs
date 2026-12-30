//! Проект, каким он был на миг беды: о ней узнают позже, и за это время его могли поправить или заменить другим.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::desk::{Desk, clips, everything, fade, film, moment, opened};
use document::model::project::Project;

fn opacity(document: &Project) -> f64 {
    let clip = document.tracks()[0].clips()[0].id();
    f64::from(document.clip(clip).unwrap().style().opacity)
}

#[test]
fn the_document_of_a_past_moment_does_not_have_later_edits() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clip = clips(&desk.document())[0].clone();
    let first = desk.revision();
    desk.clock.pass(10);
    ann.send("one", vec![fade(&clip, 50.0)]).unwrap();
    let second = desk.revision();
    desk.clock.pass(2);
    ann.send("two", vec![fade(&clip, 25.0)]).unwrap();
    desk.clock.pass(2);
    let then = |ago| desk.host.whole_ago(moment(ago));
    let shown = |ago| {
        let past = then(ago);
        assert!(past.is_exact);
        (past.revision, opacity(&past.whole.document))
    };
    assert_eq!(shown(0), (desk.revision(), 25.0));
    assert_eq!(shown(2), (desk.revision(), 25.0));
    assert_eq!(shown(3), (second, 50.0));
    assert_eq!(shown(5), (first, 100.0));
}

#[test]
fn a_forgotten_moment_is_replaced_by_the_present_and_said_so() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clip = clips(&desk.document())[0].clone();
    for (number, share) in [80.0, 60.0, 40.0].into_iter().enumerate() {
        desk.clock.pass(10);
        ann.send(&number.to_string(), vec![fade(&clip, share)])
            .unwrap();
    }
    // Две последние версии ещё помнят: прошлая стояла к началу последних секунд.
    let past = desk.host.whole_ago(moment(5));
    assert!(past.is_exact);
    assert_eq!(opacity(&past.whole.document), 60.0);
    let past = desk.host.whole_ago(moment(15));
    assert!(!past.is_exact);
    assert_eq!(opacity(&past.whole.document), 40.0);
}

/// Окну без гостей прежние версии не нужны, а разбирающему беду — нужны и у него.
#[test]
fn the_window_alone_remembers_the_last_seconds_too() {
    let desk = Desk::new();
    let window = desk.owner();
    let clip = clips(&desk.document())[0].clone();
    window.send("one", vec![fade(&clip, 50.0)]).unwrap();
    desk.clock.pass(1);
    window.send("two", vec![fade(&clip, 25.0)]).unwrap();
    desk.clock.pass(1);
    let past = desk.host.whole_ago(moment(1) + moment(1) / 2);
    assert!(past.is_exact);
    assert_eq!(opacity(&past.whole.document), 50.0);
}

#[test]
fn every_branch_stands_at_its_own_version_of_that_moment() {
    let desk = Desk::new();
    let ann = desk.join("ann", everything());
    let clip = clips(&desk.document())[0].clone();
    let grown = ann.make("grow", "second").unwrap().id;
    desk.clock.pass(10);
    ann.send("main", vec![fade(&clip, 50.0)]).unwrap();
    let past = desk.host.whole_ago(moment(1));
    assert_eq!(opacity(&past.whole.document), 100.0);
    assert_eq!(past.whole.variants.list[0].id, grown.0);
    let now = desk.host.whole_ago(moment(0));
    assert_eq!(opacity(&now.whole.document), 50.0);
    assert_eq!(opacity(&now.whole.variants.list[0].document), 100.0);
    // Другой проект прежним не притворяется.
    desk.host.open(opened(film())).unwrap();
    assert!(desk.host.whole_ago(moment(0)).is_exact);
    assert!(!desk.host.whole_ago(moment(1)).is_exact);
}
