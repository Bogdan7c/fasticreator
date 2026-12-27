use super::*;
use crate::model::{
    chart::{ChartInk, ChartOrder},
    ids::TableId,
    project::{CellEdit, ClipContent, TableEdit, TableOutcome},
    repaint::Shade,
    table::TableSpec,
};

const ORANGE: Shade = Shade([255, 122, 61]);
const WHITE: Shade = Shade([230, 230, 234]);

fn ink(series: &[Shade]) -> ChartInk {
    ChartInk {
        axis: Shade([107, 109, 122]),
        series: series.to_vec(),
    }
}

struct Office {
    project: Project,
    table: TableId,
    chart: CompoundId,
}

impl Office {
    fn new(kind: ChartKind) -> Self {
        let mut project = Project::new(Default::default());
        let sheet = "City\tPeople\nKyiv\t100\nLviv\t50\nOdesa\t25";
        let spec = TableSpec {
            name: "cities".to_owned(),
            sheet: sheets::read_cells(sheet).unwrap().sheet,
            ..TableSpec::default()
        };
        let Ok(TableOutcome::Added(table)) =
            project.edit_table(TableEdit::Add(spec), &Knowledge::default())
        else {
            panic!("таблица не завелась");
        };
        let frame = project.settings().frame_size();
        let spec = ChartSpec {
            table: Some(table),
            names: "City".to_owned(),
            values: "People".to_owned(),
            ..ChartSpec::fitting(kind, frame, ink(&[ORANGE, WHITE]))
        };
        let length = Time::from_ticks(TICKS_PER_SECOND * 4);
        let chart = project
            .add_chart("People", spec, length, &Knowledge::default())
            .unwrap();
        project.tie_together(&Knowledge::default());
        Self {
            project,
            table,
            chart,
        }
    }

    fn cells(&mut self, edit: CellEdit) {
        let table = self.table;
        self.project
            .edit_table(TableEdit::Cells { table, edit }, &Knowledge::default())
            .unwrap();
        self.project.tie_together(&Knowledge::default());
    }

    fn write(&mut self, row: usize, column: usize, text: &str) {
        let text = text.to_owned();
        self.cells(CellEdit::Write { row, column, text });
    }

    fn part(&self, role: PartRole, index: usize) -> Option<&Clip> {
        let chart = self.project.compound(self.chart)?.chart()?;
        let clip = chart.clips.get(&Slot { role, index })?;
        self.project
            .clip_in(SequenceId::Compound(self.chart), *clip)
    }

    fn width(&self, index: usize) -> f32 {
        let end = Time::from_ticks(TICKS_PER_SECOND * 3);
        let shape = self.part(PartRole::Bar, index).unwrap().shape().unwrap();
        shape
            .value_at(ShapeKnob::Width.id(), end)
            .unwrap()
            .number()
            .unwrap()
    }

    fn words(&self, role: PartRole, index: usize) -> &str {
        match self.part(role, index).unwrap().content() {
            ClipContent::Text { text } => text,
            _ => panic!("это не надпись"),
        }
    }

    fn inside(&mut self, edit: impl FnOnce(&mut Project)) {
        let sequence = SequenceId::Compound(self.chart);
        self.project.in_sequence(sequence, edit).unwrap();
    }
}

#[test]
fn a_changed_cell_changes_only_its_bar() {
    let mut office = Office::new(ChartKind::Bars);
    assert!((office.width(0) - office.width(1) * 2.0).abs() < 0.1);
    let before = office.width(0);
    // Цвет и сдвиг поставлены рукой.
    let bar = office.part(PartRole::Bar, 1).unwrap().id();
    office.inside(|project| {
        let clip = project.editable_clip_mut(bar).unwrap();
        clip.style.pos_y += 7.0;
        let red = KnobValue::Color([1.0, 0.0, 0.0, 1.0]);
        clip.change_shape(|shape| shape.set_constant(ShapeKnob::FillColor.id(), &red));
    });
    let place = office.part(PartRole::Bar, 1).unwrap().style().pos_y;
    office.write(1, 1, "75");
    assert!((office.width(1) - before * 0.75).abs() < 0.5);
    assert!((office.width(0) - before).abs() < 0.5);
    assert_eq!(office.words(PartRole::Value, 1), "75");
    let bar = office.part(PartRole::Bar, 1).unwrap();
    assert_eq!(bar.style().pos_y, place);
    let fill = bar.shape().unwrap().constant(ShapeKnob::FillColor.id());
    assert_eq!(fill, Some(&KnobValue::Color([1.0, 0.0, 0.0, 1.0])));
    // Полоса по-прежнему растёт с нуля.
    let shape = bar.shape().unwrap();
    let start = shape.value_at(ShapeKnob::Width.id(), Time::ZERO).unwrap();
    assert_eq!(start.number(), Some(0.0));
}

