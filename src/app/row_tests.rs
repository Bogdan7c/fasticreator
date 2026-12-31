//! «По одному на строку» глазами человека: графика, таблица рядом, строка в плеере, клипы и набор видео.
use super::editing_tests::{Window, seconds};
use crate::{
    editor::{CompoundEdit, EditorCommand},
    model::{
        ids::ClipId,
        project::{ClipSpec, LinkPolicy},
        table::TableSpec,
        time::TimeRange,
    },
    test_support::TempDir,
    ui::inspector::LivePreview,
};
use egui::Vec2;
use egui_kittest::kittest::Queryable as _;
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
    let asks = "This file already exists. Export again to replace it.";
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
