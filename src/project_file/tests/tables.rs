//! Таблицы в файле проекта.
use crate::model::{
    project::{Project, TableEdit},
    table::{TableFile, TableSpec},
};
use crate::project_file::{LoadError, read::decode, write::encode};
use sheets::{DecimalMark, read_cells};

#[test]
fn a_table_comes_back_with_its_file() {
    let mut project = Project::new(Default::default());
    let own = TableSpec {
        name: "Cities".to_owned(),
        sheet: read_cells("City\tPeople\nKyiv\t2 950 000\nОдеса\t").unwrap(),
        ..TableSpec::default()
    };
    let from_file = TableSpec {
        file: Some(TableFile {
            path: "/data/cities.csv".to_owned(),
            is_followed: true,
        }),
        mark: Some(DecimalMark::Comma),
        ..own.clone()
    };
    project.edit_table(TableEdit::Add(own)).unwrap();
    project.edit_table(TableEdit::Add(from_file)).unwrap();
    let names: Vec<_> = project.tables().iter().map(|table| table.name()).collect();
    assert_eq!(names, ["Cities", "Cities 2"]);

    let bytes = encode(&project).unwrap();
    assert_eq!(decode(&bytes).unwrap(), project);

    // Повторённое имя колонки — след правки файла руками.
    let text = String::from_utf8(bytes).unwrap();
    let broken = text.replace("\"People\"", "\"City\"");
    assert_ne!(broken, text);
    assert!(matches!(
        decode(broken.as_bytes()),
        Err(LoadError::BrokenTable)
    ));
}
