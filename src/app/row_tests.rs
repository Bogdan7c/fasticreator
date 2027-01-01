//! «По одному на строку» глазами человека: графика, таблица рядом, строка в плеере, клипы и набор видео.
use super::{
    door_tests::Bench,
    editing_tests::{Window, seconds},
};
use crate::{
    editor::{CompoundEdit, EditorCommand},
    model::{
        ids::ClipId,
        outside::{OutsideWhat, Socket},
        per_row::Trouble,
        project::{ClipSpec, LinkPolicy, OutsideListEdit},
        table::{TableFile, TableSpec},
        time::TimeRange,
    },
    session::works::fake::FileAnswer,
    test_support::TempDir,
    ui::{inspector::LivePreview, tables::RowAction},
};
use client::Client;
use egui::Vec2;
use egui_kittest::kittest::Queryable as _;
use protocol::{Place, VariantId};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const CITIES: &str = "City\tPhoto\nKyiv\t\nOdesa\t\nLviv\t";

struct Studio {
    window: Window,
    graphic: ClipId,
}

impl Studio {
    fn new(cells: &str) -> Self {
        Self::in_window(Window::new(), cells)
    }

    fn in_window(mut window: Window, cells: &str) -> Self {
        window.harness.set_size(Vec2::new(1900.0, 1000.0));
        let spec = TimeRange::new(seconds(20.0), seconds(23.0)).unwrap();
        let spec = ClipSpec::text("Title", "Kyiv", spec);
        window
            .app()
            .apply_command(EditorCommand::ConnectClip { spec });
        let title = window.app().state.selection().clips()[0];
        let fold = CompoundEdit::Fold {
            clips: vec![title],
            links: LinkPolicy::IgnoreLinks,
            center: None,
        };
        window.app().apply_command(EditorCommand::Compound(fold));
        let graphic = window.app().state.selection().clips()[0];
        let table = TableSpec {
            name: "Cities".to_owned(),
            sheet: sheets::read_cells(cells).unwrap().sheet,
            ..TableSpec::default()
        };
        window.app().add_table(table).unwrap();
        window.app().state.select_clip(graphic);
        let mut studio = Self { window, graphic };
        studio.settle();
        studio
    }

    /// То же, но у графики снаружи картинка, а таблица взята из файла в этой папке.
    fn with_pictures(cells: &str, folder: &TempDir) -> Self {
        let mut window = Window::new();
        window.harness.set_size(Vec2::new(1900.0, 1000.0));
        let video = window.video(0);
        window.app().state.select_clip(video);
        let fold = CompoundEdit::Fold {
            clips: vec![video],
            links: LinkPolicy::IgnoreLinks,
            center: None,
        };
        window.app().apply_command(EditorCommand::Compound(fold));
        let graphic = window.app().state.selection().clips()[0];
        // Картинку, в отличие от текста, наружу выносят сами.
        let shown = window.app().document().clip(graphic);
        let compound = shown.and_then(|clip| clip.compound()).unwrap();
        let edit = OutsideListEdit::Show(Socket {
            clip: video,
            what: OutsideWhat::Picture,
        });
        let show = EditorCommand::EditOutsideList { compound, edit };
        window.app().apply_command(show);
        let table = TableSpec {
            name: "Photos".to_owned(),
            sheet: sheets::read_cells(cells).unwrap().sheet,
            file: Some(TableFile {
                path: folder.file("photos.csv").to_string_lossy().into_owned(),
                is_followed: false,
            }),
            mark: None,
        };
        window.app().add_table(table).unwrap();
        window.app().state.select_clip(graphic);
        let mut studio = Self { window, graphic };
        studio.settle();
        studio
    }

    /// Ждёт, пока проверятся все строки.
    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.window.settle();
            let plan = self.window.app().rows.plan();
            if plan.is_none_or(|plan| plan.is_checked()) {
                break;
            }
            assert!(Instant::now() < deadline, "строки не проверились");
        }
        self.window.settle();
    }

    fn words(&mut self) -> Vec<String> {
        let document = self.window.app().document();
        let clips = document.tracks().iter().flat_map(|track| track.clips());
        let mut words: Vec<_> = clips
            .filter_map(|clip| {
                let outside = clip.outside()?;
                let words = outside.words_of(outside.face().first()?.id)?;
                Some((clip.start(), words.to_owned()))
            })
            .collect();
        words.sort();
        words.into_iter().map(|(_, words)| words).collect()
    }
}

