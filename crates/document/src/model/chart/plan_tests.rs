use super::*;
use crate::model::settings::FrameSize;

const FRAME: (u32, u32) = (1920, 1080);

fn spec(kind: ChartKind) -> ChartSpec {
    ChartSpec::fitting(
        kind,
        FrameSize::new(FRAME.0, FRAME.1).unwrap(),
        Default::default(),
    )
}

fn rows(values: &[f64]) -> Vec<ChartRow> {
    let row = |(index, value): (usize, &f64)| ChartRow {
        name: format!("City {index}"),
        value: *value,
    };
    values.iter().enumerate().map(row).collect()
}

/// Буква шириной в двадцать точек: надписи меряются без шрифтов.
fn planned(spec: &ChartSpec, values: &[f64]) -> Vec<PlannedPart> {
    plan(spec, &rows(values), &|text| {
        text.chars().count() as f32 * 20.0
    })
}

fn part(parts: &[PlannedPart], role: PartRole, index: usize) -> &PlannedPart {
    let slot = Slot { role, index };
    parts.iter().find(|part| part.slot == slot).unwrap()
}

fn sides(part: &PlannedPart) -> (f32, f32) {
    match part.content {
        PartContent::Box { width, height } => (width, height),
        _ => panic!("это не полоса"),
    }
}

#[test]
fn bars_are_as_long_as_their_numbers() {
    let spec = spec(ChartKind::Bars);
    let parts = planned(&spec, &[100.0, 50.0, 0.0]);
    let bar = |index| part(&parts, PartRole::Bar, index);
    let (whole, half, nothing) = (sides(bar(0)).0, sides(bar(1)).0, sides(bar(2)).0);
    assert!((whole - half * 2.0).abs() < 0.01 && nothing == 0.0);
    // Все растут от одной черты, а число стоит за краем полосы.
    let start = |index| bar(index).place.x - sides(bar(index)).0 / 2.0;
    assert!((start(0) - start(1)).abs() < 0.01);
    let value = part(&parts, PartRole::Value, 1);
    assert_eq!(value.beside.unwrap().0, bar(1).slot);
    // Диаграмма не шире, чем просили.
    let name = part(&parts, PartRole::Name, 0);
    let longest = parts.iter().map(|part| match &part.content {
        PartContent::Words { text, .. } => text.chars().count() as f32 * 20.0,
        _ => 0.0,
    });
    let longest = longest.fold(0.0, f32::max);
    assert!(name.place.x - longest >= -spec.width / 2.0 - 0.01);
}

#[test]
fn negative_numbers_go_the_other_way() {
    let parts = planned(&spec(ChartKind::Bars), &[30.0, -10.0]);
    let zero = part(&parts, PartRole::Axis, 0).place.x;
    let (up, down) = (
        part(&parts, PartRole::Bar, 0),
        part(&parts, PartRole::Bar, 1),
    );
    assert!(up.place.x > zero && down.place.x < zero);
    assert_eq!(down.beside.unwrap().1, Side::LeftOf);
    let parts = planned(&spec(ChartKind::Columns), &[30.0, -10.0]);
    let zero = part(&parts, PartRole::Axis, 0).place.y;
    let (up, down) = (
        part(&parts, PartRole::Bar, 0),
        part(&parts, PartRole::Bar, 1),
    );
    assert!(up.place.y < zero && down.place.y > zero);
}

/// Сколько бы строк ни пришло, полосы не выходят за рамку диаграммы.
#[test]
fn many_rows_still_fit() {
    for kind in ChartKind::ALL {
        let spec = spec(kind);
        let values: Vec<f64> = (1..=60).map(f64::from).collect();
        for part in planned(&spec, &values) {
            assert!(
                part.place.y.abs() <= spec.height / 2.0 + 1.0,
                "{kind:?} {part:?}"
            );
            assert!(
                part.place.x.abs() <= spec.width / 2.0 + 1.0,
                "{kind:?} {part:?}"
            );
        }
    }
}

#[test]
fn a_donut_closes_and_tells_shares() {
    let parts = planned(&spec(ChartKind::Donut), &[50.0, 30.0, 20.0]);
    let slices: Vec<_> = (0..3)
        .map(|index| match part(&parts, PartRole::Slice, index).content {
            PartContent::Slice { start, sweep, .. } => (start, sweep),
            _ => panic!("это не кусок кольца"),
        })
        .collect();
    assert_eq!(slices, [(0.0, 180.0), (180.0, 108.0), (288.0, 72.0)]);
    let PartContent::Words { text, .. } = &part(&parts, PartRole::Value, 1).content else {
        panic!("это не надпись");
    };
    assert_eq!(text, "30%");
}

#[test]
fn a_line_rises_with_its_numbers_and_thins_out_labels() {
    let spec = spec(ChartKind::Line);
    let parts = planned(&spec, &[1.0, 3.0, 2.0]);
    let height = |index| part(&parts, PartRole::Dot, index).place.y;
    assert!(height(1) < height(2) && height(2) < height(0));
    let values: Vec<f64> = (0..50).map(f64::from).collect();
    let parts = planned(&spec, &values);
    let names = parts.iter().filter(|part| part.slot.role == PartRole::Name);
    let names: Vec<_> = names.map(|part| part.slot.index).collect();
    assert!(names.len() < 25 && names.contains(&49), "{names:?}");
    // Точка проявляется не раньше, чем до неё дошла линия.
    let shown = |index| part(&parts, PartRole::Dot, index).grows.unwrap().1;
    assert!(shown(0) < shown(25) && shown(25) < shown(49));
}

#[test]
fn an_empty_table_draws_nothing() {
    for kind in ChartKind::ALL {
        assert!(planned(&spec(kind), &[]).is_empty());
        // Одни нули — тоже данные: ничего не делится на ноль.
        for part in planned(&spec(kind), &[0.0, 0.0]) {
            assert!(part.place.is_finite(), "{kind:?} {part:?}");
        }
    }
}
