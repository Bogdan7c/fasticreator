//! Откуда редактор считает версии. Начало задаёт тот, кто его завёл: со случайным версия прошлого запуска здесь не годится.
use super::seconds;
use crate::{
    editor::{Author, DocumentOrigin, DocumentRevision, EditorCommand, EditorController},
    model::project::{Place, Project},
    model::settings::ProjectSettings,
};

#[test]
fn versions_are_counted_from_the_given_one() {
    let blank = || Project::new(ProjectSettings::default());
    let first = DocumentRevision::numbered(100);
    let mut editor = EditorController::new(blank()).counting_revisions_from(first);
    assert_eq!(editor.revision(), first);
    assert_eq!(editor.oldest_revision(), first);
    let marker = EditorCommand::AddMarker { at: seconds(1.0) };
    editor.apply(Place::MAIN, marker).unwrap();
    assert_eq!(editor.revision().value(), 101);
    // Другой документ счёта не начинает заново.
    editor.replace_document(blank(), DocumentOrigin::New);
    assert_eq!(editor.revision().value(), 102);
    // Версии до начала здесь не было, и править от неё не дают.
    let former = DocumentRevision::numbered(2);
    assert!(editor.standpoint(Author::OWNER, former).is_none());
    assert!(
        editor
            .standpoint(Author::OWNER, editor.revision())
            .is_some()
    );
    // Без названного начала всё по-прежнему: свежий документ стоит на начальной версии.
    assert_eq!(
        EditorController::new(blank()).revision(),
        DocumentRevision::INITIAL
    );
}