#[test]
fn one_click_makes_a_clip_of_every_row() {
    let mut studio = Studio::new(CITIES);
    let before = studio.window.app().document().clone();
    studio.window.click_control("Make 3 clips");
    assert_eq!(studio.words(), ["Kyiv", "Odesa", "Lviv"]);
    assert_eq!(studio.window.app().state.tables.open_table(), None);
    studio.window.app().controller.undo().unwrap();
    assert!(*studio.window.app().document() == before, "один шаг отмены");
}

/// Строка в плеере — примерка: проект от неё не меняется.
#[test]
fn the_player_shows_a_row_and_the_project_stays() {
    let mut studio = Studio::new(CITIES);
    let before = studio.window.app().document().clone();
    studio.window.click_control("Next row");
    studio.window.click_control("Next row");
    let label = studio.window.harness.query_by_label("Row 2 of 3 — Odesa");
    assert!(label.is_some());
    let Some(LivePreview::Edit(command)) = studio.window.app().shown_row() else {
        panic!("строка не показана");
    };
    let controller = &studio.window.app().controller;
    let mut seen = controller.stored_document().clone();
    let basis = crate::editor::Basis::AsShown(controller.knowledge());
    crate::editor::apply_to(&mut seen, controller.place(), *command, basis).unwrap();
    let words = seen.clip(studio.graphic).unwrap().outside().unwrap();
    assert_eq!(words.words_of(words.face()[0].id), Some("Odesa"));
    assert!(*studio.window.app().document() == before);
    // Выделение сняли: показывать больше нечего.
    studio.window.app().state.set_selection(&[], false);
    studio.settle();
    assert!(studio.window.app().shown_row().is_none());
}

#[test]
fn videos_go_through_the_export_window_with_their_names() {
    let mut window = Window::new();
    window.app().gets_ready_to_export();
    let mut studio = Studio::in_window(window, CITIES);
    let folder = TempDir::new("rows");
    studio.window.click_control("Separate videos");
    studio.window.click_control("Make 3 videos…");
    studio.window.app().export_ui.set_folder(folder.path());
    studio.settle();
    let names = "Kyiv.mp4, Odesa.mp4, Lviv.mp4";
    assert!(studio.window.harness.query_by_label(names).is_some());
    // Одно имя уже занято: спрашивают о нём и не начинают ничего.
    std::fs::write(folder.path().join("Odesa.mp4"), "прежнее").unwrap();
    let press = |studio: &mut Studio| {
        studio.window.click("Export 3 videos");
        studio.window.app().waits_for_exports();
        studio.window.settle();
    };
    press(&mut studio);
    let asks = "Odesa.mp4 already exists. Export again to replace it.";
    assert!(studio.window.harness.query_by_label(asks).is_some());
    assert!(studio.window.app().exports.queue().jobs().is_empty());
    press(&mut studio);
    // Три видео ждут в одном списке, и у каждого своя строка таблицы.
    let queue = studio.window.app().exports.queue();
    let videos: Vec<_> = queue
        .jobs()
        .iter()
        .map(|job| {
            let (snapshot, graphic) = (job.snapshot(), studio.graphic);
            let shown = snapshot.project().clip(graphic).unwrap();
            let shown = shown.outside().unwrap();
            let words = shown.words_of(shown.face()[0].id).unwrap().to_owned();
            let file = snapshot.request().output.file_stem().unwrap();
            (file.to_string_lossy().into_owned(), words)
        })
        .collect();
    let cities = ["Kyiv", "Odesa", "Lviv"].map(|city| (city.to_owned(), city.to_owned()));
    assert_eq!(videos, cities);
    drop(queue);
    // Тот же набор ещё раз, пока пишется первый: названы все имена и их строки, и не начато ничего.
    std::fs::remove_file(folder.path().join("Odesa.mp4")).unwrap();
    press(&mut studio);
    let busy = "These files are already being exported: Kyiv.mp4 (row 1), Odesa.mp4 (row 2), Lviv.mp4 (row 3). Choose other names or another folder.";
    assert!(studio.window.harness.query_by_label(busy).is_some());
    let jobs = studio.window.app().exports.queue().jobs().len();
    assert_eq!(jobs, 3);
}

