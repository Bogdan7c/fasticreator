//! Таблица глазами человека: файл в библиотеку, ячейки на месте таймлайна, вставка из Excel, слежение за файлом.
use super::editing_tests::Window;
use crate::{
    editor::DocumentOrigin,
    model::{
        chart::ChartKind, project::Project, settings::ProjectSettings, table::Table, time::Time,
    },
    test_support::TempDir,
    workspace::PanelId,
    workspace::WorkspaceAction,
};
use egui::{Event, Key, Modifiers, Vec2};
use egui_kittest::kittest::Queryable as _;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const CITIES: &str = "City;People\nKyiv;2 950 000\nLviv;717 000\n";

struct Studio {
    window: Window,
    folder: TempDir,
}

impl Studio {
    fn new() -> Self {
        let mut window = Window::new();
        window.harness.set_size(Vec2::new(1700.0, 1000.0));
        window.app().config.background.table_check_interval = Duration::from_millis(5);
        window.app().start_tables(Arc::new(|| {})).unwrap();
        window.settle();
        Self {
            window,
            folder: TempDir::new("tables"),
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.file("cities.csv")
    }

    fn write(&self, content: &str) {
        std::fs::write(self.file(), content).unwrap();
    }

    fn wait(&mut self, what: &str, is_done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !is_done(self) {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(3));
            self.window.settle();
        }
        self.window.settle();
    }

    fn import(&mut self) {
        let file = self.file();
        self.window.app().import_files(&[file]);
        self.wait("таблица", |studio| studio.tables().count() == 1);
    }

    fn tables(&self) -> impl Iterator<Item = &Table> {
        self.window.harness.state().document().tables().iter()
    }

    fn rows(&self) -> Vec<String> {
        let table = self.tables().next().unwrap();
        let rows = std::iter::once(table.sheet().columns())
            .chain(table.sheet().rows().iter().map(Vec::as_slice));
        rows.map(|row| row.join("|")).collect()
    }

    fn shows(&self, label: &str) -> bool {
        self.window
            .harness
            .query_all_by_label(label)
            .next()
            .is_some()
    }

    fn type_text(&mut self, text: &str) {
        self.window.harness.event(Event::Text(text.to_owned()));
        self.window.settle();
    }

    fn stop_following(&mut self) {
        self.window.click_control("Follow the file");
    }
}

#[test]
fn a_dropped_file_becomes_a_table_that_follows_it() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    // Панель таймлайна спрятана: таблица всё равно показывается.
    let context = studio.window.harness.ctx.clone();
    let layout = studio.window.app().config.layout.clone();
    let hide = WorkspaceAction::TogglePanel(PanelId::Timeline);
    studio.window.app().workspace.apply(hide, &context, &layout);
    studio.window.settle();
    studio.import();
    assert_eq!(
        studio.rows(),
        ["City|People", "Kyiv|2 950 000", "Lviv|717 000"]
    );
    assert!(studio.shows("Back to timeline") && studio.shows("Cell 1:1"));
    assert!(!studio.shows("+ Row"), "ячейками владеет файл");

    studio.write("City;People\nKyiv;3 000 000\n");
    studio.wait("новое число", |studio| studio.rows().len() == 2);
    assert_eq!(studio.rows()[1], "Kyiv|3 000 000");

    std::fs::remove_file(studio.file()).unwrap();
    studio.wait("беда с файлом", |studio| studio.shows("Locate…"));
    assert_eq!(studio.rows()[1], "Kyiv|3 000 000", "ячейки живут без файла");

    studio.window.click("Back to timeline");
    assert!(!studio.shows("Cell 1:1"));
}

#[test]
fn cells_are_written_and_walked_with_keys() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    studio.import();
    studio.stop_following();
    studio.window.click("Cell 1:1");
    studio.type_text("Kiev");
    studio.window.press(Modifiers::NONE, Key::Tab);
    studio.type_text("1");
    studio.window.press(Modifiers::NONE, Key::Enter);
    studio.type_text("2");
    studio.window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(studio.rows(), ["City|People", "Kiev|1", "Lviv|717 000"]);

    // Отмена из ячейки, в которой не печатали, возвращает прежнюю правку таблицы.
    studio.window.click("Cell 2:1");
    studio
        .window
        .press(Modifiers::CTRL | Modifiers::COMMAND, Key::Z);
    assert_eq!(studio.rows()[1], "Kiev|2 950 000");

    studio.window.click("+ Row");
    studio.window.click("+ Column");
    assert_eq!(
        studio.rows(),
        [
            "City|People|Column 3",
            "Kiev|2 950 000|",
            "Lviv|717 000|",
            "||"
        ]
    );
}

