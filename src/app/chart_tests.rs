//! Диаграмма глазами человека: плитка, таблица под рукой, настройки в инспекторе и отмена одним шагом.
use super::editing_tests::Window;
use crate::{
    editor::{CompoundEdit, EditorCommand},
    library::LibraryTab,
    model::{
        chart::{Chart, ChartKind, ChartOrder},
        project::{CellEdit, TableEdit},
        time::Time,
    },
};
use egui::{Modifiers, Vec2};
use egui_kittest::kittest::Queryable as _;

fn studio() -> Window {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1000.0));
    window.app().state.library.tab = LibraryTab::Graphics;
    window.app().follow_motion_settings();
    window.settle();
    window
}

fn chart(window: &mut Window) -> Option<Chart> {
    let compounds = window.app().document().compounds();
    compounds.iter().find_map(|entry| entry.chart()).cloned()
}

fn clips(window: &mut Window) -> usize {
    let tracks = window.app().document().tracks();
    tracks.iter().map(|track| track.clips().len()).sum()
}

#[test]
fn a_tile_makes_a_chart_with_its_own_numbers_in_one_step() {
    let mut window = studio();
    let before = window.app().document().clone();
    let count = clips(&mut window);
    window.click_control("Bars");
    assert_eq!(clips(&mut window), count + 1);
    let drawn = chart(&mut window).expect("диаграмма есть");
    assert_eq!(drawn.rows.len(), 4);
    assert_eq!(window.app().document().tables().iter().count(), 1);
    window.press(Modifiers::CTRL, egui::Key::Z);
    assert!(
        *window.app().document() == before,
        "одна отмена убирает всё"
    );
}

/// Вторая диаграмма берёт ту же таблицу, а не заводит новую; правка ячейки меняет обе.
#[test]
fn a_cell_changes_every_chart_of_its_table() {
    let mut window = studio();
    window.click_control("Bars");
    window.click_control("Donut");
    let document = window.app().document();
    assert_eq!(document.tables().iter().count(), 1);
    let table = document.tables().iter().next().unwrap().id();
    let edit = CellEdit::Write {
        row: 0,
        column: 1,
        text: "100".to_owned(),
    };
    let edit = TableEdit::Cells { table, edit };
    window.app().apply_command(EditorCommand::EditTable(edit));
    window.settle();
    let compounds = window.app().document().compounds().iter();
    let charts: Vec<_> = compounds.filter_map(|entry| entry.chart()).collect();
    assert_eq!(charts.len(), 2);
    for chart in charts {
        assert!(chart.rows.iter().any(|row| row.value == 100.0));
    }
}

fn choose_kind(window: &mut Window, kind: ChartKind) {
    let entry = window.app().document().compounds().iter().next().unwrap();
    let (compound, spec) = (entry.id(), entry.chart().unwrap().spec.clone());
    let frame = window.app().document().settings().frame_size();
    let spec = Box::new(spec.turned_into(kind, frame));
    let edit = CompoundEdit::EditChart { compound, spec };
    window.app().apply_command(EditorCommand::Compound(edit));
    window.settle();
}

#[test]
fn the_inspector_changes_the_chart() {
    let mut window = studio();
    window.click_control("Bars");
    window.harness.get_by_value("As in table").click();
    window.settle();
    window.click("Largest first");
    assert_eq!(
        chart(&mut window).unwrap().spec.order,
        ChartOrder::LargestFirst
    );
    assert_eq!(chart(&mut window).unwrap().rows[0].name, "Winter");
    choose_kind(&mut window, ChartKind::Columns);
    assert_eq!(chart(&mut window).unwrap().spec.kind, ChartKind::Columns);
    window.press(Modifiers::CTRL, egui::Key::Z);
    assert_eq!(chart(&mut window).unwrap().spec.kind, ChartKind::Bars);
}

/// Слова вокруг числа набирают по букве, а отменяют разом.
#[test]
fn words_around_the_number_are_one_step() {
    let mut window = studio();
    window.click_control("Bars");
    window.click_control("Before");
    for letter in ["U", "S", "$"] {
        window.harness.event(egui::Event::Text(letter.to_owned()));
        window.settle();
    }
    assert_eq!(chart(&mut window).unwrap().spec.number.before, "US$");
    window.app().controller.undo().unwrap();
    window.settle();
    assert_eq!(chart(&mut window).unwrap().spec.number.before, "");
}

#[test]
fn the_counter_tile_runs_at_once() {
    let mut window = studio();
    let count = clips(&mut window);
    window.click_control("Counter");
    assert_eq!(clips(&mut window), count + 1);
    let document = window.app().document();
    let mut titles = document.tracks().iter().flat_map(|track| track.clips());
    let title = titles.find_map(|clip| clip.text_presentation()).unwrap();
    assert!(title.style().counter.enabled && title.changes_over_time());
    // Показ нового счётчика доходит до готового числа, а не бросает его на полпути.
    let shown = window.app().growth_range().expect("счётчик выделен");
    let counted = window.app().state.count_length;
    assert!(shown.duration() > counted, "{shown:?} короче {counted:?}");
}

/// Каждая плитка показывает, как она появляется, до последнего столбика: в первом кадре её не видно.
#[test]
fn a_new_chart_shows_its_whole_growth() {
    for tile in ["Bars", "Line chart", "Donut"] {
        let mut window = studio();
        window.click_control(tile);
        let shown = window.app().growth_range().expect(tile);
        let document = window.app().document();
        let mut charts = document.compounds().iter();
        let chart = charts.find(|entry| entry.chart().is_some()).unwrap();
        let entrance = document.graphic_ends(chart.id()).unwrap().entrance;
        assert!(
            entrance > Time::ZERO && shown.duration() > entrance,
            "{tile}"
        );
    }
}