/// Без выделенной графики панель объясняет, чего не хватает, а не прячется.
#[test]
fn without_a_graphic_the_panel_says_what_to_do() {
    let mut studio = Studio::new(CITIES);
    studio.window.app().state.set_selection(&[], false);
    studio.settle();
    let hints = studio
        .window
        .harness
        .query_all_by_label_contains("Select a graphic");
    assert_eq!(hints.count(), 1);
}

/// В узком окне половины таблицы не помещаются рядом, но обе доступны.
#[test]
fn a_narrow_window_shows_the_halves_in_turn() {
    let mut studio = Studio::new(CITIES);
    studio.window.harness.set_size(Vec2::new(1100.0, 760.0));
    studio.settle();
    let sees = |studio: &Studio, label: &str| studio.window.harness.query_by_label(label).is_some();
    assert!(!sees(&studio, "Make 3 clips"));
    studio.window.click_control("One per row");
    studio.settle();
    assert!(sees(&studio, "Make 3 clips"));
    studio.window.click_control("Make 3 clips");
    assert_eq!(studio.words().len(), 3);
}

/// Что не так с картинкой каждой строки. `None` — строка готова.
fn troubles(studio: &mut Studio) -> Vec<Option<String>> {
    let plan = studio.window.app().rows.plan().unwrap();
    let rows = plan.rows.iter().map(|row| match row.troubles.first() {
        Some(Trouble::PictureOutside { file }) => {
            let name = file.file_name().unwrap().to_string_lossy();
            Some(format!("outside {name}"))
        }
        Some(Trouble::PictureMissing { file }) => Some(format!("missing {file}")),
        Some(other) => panic!("{other:?}"),
        None => None,
    });
    rows.collect()
}

/// Ждёт, пока о картинке этой строки не скажут так.
fn waits_for(studio: &mut Studio, row: usize, expected: Option<&str>) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let expected = expected.map(str::to_owned);
    while troubles(studio).get(row) != Some(&expected) {
        let now = troubles(studio);
        assert!(Instant::now() < deadline, "ждали {expected:?}, а {now:?}");
        std::thread::sleep(Duration::from_millis(5));
        studio.settle();
    }
}

/// Картинки строк ищут рядом с таблицей. На диск ходит служба, а не кадр: пока она не ответила, строки не зовут ни готовыми, ни плохими. Файл положили позже —
/// строка замечает его сама, а ввезли — готова.
#[test]
fn pictures_of_rows_are_found_beside_the_table() {
    let folder = TempDir::new("row-pictures");
    let picture = |name: &str| std::fs::write(folder.file(name), "picture").unwrap();
    picture("kyiv.png");
    std::fs::create_dir(folder.file("lviv.png")).unwrap();
    let mut studio = Studio::with_pictures("Photo\nkyiv.png\nodesa.png\nlviv.png", &folder);
    studio.settle();
    let told = |words: &str| Some(words.to_owned());
    assert_eq!(
        troubles(&mut studio),
        [
            told("outside kyiv.png"),
            told("missing odesa.png"),
            // Папка с именем картинки — не картинка.
            told("missing lviv.png")
        ]
    );
    picture("odesa.png");
    waits_for(&mut studio, 1, Some("outside odesa.png"));
    let file = folder.file("kyiv.png");
    let app = studio.window.app();
    app.fake_files.answer(FileAnswer::Named);
    app.apply_row_actions(vec![RowAction::Import(vec![file])]);
    studio.window.wait_for_files();
    studio.settle();
    assert_eq!(troubles(&mut studio)[0], None);
}

/// Картинку нашли, предложили ввезти, а она исчезла. Предлагать больше нечего.
#[test]
fn a_found_picture_that_disappears_is_missing_again() {
    let folder = TempDir::new("row-lost");
    let file = folder.file("kyiv.png");
    std::fs::write(&file, "picture").unwrap();
    let mut studio = Studio::with_pictures("Photo\nkyiv.png", &folder);
    waits_for(&mut studio, 0, Some("outside kyiv.png"));
    std::fs::remove_file(file).unwrap();
    waits_for(&mut studio, 0, Some("missing kyiv.png"));
}