#[test]
fn cells_from_a_spreadsheet_are_pasted() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    studio.import();
    studio.stop_following();
    studio.window.click("Cell 2:2");
    studio
        .window
        .harness
        .event(Event::Paste("5\tx\n6\ty\n".to_owned()));
    studio.window.settle();
    assert_eq!(
        studio.rows(),
        [
            "City|People|Column 3",
            "Kyiv|2 950 000|",
            "Lviv|5|x",
            "|6|y"
        ]
    );
    // Курсора нет: вставляют таблицу целиком. Клипы на таймлайне не трогаются.
    let clips = studio.window.app().document().tracks().to_vec();
    studio
        .window
        .harness
        .event(Event::Paste("Name\tScore\nAnna\t7".to_owned()));
    studio.window.settle();
    assert_eq!(studio.rows(), ["Name|Score", "Anna|7"]);
    assert_eq!(studio.window.app().document().tracks(), clips);
}

/// Таблица закрывает монтаж, а щёлкнули последним в библиотеке. Вставка и повтор легли бы под таблицу, где их не видно, поэтому
/// они молчат. Delete относится к карточке, по которой щёлкнули.
#[test]
fn keys_do_not_edit_the_montage_under_a_table() {
    let mut studio = Studio::new();
    let clip = studio.window.video(0);
    studio.window.app().state.select_clip(clip);
    studio.window.harness.event(Event::Copy);
    studio.window.settle();
    studio.write(CITIES);
    studio.import();
    let before = studio.window.app().document().tracks().to_vec();
    let tab = studio.window.harness.get_by_label("Media").rect();
    let below = tab.center_bottom() + Vec2::new(200.0, 400.0);
    studio
        .window
        .click_at(below, egui::PointerButton::Primary, Modifiers::NONE);
    let zone = studio.window.app().state.input_zone();
    assert_eq!(zone, crate::state::EditorInputZone::Library);
    studio.window.app().state.library.clear_card();
    studio
        .window
        .harness
        .event(Event::Paste("копия".to_owned()));
    studio.window.settle();
    studio.window.press(Modifiers::CTRL, Key::D);
    studio.window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(studio.window.app().document().tracks(), before);
    assert_eq!(studio.tables().count(), 1);

    let table = studio.tables().next().unwrap().id();
    let library = &mut studio.window.app().state.library;
    library.select_card(crate::library::CardKey::Table(table));
    studio.window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(studio.tables().count(), 0);
    assert_eq!(studio.window.app().document().tracks(), before);
}

#[test]
fn a_removed_table_closes_its_panel() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    studio.import();
    studio.window.press(Modifiers::CTRL, Key::Z);
    studio.window.settle();
    assert_eq!(studio.tables().count(), 0);
    assert!(!studio.shows("Back to timeline"));
}

/// Кроме таблицы в проекте ничего нет: её карточка всё равно видна.
#[test]
fn a_lonely_table_is_seen_in_the_library() {
    let mut studio = Studio::new();
    let empty = crate::model::project::Project::new(Default::default());
    studio.window.app().controller = super::window_controller::WindowController::of(empty);
    studio.write(CITIES);
    studio.import();
    let cards = studio
        .window
        .harness
        .query_all_by_label_contains("cities.csv");
    // Имя стоит и в заголовке открытой таблицы, и на карточке.
    assert!(cards.count() >= 2);
    let empty = crate::ui::notices::LIBRARY_EMPTY;
    assert!(studio.window.harness.query_by_label(empty).is_none());
}

/// Таблица, в которой сломано всё сразу: прочитана, странности перечислены, проект цел.
#[test]
fn a_crooked_table_is_read_and_its_troubles_are_listed() {
    let mut studio = Studio::new();
    studio.write("City,People,Note\nKyiv,2,950,000,big\nLviv,#REF!,\"old\nOdesa,24.12.2026,sea\n");
    studio.import();
    let table = studio.tables().next().unwrap();
    assert_eq!(table.sheet().rows().len(), 3, "кавычка ничего не съела");
    for words in ["quote", "Row 1:", "Row 2: an error"] {
        let shown = studio.window.harness.query_all_by_label_contains(words);
        assert!(shown.count() > 0, "{words}");
    }
    // Рисовать по такой колонке можно только то, что в ней и правда числа.
    studio
        .window
        .app()
        .create_chart(ChartKind::Bars, Time::ZERO);
    studio.window.settle();
    let charts = studio.window.app().document().compounds().iter();
    for chart in charts.filter_map(|entry| entry.chart()) {
        assert!(
            chart.rows.iter().all(|row| row.value.abs() < 1e6),
            "{:?}",
            chart.rows
        );
    }
}

