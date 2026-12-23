//! Кривая, градиент и сетка в том виде, в котором их читает `tables.wgsl`.
use super::fusion::{Table, TableKind};
use effect_catalog::{ColorSpace, Curve, Gradient, Grid, WarperKnob};
use gpu::EmbeddedShader;

pub(super) const HELPERS: EmbeddedShader = EmbeddedShader {
    file: "tables.wgsl",
    text: include_str!("shaders/tables.wgsl"),
};

/// Высот в таблице кривой; между ними видеокарта проводит прямую. Наибольшая ошибка обычной
/// кривой контраста — меньше ступени десятибитного цвета.
const CURVE_SAMPLES: usize = 256;

/// Размеры таблиц для шейдера.
pub(super) fn constants() -> String {
    format!(
        "const CURVE_SAMPLES = {CURVE_SAMPLES}.0;\nconst GRADIENT_STOPS = {}u;\n\
         const WARPER_REACH = {:?};",
        Gradient::MOST_STOPS,
        WarperKnob::REACH
    )
}

pub(super) fn of_curve(curve: &Curve) -> Table {
    let height = |sample: usize| curve.value_at(sample as f32 / (CURVE_SAMPLES - 1) as f32);
    let rows = (0..CURVE_SAMPLES / 4).map(|row| std::array::from_fn(|part| height(row * 4 + part)));
    Table::new(TableKind::Curve, rows)
}

/// Число цветов, а за ним каждый цвет и его место.
pub(super) fn of_gradient(gradient: &Gradient, space: ColorSpace) -> Table {
    let stops = gradient.stops();
    let header = [stops.len() as f32, 0.0, 0.0, 0.0];
    let stops = stops
        .iter()
        .flat_map(|stop| [in_space(space, stop.color), [stop.at, 0.0, 0.0, 0.0]]);
    Table::new(TableKind::Gradient, [header].into_iter().chain(stops))
}

/// Столбцы, строки и сдвинут ли хоть один узел, а за ними сдвиги.
pub(super) fn of_grid(grid: &Grid) -> Table {
    let [columns, rows] = grid.size();
    let is_moved = grid.shifts().iter().flatten().any(|part| *part != 0.0);
    let is_moved = f32::from(u8::from(is_moved));
    let header = [columns as f32, rows as f32, is_moved, 0.0];
    let shifts = grid.shifts().iter().map(|[x, y]| [*x, *y, 0.0, 0.0]);
    Table::new(TableKind::Grid, [header].into_iter().chain(shifts))
}

/// Цвет хранится таким, каким его видно на экране, а шейдер получает его в том виде, в котором
/// считает. На прозрачность он не умножен.
pub(super) fn in_space(space: ColorSpace, [red, green, blue, alpha]: [f32; 4]) -> [f32; 4] {
    let channel = |signal: f32| match space {
        ColorSpace::Light => color::decode(f64::from(signal)) as f32,
        // Шкала глаза у белого и темнее совпадает с сигналом экрана.
        ColorSpace::Grade | ColorSpace::Screen => signal,
    };
    [channel(red), channel(green), channel(blue), alpha]
}