/// Картинку ввезли через ссылку, а ссылку потом перевели на другой файл. Строка говорит о том, что там лежит сейчас, а не о прежней картинке: ни в этом проекте, ни в следующем.
#[cfg(unix)]
#[test]
fn a_redirected_link_is_another_picture() {
    let folder = TempDir::new("row-link");
    for name in ["old.png", "new.png"] {
        std::fs::write(folder.file(name), name).unwrap();
    }
    let link = folder.file("photo.png");
    std::os::unix::fs::symlink(folder.file("old.png"), &link).unwrap();
    let mut studio = Studio::with_pictures("Photo\nphoto.png", &folder);
    waits_for(&mut studio, 0, Some("outside photo.png"));
    let app = studio.window.app();
    app.fake_files.answer(FileAnswer::Named);
    app.apply_row_actions(vec![RowAction::Import(vec![link.clone()])]);
    studio.window.wait_for_files();
    waits_for(&mut studio, 0, None);

    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(folder.file("new.png"), &link).unwrap();
    waits_for(&mut studio, 0, Some("outside photo.png"));
}

/// Что программа слышит о строках единственной таблицы.
fn rows_told(bench: &mut Bench, client: &Client, graphic: ClipId) -> Value {
    let table = bench.window.app().document().tables().iter().next();
    let table = table.unwrap().id().value();
    let input = json!({
        "table": format!("table:{table}"),
        "clip": format!("clip:{}", graphic.value()),
    });
    let place = Place::root(VariantId::MAIN);
    let page = bench.while_it_lives(|| client.pages("graphic.rows", input, place).next());
    page.unwrap().unwrap().items
}

/// Панель и программа судят о строках одинаково, и подставить прочитанное можно как есть.
#[test]
fn a_program_places_the_rows_it_has_read() {
    let mut studio = Studio::new("City\tPhoto\nKyiv\t1\n\t2\nLviv\t3");
    let plan = studio.window.app().rows.plan().unwrap();
    let ready: Vec<bool> = plan.rows.iter().map(|row| row.is_ready()).collect();
    let mut bench = Bench::around(studio.window);
    let helper = bench.helper();
    let told = rows_told(&mut bench, &helper, studio.graphic);
    assert_eq!(told["knobs"][0]["column"], "City");
    let rows = told["rows"].as_array().unwrap();
    let told_ready: Vec<bool> = rows.iter().map(|row| row["is_ready"] == true).collect();
    assert_eq!(told_ready, ready);
    assert_eq!(rows[1]["troubles"][0]["trouble"], "empty");

    let values: Vec<&Value> = rows.iter().map(|row| &row["values"]).collect();
    let input = json!({ "clip": format!("clip:{}", studio.graphic.value()), "rows": values });
    bench.while_it_lives(|| {
        let revision = helper.situation().unwrap().revision;
        let edit = helper.edit(Place::root(VariantId::MAIN), revision);
        edit.command("graphic.place_rows", input).send().unwrap();
    });
    studio.window = bench.window;
    studio.window.settle();
    assert_eq!(studio.words(), ["Kyiv", "", "Lviv"]);
}

/// Лежит ли картинка на диске, знает только тот, кому это место открыто. Остальным говорят, что об этом не скажут, а не что её нет.
#[test]
fn a_program_hears_of_files_only_where_it_may_look() {
    let folder = TempDir::new("row-closed");
    std::fs::write(folder.file("kyiv.png"), "picture").unwrap();
    let mut studio = Studio::with_pictures("Photo\nkyiv.png\nodesa.png", &folder);
    waits_for(&mut studio, 0, Some("outside kyiv.png"));
    let mut bench = Bench::around(studio.window);
    let open = bench.helper_in(folder.path());
    let closed = bench.helper();
    let troubles = |told: &Value| -> Vec<Value> {
        let rows = told["rows"].as_array().unwrap().iter();
        rows.map(|row| row["troubles"][0].clone()).collect()
    };
    let told = rows_told(&mut bench, &open, studio.graphic);
    let file = folder.file("kyiv.png").display().to_string();
    assert_eq!(
        troubles(&told),
        [
            json!({ "trouble": "picture_outside", "file": file }),
            json!({ "trouble": "picture_missing", "picture": "odesa.png" }),
        ]
    );
    let told = rows_told(&mut bench, &closed, studio.graphic);
    assert_eq!(
        troubles(&told),
        [
            json!({ "trouble": "picture_unseen", "picture": "kyiv.png" }),
            json!({ "trouble": "picture_unseen", "picture": "odesa.png" }),
        ]
    );
}
