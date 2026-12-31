//! Проект, каким он был на миг беды: о ней узнают позже, и за это время его могли поправить или заменить другим.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::desk::{Desk, clips, everything, fade, film, moment, opened};
use document::{
    model::project::Project,
    project_file::{ProjectRecord, encode, load_document},
};
use kernel::Past;
use protocol::VariantId;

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

/// Состав веток берут того же мига. Заведённой после беды в нём нет, а убранная после неё — есть, и с тем документом, который в ней
/// тогда стоял.
#[test]
fn the_branches_are_those_of_that_moment() {
    let desk = Desk::new();
    let window = desk.owner();
    let ann = desk.join("ann", everything());
    let clip = clips(&desk.document())[0].clone();
    desk.clock.pass(2);
    let doomed = ann.make("one", "doomed").unwrap().id;
    window.choose("look", doomed).unwrap();
    desk.clock.pass(1);
    ann.send_in(doomed, "faded", vec![fade(&clip, 50.0)])
        .unwrap();
    desk.clock.pass(1);
    // Беда случилась в этот миг.
    desk.clock.pass(1);
    ann.send_in(doomed, "later", vec![fade(&clip, 25.0)])
        .unwrap();
    desk.clock.pass(1);
    window.choose("back", VariantId::MAIN).unwrap();
    ann.drop_branch("gone", doomed).unwrap();
    let late = ann.make("two", "late").unwrap().id;
    desk.clock.pass(1);

    let names = |past: &Past| -> Vec<_> {
        let list = past.whole.variants.list.iter();
        list.map(|own| (own.id, own.name.clone())).collect()
    };
    let past = desk.host.whole_ago(moment(3));
    assert!(past.is_exact);
    assert_eq!(names(&past), [(doomed.0, "doomed".to_owned())]);
    assert_eq!(opacity(&past.whole.variants.list[0].document), 50.0);
    assert_eq!(past.whole.variants.shown, doomed.0);
    assert_eq!(opacity(&past.whole.document), 100.0);
    // Такой состав читается из файла, как и всякий другой.
    let record = ProjectRecord::of_project(&past.whole.document, None);
    let written = encode(record.with_variants(&past.whole.variants)).unwrap();
    let file = std::env::temp_dir().join(format!("kernel-past-{}.fcreator", std::process::id()));
    std::fs::write(&file, written).unwrap();
    let read = load_document(&file);
    std::fs::remove_file(&file).unwrap();
    assert_eq!(read.unwrap().variants, past.whole.variants);

    let now = desk.host.whole_ago(moment(0));
    assert_eq!(names(&now), [(late.0, "late".to_owned())]);
    assert_eq!(now.whole.variants.shown, VariantId::MAIN.0);
    // До появления первой ветки веток не было.
    assert_eq!(names(&desk.host.whole_ago(moment(6))), []);

    // Давно убранную забывают, и об этом сказано.
    desk.clock.pass(20);
    // Главная ветка с тех пор не менялась: неточным миг делает одна забытая ветка.
    ann.send_in(late, "edit", vec![fade(&clip, 80.0)]).unwrap();
    let past = desk.host.whole_ago(moment(23));
    assert!(!past.is_exact && names(&past).is_empty(), "{past:?}");
}