/// Двоякое число не угадывают: диаграммы нет, пока человек не выбрал.
#[test]
fn a_number_with_two_meanings_waits_for_an_answer() {
    let mut studio = Studio::new();
    studio.write("City;People\nKyiv;2,950\nLviv;717,000\n");
    studio.import();
    studio
        .window
        .app()
        .create_chart(ChartKind::Bars, Time::ZERO);
    studio.window.settle();
    let has_chart = |studio: &mut Studio| {
        let mut compounds = studio.window.app().document().compounds().iter();
        compounds.any(|entry| entry.chart().is_some())
    };
    assert!(!has_chart(&mut studio));
    studio.window.click_control("2\u{a0}950");
    studio
        .window
        .app()
        .create_chart(ChartKind::Bars, Time::ZERO);
    studio.window.settle();
    assert!(has_chart(&mut studio));
    let mut compounds = studio.window.app().document().compounds().iter();
    let rows = compounds
        .find_map(|entry| entry.chart())
        .unwrap()
        .rows
        .clone();
    assert_eq!(rows[0].value, 2_950.0);
    assert_eq!(rows[1].value, 717_000.0);
}

/// Файл испортили, пока за ним следят: таблица и диаграмма остаются прежними, а беда названа.
#[test]
fn a_spoiled_file_does_not_touch_the_project() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    studio.import();
    studio
        .window
        .app()
        .create_chart(ChartKind::Bars, Time::ZERO);
    studio.window.settle();
    let before = studio.window.app().document().clone();
    std::fs::write(studio.file(), b"PK\x03\x04\x00\x00\x08\x00").unwrap();
    studio.wait("беда названа", |studio| {
        let words = studio
            .window
            .harness
            .query_all_by_label_contains("cannot be read");
        words.count() > 0
    });
    assert!(*studio.window.app().document() == before);
    studio.write("City;People\nKyiv;5\n");
    studio.wait("файл починили", |studio| {
        studio.tables().next().unwrap().sheet().rows().len() == 1
    });
    let mut compounds = studio.window.app().document().compounds().iter();
    assert_eq!(
        compounds.find_map(|entry| entry.chart()).unwrap().rows[0].value,
        5.0
    );
}

/// Книгу Excel ещё не читаем: говорим, что с ней сделать, а не кладём битый файл в библиотеку.
#[test]
fn a_workbook_is_answered_with_advice() {
    let mut studio = Studio::new();
    let book = studio.file().with_file_name("Book.XLSX");
    std::fs::write(&book, b"PK\x03\x04").unwrap();
    let before = studio.window.app().document().clone();
    studio.window.app().import_files(&[book]);
    studio.window.settle();
    let advice = "Book.XLSX: save it as CSV and import that file, or paste its cells into a table.";
    assert!(studio.shows(advice));
    assert!(*studio.window.app().document() == before);
}

/// Файл ещё читали, когда открыли другой проект: ни ввоз, ни новый файл для таблицы к нему не относятся.
#[test]
fn a_file_asked_for_in_the_former_project_never_lands_in_the_new_one() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    studio.import();
    let table = studio.tables().next().unwrap().id();
    let late = ["asked.csv", "relinked.csv"].map(|name| studio.folder.file(name));
    for file in &late {
        std::fs::write(file, "Late\nyes\n").unwrap();
    }
    let app = studio.window.app();
    app.import_files(&late[..1]);
    app.relink_table(table, &late[1]);
    app.replace_document(
        Project::new(ProjectSettings::default()),
        DocumentOrigin::New,
    );
    // Файлы читают по порядку: пришёл этот — значит, прочитаны и прежние.
    let own = studio.file();
    studio.window.app().import_files(&[own]);
    studio.wait("своя таблица", |studio| {
        studio.tables().any(|table| table.name() == "cities.csv")
    });
    let names: Vec<_> = studio.tables().map(Table::name).collect();
    assert_eq!(names, ["cities.csv"]);
    studio.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(studio.tables().count(), 0, "в истории лишняя правка");
}

/// Новый проект идёт за тем же файлом: пока он был закрыт, файл изменился, и прочитать его надо сразу.
#[test]
fn a_new_project_reads_a_file_the_former_one_followed() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    studio.import();
    let closed = studio.window.app().document().clone();
    studio.write("City;People\nKyiv;3 000 000\n");
    studio.wait("новое число", |studio| studio.rows().len() == 2);
    let app = studio.window.app();
    app.replace_document(closed, DocumentOrigin::New);
    assert_eq!(studio.rows().len(), 3);
    studio.wait("свежее содержимое", |studio| {
        studio.rows().len() == 2
    });
}
