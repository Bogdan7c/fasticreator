//! Вид окна в файле: рядом с документом, а не в нём.
use crate::{
    model::{
        fixtures::FixtureId,
        window_view::{PreviewQuality, WindowView},
    },
    project_file::{AtomicProjectWriter, ProjectRecord, encode, load_document, save_document},
    test_support::{TempDir, fixture_project},
};
use serde_json::Value;

const DRAFT: WindowView = WindowView {
    preview_quality: PreviewQuality::Draft,
};

/// Документ один и тот же, как бы на него ни смотрели, а вид открывается прежним.
#[test]
fn the_view_comes_back_beside_the_document() {
    let directory = TempDir::new("window-view");
    let path = directory.file("film.fcreator");
    let document = fixture_project(FixtureId::Demo);
    let record = ProjectRecord::of_project(&document, None);
    save_document(record.seen_as(DRAFT), &path, &AtomicProjectWriter).unwrap();
    let loaded = load_document(&path).unwrap();
    assert_eq!((loaded.document, loaded.view), (document.clone(), DRAFT));

    let parts = |bytes: Vec<u8>| -> (Value, Value) {
        let mut file: Value = serde_json::from_slice(&bytes).unwrap();
        let view = file["view"].take();
        (file["project"].take(), view)
    };
    let (project, view) = parts(encode(record.seen_as(DRAFT)).unwrap());
    let (usual_project, usual_view) = parts(encode(record).unwrap());
    assert_eq!(project, usual_project);
    assert_eq!(view["preview_quality"], "draft");
    assert_eq!(usual_view, Value::Null, "обычный вид места не занимает");
}

/// До версии 51 качество лежало среди настроек проекта. Такой файл открывается так же, как раньше.
#[test]
fn an_older_file_keeps_its_preview_quality() {
    let directory = TempDir::new("older-window-view");
    let path = directory.file("old.fcut");
    let document = fixture_project(FixtureId::Demo);
    let mut file: Value = serde_json::from_slice(&encode(&document).unwrap()).unwrap();
    file["version"] = 50.into();
    for (written, expected) in [("draft", DRAFT), ("full", WindowView::USUAL)] {
        file["project"]["settings"]["preview_quality"] = written.into();
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        let loaded = load_document(&path).unwrap();
        assert_eq!(loaded.view, expected);
        assert_eq!(loaded.document, document);
    }
}
