//! Таблицы в файле проекта.
use crate::model::knowledge::Knowledge;
use crate::model::{
    chart::{ChartInk, ChartKind, ChartSpec},
    ids::TableId,
    project::{Project, TableEdit, TableOutcome},
    repaint::Shade,
    table::{TableFile, TableSpec},
    time::{TICKS_PER_SECOND, Time},
};
use crate::project_file::{LoadError, read::decode, write::encode};
use sheets::{DecimalMark, read_cells};

#[test]
fn a_table_comes_back_with_its_file() {
    let mut project = Project::new(Default::default());
    let own = TableSpec {
        name: "Cities".to_owned(),
        sheet: read_cells("City\tPeople\nKyiv\t2 950 000\nОдеса\t")
            .unwrap()
            .sheet,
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
    project
        .edit_table(TableEdit::Add(own), &Knowledge::default())
        .unwrap();
    project
        .edit_table(TableEdit::Add(from_file), &Knowledge::default())
        .unwrap();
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

fn with_chart(kind: ChartKind) -> (Project, TableId) {
    let mut project = Project::new(Default::default());
    let cities = TableSpec {
        name: "Cities".to_owned(),
        sheet: read_cells("City\tPeople\nKyiv\t100\nLviv\t50")
            .unwrap()
            .sheet,
        ..TableSpec::default()
    };
    let Ok(TableOutcome::Added(table)) =
        project.edit_table(TableEdit::Add(cities), &Knowledge::default())
    else {
        panic!("таблица не завелась");
    };
    let ink = ChartInk {
        series: vec![Shade([255, 122, 61])],
        ..ChartInk::default()
    };
    let mut spec = ChartSpec {
        table: Some(table),
        names: "City".to_owned(),
        values: "People".to_owned(),
        ..ChartSpec::fitting(kind, project.settings().frame_size(), ink)
    };
    spec.number.short = Some(sheets::ShortNames::latin());
    spec.number.after = " people".to_owned();
    let length = Time::from_ticks(TICKS_PER_SECOND * 3);
    project
        .add_chart("Cities", spec, length, &Knowledge::default())
        .unwrap();
    project.tie_together(&Knowledge::default());
    (project, table)
}

/// Открытый заново проект узнаёт детали диаграммы: новая таблица обновляет их, а не рисует рядом другие.
#[test]
fn a_chart_comes_back_and_still_follows_its_table() {
    for kind in ChartKind::ALL {
        let (project, table) = with_chart(kind);
        let mut opened = decode(&encode(&project).unwrap()).unwrap();
        opened.tie_together(&Knowledge::default());
        assert!(opened == project, "{kind:?}");
        let sheet = read_cells("City\tPeople\nKyiv\t10\nLviv\t50")
            .unwrap()
            .sheet;
        for project in [&mut opened, &mut project.clone()] {
            let sheet = sheet.clone();
            project
                .edit_table(TableEdit::Refill { table, sheet }, &Knowledge::default())
                .unwrap();
        }
        let chart = |project: &Project| project.compounds()[0].chart().unwrap().clone();
        assert_eq!(chart(&opened).clips, chart(&project).clips, "{kind:?}");
        let rows = chart(&opened).rows;
        assert!(rows.iter().any(|row| row.value == 10.0));
    }
}

/// Файл исправили руками: нелепые размеры приходят к пределам и не ломают проект.
#[test]
fn silly_chart_numbers_are_brought_within_limits() {
    let (project, _) = with_chart(ChartKind::Bars);
    let text = String::from_utf8(encode(&project).unwrap()).unwrap();
    let mut file: serde_json::Value = serde_json::from_str(&text).unwrap();
    let chart = &mut file["project"]["compounds"][0]["chart"];
    assert!(chart.is_object());
    chart["width"] = serde_json::json!(-5.0);
    chart["most"] = serde_json::json!(1_000_000);
    let opened = decode(file.to_string().as_bytes()).unwrap();
    let spec = &opened.compounds()[0].chart().unwrap().spec;
    assert!(spec.width >= 1.0 && spec.most <= crate::model::chart::MOST_PARTS);
}