#[test]
fn rows_come_and_go_with_their_parts() {
    let mut office = Office::new(ChartKind::Bars);
    let count = |office: &Office| {
        let montage = office.project.montage(SequenceId::Compound(office.chart));
        montage.unwrap().clips().count()
    };
    assert_eq!(count(&office), 1 + 3 * 3);
    office.cells(CellEdit::Paste {
        row: 3,
        column: 0,
        cells: vec![vec!["Dnipro".to_owned(), "80".to_owned()]],
    });
    assert_eq!(count(&office), 1 + 4 * 3);
    // Новая полоса выглядит, как соседка, а не как первая.
    let color = |index| {
        let shape = office.part(PartRole::Bar, index).unwrap().shape().unwrap();
        shape.constant(ShapeKnob::FillColor.id()).cloned().unwrap()
    };
    assert_eq!(color(3), color(1));
    assert_ne!(color(3), color(0));
    office.cells(CellEdit::RemoveRow(0));
    office.cells(CellEdit::RemoveRow(0));
    assert_eq!(count(&office), 1 + 2 * 3);
    assert_eq!(office.words(PartRole::Name, 0), "Odesa");
    let montage = office
        .project
        .montage(SequenceId::Compound(office.chart))
        .unwrap();
    assert_eq!(
        montage.tracks().len(),
        1 + 2 * 3,
        "пустых дорожек не остаётся"
    );
}

#[test]
fn a_part_removed_by_hand_does_not_return() {
    let mut office = Office::new(ChartKind::Bars);
    let value = office.part(PartRole::Value, 2).unwrap().id();
    office.inside(|project| {
        let links = LinkPolicy::IgnoreLinks;
        project
            .delete_clips(&[value], GapPolicy::Keep, links, &Knowledge::default())
            .unwrap();
    });
    office.write(2, 1, "30");
    assert!(office.part(PartRole::Value, 2).is_none());
    assert!(office.part(PartRole::Bar, 2).is_some());
}

#[test]
fn settings_rebuild_the_picture() {
    let mut office = Office::new(ChartKind::Bars);
    let spec = |office: &Office| {
        let entry = office.project.compound(office.chart).unwrap();
        entry.chart().unwrap().spec.clone()
    };
    let sorted = ChartSpec {
        order: ChartOrder::SmallestFirst,
        growth: None,
        ..spec(&office)
    };
    office
        .project
        .edit_chart(office.chart, sorted, &Knowledge::default())
        .unwrap();
    assert_eq!(office.words(PartRole::Name, 0), "Odesa");
    let bar = office.part(PartRole::Bar, 0).unwrap().shape().unwrap();
    assert!(!bar.changes_over_time(), "рост выключен");
    assert!(
        office
            .project
            .compound(office.chart)
            .unwrap()
            .ends()
            .is_none()
    );
    for kind in [ChartKind::Columns, ChartKind::Line, ChartKind::Donut] {
        let other = ChartSpec {
            kind,
            ..ChartSpec {
                table: Some(office.table),
                names: "City".to_owned(),
                values: "People".to_owned(),
                ..ChartSpec::fitting(kind, office.project.settings().frame_size(), ink(&[ORANGE]))
            }
        };
        office
            .project
            .edit_chart(office.chart, other, &Knowledge::default())
            .unwrap();
        assert!(office.part(PartRole::Name, 2).is_some(), "{kind:?}");
    }
    assert!(office.part(PartRole::Bar, 0).is_none());
    assert!(office.part(PartRole::Slice, 2).is_some());
}

#[test]
fn a_renamed_column_is_still_found() {
    let mut office = Office::new(ChartKind::Columns);
    office.cells(CellEdit::RenameColumn {
        column: 1,
        name: "Residents".to_owned(),
    });
    office.write(0, 1, "500");
    assert_eq!(office.words(PartRole::Value, 0), "500");
}

/// Числа ушли или таблицу убрали: последняя картинка остаётся. Вернулись — обновляется она же.
#[test]
fn a_lost_table_leaves_the_last_picture() {
    let mut office = Office::new(ChartKind::Bars);
    let replace = |text: &str| CellEdit::Replace(sheets::read_cells(text).unwrap().sheet);
    let bar = office.part(PartRole::Bar, 0).unwrap().id();
    office.cells(replace("City\tPeople\nKyiv\tnone"));
    assert_eq!(office.words(PartRole::Value, 0), "100");
    office.cells(replace("City\tPeople\nKyiv\t7"));
    assert_eq!(office.words(PartRole::Value, 0), "7");
    assert_eq!(office.part(PartRole::Bar, 0).unwrap().id(), bar);
    let montage = office.project.montage(SequenceId::Compound(office.chart));
    assert_eq!(montage.unwrap().clips().count(), 1 + 3);
    let table = office.table;
    office
        .project
        .edit_table(TableEdit::Remove(table), &Knowledge::default())
        .unwrap();
    assert_eq!(office.words(PartRole::Value, 0), "7");
}

