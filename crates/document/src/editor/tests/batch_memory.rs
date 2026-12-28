//! Что пакет помнит о своих командах: по этому его подписывают, спрашивают права и отвечают об отказе.
use super::{pairs::scene, *};
use crate::{
    editor::{Basis, Batch},
    model::{
        knowledge::Knowledge,
        project::{GapPolicy, LinkPolicy, Place},
    },
};

fn delete(clip: u64) -> EditorCommand {
    EditorCommand::DeleteClips {
        clips: vec![ClipId::from_value(clip)],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    }
}

fn batch(document: &Project) -> Batch {
    let knowledge = Knowledge::default();
    Batch::over(document, Place::MAIN, Basis::AsShown(&knowledge)).unwrap()
}

/// Тот, кто собирает пакет, велел запоминать заново. Прошедшее всё равно на месте: мимо проверки прав он не пройдёт.
#[test]
fn a_batch_does_not_forget_its_commands() {
    let mut batch = batch(&scene().document);
    batch.keep_commands();
    let marks = [1.0, 2.0].map(|at| EditorCommand::AddMarker { at: seconds(at) });
    batch.take(marks[0].clone()).unwrap();
    batch.keep_commands();
    batch.take(marks[1].clone()).unwrap();
    assert_eq!(batch.commands(), marks);
    assert_eq!(batch.commands(), marks, "прочитать — не забрать");
}

/// Команда, на которой пакет споткнулся, не прошла, но её помнят вместе с причиной. Собиратель попробовал другую — спотыкаться
/// больше не на чем.
#[test]
fn a_batch_names_the_command_it_stumbled_over() {
    let mut batch = batch(&scene().document);
    let mark = EditorCommand::AddMarker { at: seconds(1.0) };
    batch.keep_commands();
    batch.take(mark.clone()).unwrap();
    assert!(batch.stumbled().is_none());
    let cause = batch.take(delete(999)).unwrap_err();
    let (command, told) = batch.stumbled().unwrap();
    assert_eq!((command, told), (&delete(999), &cause));
    assert_eq!(batch.commands(), std::slice::from_ref(&mark));
    batch
        .take(EditorCommand::AddMarker { at: seconds(2.0) })
        .unwrap();
    assert!(batch.stumbled().is_none());
}
