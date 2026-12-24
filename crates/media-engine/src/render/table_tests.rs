//! Кривая, градиент и сетка доходят до картинки: видеокарта считает то же, что и описание.
use super::{
    catalog_tests::{answer, draw, failure, id, knob, offline, pixel, single},
    fusion::bench::{Drawn, SIZE},
};
use effect_catalog::Settings;
use property::{Curve, Gradient, GradientStop, Grid, KnobValue};

/// Ответ шейдера в точке, от нуля до единицы.
fn level(drawn: &Drawn, [x, y]: [u32; 2], channel: usize) -> f32 {
    f32::from(pixel(drawn, x, y)[channel]) / 255.0
}

/// Середина точки в долях картинки.
fn place([x, y]: [u32; 2]) -> [f32; 2] {
    let share = |point: u32, side: u32| (point as f32 + 0.5) / side as f32;
    [share(x, SIZE.width), share(y, SIZE.height)]
}

/// Несколько точек по диагонали картинки.
fn diagonal() -> impl Iterator<Item = [u32; 2]> {
    const COUNT: u32 = 9;
    (0..COUNT).map(|step| [SIZE.width, SIZE.height].map(|side| (side - 1) * step / (COUNT - 1)))
}

fn tuned(settings: Settings, name: &str, value: KnobValue) -> Settings {
    settings.with_value(id(name), &value).unwrap()
}

#[test]
fn a_curve_bends_the_picture_and_goes_straight_beyond_its_edges() {
    let mut bench = offline();
    let knobs = knob("tone", "type = \"curve\"") + &knob("other", "type = \"curve\"");
    // Вторая кривая проверяет, что таблицы лежат рядом и не путаются.
    let shader = answer(
        "tone: Curve, other: Curve",
        "curve_at(p.tone, at.uv.x), curve_at(p.other, at.uv.x), curve_at(p.other, 1.5) * 0.5",
    );
    let bent = Curve::new(vec![[0.1, 0.2], [0.4, 0.9], [0.8, 0.3]]).unwrap();
    let settings = tuned(
        single(&shader, &knobs, ""),
        "tone",
        KnobValue::Curve(bent.clone()),
    );
    let drawn = draw(&mut bench, &settings);
    for point in diagonal() {
        let [x, _] = place(point);
        let (tone, other) = (level(&drawn, point, 0), level(&drawn, point, 1));
        assert!((tone - bent.value_at(x)).abs() < 0.006, "{x}: {tone}");
        assert!((other - x).abs() < 0.006, "прямая ничего не меняет");
        assert!((level(&drawn, point, 2) - 0.75).abs() < 0.006);
    }
}

#[test]
fn a_gradient_flows_and_keeps_its_hard_edge() {
    let mut bench = offline();
    let fields = "type = \"gradient\"\nspace = \"screen\"\nopacity = true\n\
                  default = [{ at = 0, color = \"#000000\" }, { at = 1, color = \"#ffffff\" }]";
    let shader = answer("map: Gradient", "gradient_at(p.map, at.uv.x).rga");
    let stop = |at, color| GradientStop { at, color };
    let gradient = Gradient::new(vec![
        stop(0.2, [0.0, 0.0, 0.0, 1.0]),
        stop(0.5, [1.0, 0.2, 0.0, 1.0]),
        stop(0.5, [0.0, 0.8, 0.0, 0.4]),
        stop(0.9, [1.0, 1.0, 0.0, 0.0]),
    ])
    .unwrap();
    let settings = single(&shader, &knob("map", fields), "");
    let value = KnobValue::Gradient(gradient.clone());
    let drawn = draw(&mut bench, &tuned(settings, "map", value));
    for x in 0..SIZE.width {
        let [red, green, _, alpha] = gradient.color_at(place([x, 0])[0]);
        for (channel, wanted) in [red, green, alpha].into_iter().enumerate() {
            let seen = level(&drawn, [x, 0], channel);
            assert!((seen - wanted).abs() < 0.006, "{x}, {channel}: {seen}");
        }
    }
}

#[test]
fn a_grid_passes_through_its_nodes() {
    let mut bench = offline();
    let shader = answer(
        "mesh: Grid",
        "grid_at(p.mesh, at.uv) + 0.5, grid_at(p.mesh, vec2f(0.5, 1.0)).x + 0.5",
    );
    let settings = single(&shader, &knob("mesh", "type = \"grid\"\nsize = [3, 2]"), "");
    let calm = draw(&mut bench, &settings);
    for point in diagonal() {
        assert_eq!(pixel(&calm, point[0], point[1])[..3], [128; 3]);
    }
    let mut shifts = vec![[0.0; 2]; 6];
    shifts[0] = [0.4, -0.2];
    shifts[4] = [-0.3, 0.1];
    let grid = KnobValue::Grid(Grid::new([3, 2], shifts).unwrap());
    let moved = draw(&mut bench, &tuned(settings, "mesh", grid));
    let near = |seen: f32, wanted: f32| assert!((seen - wanted).abs() < 0.03, "{seen} {wanted}");
    near(level(&moved, [0, 0], 0), 0.9);
    near(level(&moved, [0, 0], 1), 0.3);
    near(level(&moved, [SIZE.width - 1, 0], 0), 0.5);
    near(level(&moved, [5, 5], 2), 0.2);
}

/// Чтение за концом буфера упирается в его край, а не в чужую память.
#[test]
fn a_made_up_table_cannot_reach_beyond_the_buffer() {
    let mut bench = offline();
    let shader = answer(
        "tone: Curve",
        "curve_at(Curve(4.0e9), 0.5) + grid_at(Grid(3.0e9), at.uv).x, p.tone.curve, 0.0",
    );
    let _ = draw(
        &mut bench,
        &single(&shader, &knob("tone", "type = \"curve\""), ""),
    );
}

#[test]
fn a_field_of_another_kind_is_named() {
    let mut bench = offline();
    let mut reason = |field: &str, knobs: &str| {
        let shader = answer(field, "vec3f(0.5)");
        failure(&mut bench, single(&shader, knobs, ""))
    };
    let curve = knob("tone", "type = \"curve\"");
    let number = knob("tone", "type = \"float\"\ndefault = 1\nslider = [0, 2]");
    let said = reason("tone: f32", &curve);
    assert!(
        said.contains("`tone` is `f32`") && said.contains("gives `Curve`"),
        "{said}"
    );
    let said = reason("tone: Gradient", &curve);
    assert!(said.contains("`tone` is `Gradient`"), "{said}");
    let said = reason("tone: Curve", &number);
    assert!(said.contains("gives `f32`"), "{said}");
    let said = reason("tone: mat2x2f", &number);
    assert!(said.contains("must be"), "{said}");

    let mut bench = offline();
    let peeking = "fn pixel(color: Screen, at: Place) -> Screen { return program.tables[9]; }";
    let said = failure(&mut bench, single(peeking, "", ""));
    assert!(
        said.contains("`program` is reserved") || said.contains("program is reserved"),
        "{said}"
    );
}