/// Снаружи у диаграммы одна ручка на все полосы, а надписи туда не выносятся.
#[test]
fn outside_there_is_one_knob_for_all_bars() {
    let mut office = Office::new(ChartKind::Bars);
    let names = |office: &Office| {
        let entry = office.project.compound(office.chart).unwrap();
        let knobs = entry.outside().iter();
        knobs
            .map(|knob| (knob.name.clone().unwrap(), knob.sockets.len()))
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&office), [("Corners".to_owned(), 3)]);
    office.cells(CellEdit::RemoveRow(1));
    assert_eq!(names(&office), [("Corners".to_owned(), 2)]);
}

/// Строк много, а графика короткая: последняя полоса всё равно успевает вырасти.
#[test]
fn growth_fits_into_a_short_graphic() {
    let mut office = Office::new(ChartKind::Bars);
    let entry = office.project.compound(office.chart).unwrap();
    let (length, mut spec) = (entry.length(), entry.chart().unwrap().spec.clone());
    let slow = Time::from_ticks(TICKS_PER_SECOND * 10);
    spec.growth = Some(crate::model::chart::Growth {
        length: slow,
        step: slow,
    });
    office
        .project
        .edit_chart(office.chart, spec, &Knowledge::default())
        .unwrap();
    let entry = office.project.compound(office.chart).unwrap();
    assert_eq!(entry.ends().unwrap().entrance, length);
}

/// Полосы стали столбцами, линией и кольцом: надписи стоят по-новому, а шрифт, выбранный рукой, остался.
#[test]
fn another_kind_moves_the_words_and_keeps_their_font() {
    let mut office = Office::new(ChartKind::Bars);
    let name = office.part(PartRole::Name, 0).unwrap().id();
    office.inside(|project| {
        let size = TextEdit::Values(vec![(TextParameter::Size, 50.0)]);
        project
            .edit_clip_text(name, size, &Knowledge::default())
            .unwrap();
    });
    let frame = office.project.settings().frame_size();
    for (kind, alignment) in [
        (ChartKind::Columns, TextAlignment::Center),
        (ChartKind::Line, TextAlignment::Center),
        (ChartKind::Donut, TextAlignment::Left),
        (ChartKind::Bars, TextAlignment::Right),
    ] {
        let entry = office.project.compound(office.chart).unwrap();
        let spec = entry.chart().unwrap().spec.clone().turned_into(kind, frame);
        office
            .project
            .edit_chart(office.chart, spec, &Knowledge::default())
            .unwrap();
        let title = office.part(PartRole::Name, 0).unwrap();
        assert_eq!(title.id(), name, "{kind:?}");
        let style = title.text_presentation().unwrap().style();
        assert_eq!(style.format.alignment, alignment, "{kind:?}");
        assert_eq!(style.format.size, 50.0, "{kind:?}");
    }
    // Цвета в списке кольца — его цвета, а не точки прежней линии.
    let entry = office.project.compound(office.chart).unwrap();
    let spec = entry.chart().unwrap().spec.clone();
    let line = spec.clone().turned_into(ChartKind::Line, frame);
    office
        .project
        .edit_chart(office.chart, line, &Knowledge::default())
        .unwrap();
    let donut = spec.turned_into(ChartKind::Donut, frame);
    office
        .project
        .edit_chart(office.chart, donut, &Knowledge::default())
        .unwrap();
    let fill = |role, index| {
        let shape = office.part(role, index).unwrap().shape().unwrap();
        shape.constant(ShapeKnob::FillColor.id()).cloned()
    };
    assert_eq!(fill(PartRole::Dot, 1), fill(PartRole::Slice, 1));
    assert_ne!(fill(PartRole::Dot, 1), fill(PartRole::Dot, 0));
}

/// Диаграмму можно сжать до точки: место под подпись всё равно остаётся таким, какое разрешает ручка титра. Меньшее файл
/// при открытии поправил бы сам, и диаграмма вернулась бы другой.
#[test]
fn a_squeezed_chart_keeps_words_the_file_can_hold() {
    for kind in ChartKind::ALL {
        let mut office = Office::new(kind);
        let entry = office.project.compound(office.chart).unwrap();
        let spec = ChartSpec {
            width: 0.0,
            ..entry.chart().unwrap().spec.clone()
        };
        let length = Time::from_ticks(TICKS_PER_SECOND);
        let squeezed = office
            .project
            .add_chart("Squeezed", spec, length, &Knowledge::default());
        office.chart = squeezed.unwrap();
        let inside = SequenceId::Compound(office.chart);
        let chart = office.project.compound(office.chart).unwrap();
        let clips = chart.chart().unwrap().clips.values();
        let clips = clips.filter_map(|clip| office.project.clip_in(inside, *clip));
        let words = clips.filter_map(|clip| Some(clip.text_presentation()?.style().clone()));
        for style in words {
            let mut again = style.clone();
            let longest = TextParameter::Longest;
            longest.write(&mut again, longest.read(&style));
            assert_eq!(again, style, "{kind:?}");
        }
    }
}
