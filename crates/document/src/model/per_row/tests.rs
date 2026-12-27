use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    project::{Project, TableEdit},
    table::TableSpec,
};
use property::description;
use std::collections::BTreeMap;

fn table(text: &str) -> Table {
    let spec = TableSpec {
        name: "Cities".to_owned(),
        sheet: sheets::read_cells(text).unwrap().sheet,
        ..TableSpec::default()
    };
    let mut project = Project::new(Default::default());
    project
        .edit_table(TableEdit::Add(spec), &Knowledge::default())
        .unwrap();
    let table = project.tables().iter().next().unwrap();
    table.clone()
}

fn knob(name: &str, home: OutsideValue) -> FaceKnob {
    FaceKnob {
        id: Id::new(&name.to_lowercase().replace(' ', "-")).unwrap(),
        name: name.to_owned(),
        home,
        knob: None,
    }
}

fn words(name: &str, home: &str) -> FaceKnob {
    knob(name, OutsideValue::Words(home.to_owned()))
}

fn number(name: &str) -> FaceKnob {
    let text = "[[knob]]\nid = \"size\"\nname = \"Size\"\nabout = \"-\"\ntype = \"float\"\ndefault = 1\nslider = [0, 10]\nlimits = [0, 10]\nstep = 1\n";
    let described = description::read_list(text).unwrap().remove(0);
    FaceKnob {
        knob: Some(described),
        ..knob(name, OutsideValue::Knob(KnobValue::Number(1.0)))
    }
}

const CITIES: &str = "Photo\tCity\tPeople\nkyiv.jpg\tKyiv\t2\nlviv.jpg\tLviv\tmany\nx.jpg\t\t7";

#[test]
fn columns_find_their_knobs() {
    let table = table(CITIES);
    let picture = knob("Media", OutsideValue::Picture(MediaId::from_value(3)));
    let face = [picture, words("Text 2", "lviv"), number("people")];
    let columns = |chosen: &BTreeMap<Id, Option<String>>| {
        let fields = matched_columns(&face, &table, chosen);
        fields.iter().map(|field| field.column).collect::<Vec<_>>()
    };
    // Картинка — по именам файлов, текст — по слову из строки, число — по имени.
    assert_eq!(columns(&BTreeMap::new()), [Some(0), Some(1), Some(2)]);
    // Выбор человека сильнее, «как есть» — тоже выбор.
    let chosen = BTreeMap::from([(face[1].id, None), (face[2].id, Some("City".to_owned()))]);
    assert_eq!(columns(&chosen), [Some(0), None, Some(1)]);
    // Колонку убрали из таблицы: ручка остаётся без неё, а не берёт чужую.
    let lost = BTreeMap::from([(face[1].id, Some("Town".to_owned()))]);
    assert_eq!(columns(&lost)[1], None);
}

#[test]
fn a_row_tells_what_is_wrong_with_it() {
    let table = table(CITIES);
    let picture = knob("Media", OutsideValue::Picture(MediaId::from_value(3)));
    let face = [picture, words("City", ""), number("People")];
    let fields = matched_columns(&face, &table, &BTreeMap::new());
    let find = |name: &str| match name {
        "kyiv.jpg" => FoundPicture::InLibrary(MediaId::from_value(9)),
        "lviv.jpg" => FoundPicture::OnDisk("/photos/lviv.jpg".into()),
        _ => FoundPicture::Missing,
    };
    let kyiv = fill_row(&fields, &table, 0, &find);
    assert!(kyiv.is_ready() && kyiv.troubles.is_empty());
    assert_eq!(kyiv.values.len(), 3);
    let lviv = fill_row(&fields, &table, 1, &find);
    assert!(!lviv.is_ready());
    assert_eq!(lviv.troubles.len(), 2, "{:?}", lviv.troubles);
    let nameless = fill_row(&fields, &table, 2, &find);
    let missing = Trouble::PictureMissing {
        file: "x.jpg".to_owned(),
    };
    assert!(nameless.troubles.contains(&missing));
    // Пустой текст стирает слова примера: чужой город на картинке был бы враньём.
    let empty = OutsideValue::Words(String::new());
    assert!(nameless.values.contains(&(face[1].id, empty)));
}

#[test]
fn file_names_are_safe_and_different() {
    let table = table("City\tDate\nKyiv\t24/12\nkyiv\t24/12\n\t24/12\n.hidden\t1");
    let names = |template: &str| NameTemplate::new(template).names(&table, 0..4);
    assert_eq!(names("{City}"), ["Kyiv", "kyiv 2", "Row 3", "hidden"]);
    assert_eq!(names("{City} {Date}")[0], "Kyiv 24-12");
    assert_eq!(names("{#}-story")[2], "3-story");
    // Опечатка в имени колонки видна, а не съедена.
    assert_eq!(names("{Town}")[0], "{Town}");
    let endless = NameTemplate::new(&"a".repeat(500)).names(&table, 0..1);
    assert!(endless[0].chars().count() <= 80);
}

/// Ошибка таблицы и двоякое число в видео не попадают: строка ждёт человека.
#[test]
fn doubtful_cells_stop_the_row() {
    let table = table("City\tPeople\n#REF!\t2\nLviv\t1,234");
    let fields = matched_columns(
        &[words("City", ""), number("People")],
        &table,
        &BTreeMap::new(),
    );
    let find = |_: &str| FoundPicture::Missing;
    let error = fill_row(&fields, &table, 0, &find);
    assert!(matches!(
        error.troubles[..],
        [Trouble::SpreadsheetError { .. }]
    ));
    let unclear = fill_row(&fields, &table, 1, &find);
    assert!(matches!(unclear.troubles[..], [Trouble::TwoWays { .. }]));
    assert!(!error.is_ready() && !unclear.is_ready());
}
