//! Таблица глазами человека: файл в библиотеку, ячейки на месте таймлайна, вставка из Excel, слежение за файлом.
use super::editing_tests::{Window, seconds};
use crate::{
    editor::DocumentOrigin,
    model::{
        chart::ChartKind,
        project::Project,
        settings::ProjectSettings,
        table::Table,
        time::{Time, TimeRange},
    },
    state::last_choice::LastChoice,
    test_support::TempDir,
    workspace::PanelId,
    workspace::WorkspaceAction,
};
use egui::{Event, Key, Modifiers, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const CITIES: &str = "City;People\nKyiv;2 950 000\nLviv;717 000\n";

pub(super) struct Studio {
    pub(super) window: Window,
    folder: TempDir,
}

impl Studio {
    pub(super) fn new() -> Self {
        let mut window = Window::new();
        window.harness.set_size(Vec2::new(1700.0, 1000.0));
        window
            .app()
            .change_settings(|own| own.files_checked_milliseconds = 20);
        window.settle();
        Self {
            window,
            folder: TempDir::new("tables"),
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.file("cities.csv")
    }

    pub(super) fn write(&self, content: &str) {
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

    pub(super) fn import(&mut self) {
        let file = self.file();
        self.window.app().import_files(&[file]);
        self.wait("таблица", |studio| studio.tables().count() == 1);
    }

    fn tables(&self) -> impl Iterator<Item = &Table> {
        self.window.harness.state().document().tables().iter()
    }

    pub(super) fn rows(&self) -> Vec<String> {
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

    pub(super) fn stop_following(&mut self) {
        self.window.click_control("Follow the file");
    }
}

#[test]
fn a_dropped_file_becomes_a_table_that_follows_it() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    // Панель таймлайна спрятана: таблица всё равно показывается.
    let context = studio.window.harness.ctx.clone();
    let hide = WorkspaceAction::TogglePanel(PanelId::Timeline);
    studio.window.app().apply_workspace_action(hide, &context);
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

/// Таблица закрывает монтаж, и где бы ни щёлкнули последним, клавиши монтажа молчат: вставка и повтор легли бы туда, где их не
/// видно. Ход показа и настройки работают всегда, а Delete относится к карточке библиотеки, если щёлкали по ней.
/// Имя таблицы меняют там же, где его видят: щёлкнул, напечатал, Enter.
#[test]
fn a_table_is_renamed_by_a_click_on_its_name() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    studio.import();
    let name = studio.tables().next().unwrap().name().to_owned();
    // В библиотеке выше лежит карточка с тем же именем.
    let titles = studio.window.harness.get_all_by_label(&name);
    let title = titles.max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    title.unwrap().click();
    studio.window.settle();
    let all = Modifiers::CTRL | Modifiers::COMMAND;
    let is_named = |own: &egui_kittest::Node<'_>| own.value().as_deref() == Some(name.as_str());
    studio
        .window
        .harness
        .get_all_by_role(Role::TextInput)
        .rfind(is_named)
        .unwrap()
        .click();
    studio.window.settle();
    studio.window.press(all, Key::A);
    studio.type_text("Towns");
    studio.window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(studio.tables().next().unwrap().name(), "Towns");
    studio.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(studio.tables().next().unwrap().name(), name, "одна отмена");
}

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
    let harness = &studio.window.harness;
    let tab = harness.get_by_label("Media").rect();
    let library = tab.center_bottom() + Vec2::new(200.0, 400.0);
    let player = harness.get_by_label("Project frame").rect().center();
    let cell = harness.get_by_label("Cell 1:1").rect().center();
    for place in [library, player] {
        studio
            .window
            .click_at(place, egui::PointerButton::Primary, Modifiers::NONE);
        studio.window.app().state.library.clear_card();
        studio.window.app().state.select_clip(clip);
        // Мышь над ячейками и мимо них: скопированы клипы, и таблице они не подходят.
        for mouse in [cell, tab.center()] {
            studio.window.harness.hover_at(mouse);
            let text = "Fasticreator clip selection".to_owned();
            studio.window.harness.event(Event::Paste(text));
            studio.window.settle();
        }
        assert_eq!(studio.rows().len(), 3, "{place:?}");
        for (modifiers, key) in [
            (Modifiers::CTRL, Key::D),
            (Modifiers::CTRL, Key::B),
            (Modifiers::ALT, Key::ArrowRight),
            (Modifiers::NONE, Key::M),
            (Modifiers::NONE, Key::Delete),
        ] {
            studio.window.press(modifiers, key);
        }
        let document = studio.window.app().document();
        assert_eq!(document.tracks(), before, "{place:?}");
        assert!(document.markers().is_empty(), "{place:?}");
        assert_eq!(studio.tables().count(), 1);

        for (key, at) in [(Key::End, 8.0), (Key::Home, 0.0)] {
            studio.window.press(Modifiers::NONE, key);
            let playhead = studio.window.app().state.player.playhead();
            assert_eq!(playhead.as_secs_f64(), at, "{key:?} {place:?}");
        }
        for (key, is_playing) in [(Key::L, true), (Key::K, false), (Key::Space, true)] {
            studio.window.press(Modifiers::NONE, key);
            let state = &studio.window.app().state;
            assert_eq!(state.player.is_playing(), is_playing, "{key:?} {place:?}");
        }
        studio.window.press(Modifiers::NONE, Key::K);
        let range = TimeRange::assume(seconds(1.0), seconds(7.0));
        studio.window.app().state.select_range(range);
        for (key, at) in [(Key::O, range.end()), (Key::I, range.start())] {
            studio.window.press(Modifiers::SHIFT, key);
            let playhead = studio.window.app().state.player.playhead();
            assert_eq!(playhead, at, "{key:?} {place:?}");
        }
        studio.window.press(Modifiers::NONE, Key::Slash);
        assert!(studio.window.app().state.player.is_playing(), "{place:?}");
        studio.window.press(Modifiers::NONE, Key::K);
        studio.window.press(Modifiers::CTRL, Key::Comma);
        assert!(studio.window.app().state.settings.is_open(), "{place:?}");
        studio.window.press(Modifiers::NONE, Key::Escape);
        assert!(!studio.window.app().state.settings.is_open());
    }

    // Щелчок по карточке, а потом по таблице: Delete уже не о карточке.
    let table = studio.tables().next().unwrap().id();
    let choose = |studio: &mut Studio| {
        let state = &mut studio.window.app().state;
        let card = crate::library::CardKey::Table(table);
        state.choose_card(card);
    };
    choose(&mut studio);
    studio
        .window
        .click_at(cell, egui::PointerButton::Primary, Modifiers::NONE);
    studio.window.press(Modifiers::NONE, Key::Escape);
    studio.window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(studio.tables().count(), 1, "стёрта сама таблица");
    choose(&mut studio);
    studio.window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(studio.tables().count(), 0);
    assert_eq!(studio.window.app().document().tracks(), before);
}

/// Таблицу убрали отменой: на экране снова монтаж, и клавиши у него сразу, без щелчка.
#[test]
fn keys_return_to_the_montage_when_undo_removes_the_table() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    studio.import();
    studio.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(studio.tables().count(), 0);
    studio.window.press(Modifiers::CTRL, Key::A);
    assert_eq!(studio.window.app().state.selection().clips().len(), 2);
}

/// Файл ещё читали, когда открыли другую ветку. Номера таблиц у веток общие, и прочитанное достаётся той, где о нём просили.
#[test]
fn a_file_asked_for_in_a_variant_lands_there() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    studio.import();
    let table = studio.tables().next().unwrap().id();
    let app = studio.window.app();
    let here = app.controller.seat();
    let other = app.controller.make_variant("Try").unwrap();
    studio.window.settle();
    let files = ["relinked.csv", "asked.csv"].map(|name| studio.folder.file(name));
    for file in &files {
        std::fs::write(file, "Late\nyes\n").unwrap();
    }
    let app = studio.window.app();
    app.relink_table(table, &files[0]);
    app.import_files(&files[1..]);
    assert!(app.show_variant(other));
    let there = move |studio: &Studio| {
        let app = studio.window.harness.state();
        app.controller.read_from(here).unwrap()
    };
    // Просьбы две, и кончиться они могут в любом порядке: ждут обеих.
    studio.wait("таблиц в своей ветке", move |studio| {
        let own = there(studio);
        let relinked = own.tables().get(table).unwrap();
        relinked.sheet().rows().len() == 1 && own.tables().iter().count() == 2
    });
    let names: Vec<_> = studio.tables().map(Table::name).collect();
    assert_eq!(names, ["cities.csv"], "чужая таблица в открытой ветке");
    assert_eq!(studio.rows().len(), 3, "перезаписали одноимённую");
    let document = there(&studio);
    let own = document.tables().get(table).unwrap();
    assert_eq!(own.sheet().rows()[0], ["yes"]);
    assert_eq!(own.followed_file(), Some(files[0].as_path()));
    let app = studio.window.app();
    assert_eq!(app.controller.variant(), other);
    let notice = app.state.last_notice.clone().unwrap_or_default();
    assert!(notice.contains("Main"), "не сказано, куда делось: {notice}");
}

/// Ветки, где о файле просили, больше нет: об этом сказано, а в открытую ничего не попало.
#[test]
fn a_file_asked_for_in_a_lost_variant_goes_nowhere() {
    let mut studio = Studio::new();
    studio.write(CITIES);
    studio.import();
    let table = studio.tables().next().unwrap().id();
    let app = studio.window.app();
    let other = app.controller.make_variant("Try").unwrap();
    assert!(app.show_variant(other));
    let file = studio.folder.file("relinked.csv");
    std::fs::write(&file, "Late\nyes\n").unwrap();
    let app = studio.window.app();
    app.relink_table(table, &file);
    assert!(app.show_variant(protocol::VariantId::MAIN));
    let wanted = app.controller.removal_of(other);
    app.controller.remove_variant(wanted).unwrap();
    app.state.last_notice = None;
    studio.wait("отказ", |studio| {
        let state = &studio.window.harness.state().state;
        state.last_notice.is_some()
    });
    assert_eq!(studio.rows().len(), 3, "перезаписали одноимённую");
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
    let empty = Project::new(ProjectSettings::default());
    let app = studio.window.app();
    app.replace_document(empty, DocumentOrigin::New);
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

/// Кривую таблицу дочитали, когда открыта уже другая ветка. Что в ней показалось странным, видно и тогда, когда в прежнюю вернутся.
#[test]
fn oddities_of_a_table_from_another_variant_are_not_lost() {
    let mut studio = Studio::new();
    studio.write("City,People\nLviv,#REF!\nOdesa,\"old\n");
    let app = studio.window.app();
    // За файлом не идут: перечитать таблицу и заметить то же самое было бы некому.
    app.change_settings(|own| own.tables.follows_file = false);
    let here = app.controller.variant();
    let other = app.controller.make_variant("Try").unwrap();
    studio.window.settle();
    let file = studio.folder.file("cities.csv");
    let app = studio.window.app();
    app.import_files(&[file]);
    assert!(app.show_variant(other));
    studio.window.wait_for_files();
    assert_eq!(studio.tables().count(), 0);
    assert!(studio.window.app().show_variant(here));
    studio.window.settle();
    let table = studio.tables().next().unwrap().id();
    studio.window.app().open_table(table);
    studio.window.settle();
    for words in ["quote", "an error"] {
        let shown = studio.window.harness.query_all_by_label_contains(words);
        assert!(shown.count() > 0, "{words}");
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

/// Прочитанная таблица открывается на месте таймлайна. Выбрали, пока её читали, клип — таймлайн с этим клипом остаётся на виду, и Delete о
/// нём, а таблица ждёт в библиотеке.
#[test]
fn a_table_read_late_does_not_cover_what_was_chosen_since() {
    for chooses in [false, true] {
        let mut studio = Studio::new();
        studio.write(CITIES);
        let clip = studio.window.video(0);
        let file = studio.file();
        let app = studio.window.app();
        app.import_files(&[file]);
        if chooses {
            app.state.select_clip(clip);
        }
        studio.wait("таблица", |studio| studio.tables().count() == 1);
        let table = studio.tables().next().unwrap().id();
        let state = &studio.window.app().state;
        let seen = (state.tables.open_table(), state.last_choice());
        let expected = if chooses {
            (None, LastChoice::Clips)
        } else {
            (Some(table), LastChoice::TableCells)
        };
        assert_eq!(seen, expected);
    }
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
    let stale = closed.tables().iter().next().unwrap();
    assert_eq!(stale.sheet().rows().len(), 2, "в закрытом проекте прежнее");
    // Перечитать его могут раньше первого же кадра: кадров служба не ждёт.
    let app = studio.window.app();
    app.replace_document(closed, DocumentOrigin::New);
    studio.wait("свежее содержимое", |studio| {
        studio.rows().len() == 2
    });
}
