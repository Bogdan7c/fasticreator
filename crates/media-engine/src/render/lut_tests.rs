//! Таблицы цвета от разбора до готового кадра. Ожидаемое считает крейт `color`, а не шейдер.
//! Файлы декодирует процессор, поэтому проверки идут и на программном Vulkan.
use super::*;
use crate::{test_support::*, timeline::*};
use color::{Lut, LutInput, Profile, Rgb};
use std::{path::PathBuf, sync::Arc};

/// Столбцов и строк в таблице цветов.
const COLUMNS: u32 = 8;
const ROWS: u32 = 4;

/// Клетки с известным сигналом: слева направо ярче, сверху вниз меняется оттенок.
fn chart() -> PathBuf {
    media(
        "lut-chart.mkv",
        "-f lavfi -i color=gray:s=640x360:r=30:d=1,format=yuv422p10le,\
setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709,\
geq=lum=64+876*(1+floor(X*8/W))/10:cb=512+(floor(Y*4/H)-1)*30:cr=512-(floor(Y*4/H)-1)*30 \
-c:v ffv1 -colorspace bt709 -color_range tv",
    )
}

fn cells() -> impl Iterator<Item = (u32, u32)> {
    (0..COLUMNS).flat_map(|column| (0..ROWS).map(move |row| (column, row)))
}

fn chart_signal(column: u32, row: u32) -> Rgb {
    let luma = f64::from(column + 1) / 10.0;
    let blue = (f64::from(row) - 1.0) * 30.0 / 896.0;
    // Обратный перевод YCbCr по BT.709.
    [
        luma - 1.5748 * blue,
        luma - 0.187_324 * blue + 0.468_124 * blue,
        luma + 1.8556 * blue,
    ]
}

/// Таблица, у которой ответ в каждой точке куба считает `color`.
fn cube(side: u32, head: &str, color: impl Fn(Rgb) -> Rgb) -> Arc<Lut> {
    let mut text = format!("{head}LUT_3D_SIZE {side}\n");
    let axis = |step: u32| f64::from(step) / f64::from(side - 1);
    for index in 0..side.pow(3) {
        let place = [index % side, index / side % side, index / (side * side)];
        let [red, green, blue] = color(place.map(axis));
        text += &format!("{red} {green} {blue}\n");
    }
    Arc::new(Lut::from_cube_file("test".into(), &text).unwrap())
}

fn draw(profile: Option<Profile>, effects: Vec<VideoEffect>) -> Pixels {
    let mut source = segment(chart(), 0.0);
    source.profile = profile;
    let mut shown = clip(1, VisualContent::Media(source), VisualStyle::default());
    shown.effects = effects.into();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline(vec![vec![shown]]), seconds(0.5), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn effect(table: Arc<Lut>, input: LutInput, strength: f64) -> VideoEffect {
    VideoEffect::Lut {
        table,
        input,
        strength,
    }
}

fn check(pixels: &Pixels, expected: impl Fn(Rgb) -> Rgb, what: &str) {
    for (column, row) in cells() {
        let middle = |index: u32, count: u32| (f64::from(index) + 0.5) / f64::from(count);
        let actual = pixels.at(middle(column, COLUMNS), middle(row, ROWS));
        let expected = expected(chart_signal(column, row))
            .map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8);
        let gap = actual.iter().zip(expected).map(|(a, b)| a.abs_diff(b));
        assert!(
            gap.max() <= Some(2),
            "{what}, клетка {column} {row}: {actual:?} вместо {expected:?}"
        );
    }
}

/// Кривая, куб и обе ступени вместе, в том числе со своими границами входа.
#[test]
fn every_kind_of_table_matches_its_formula() {
    let bend = |[red, green, blue]: Rgb| [green * green, 1.0 - red, (red + blue) / 2.0];
    let domain = "DOMAIN_MIN -0.2 0 0.1\nDOMAIN_MAX 1.5 1 0.9\n";
    // Точек больше, чем помещается в одну строку текстуры.
    let long: String = (0..5000)
        .map(|index| f64::from(index) / 4999.0)
        .map(|place| format!("{} {} {}\n", place.sqrt(), place, 1.0 - place))
        .collect();
    let curve = |head: &str| format!("LUT_1D_SIZE 5000\n{head}{long}");
    let curve_alone = Lut::from_cube_file("curve".into(), &curve(domain)).unwrap();
    let both = {
        let head = "LUT_1D_SIZE 3\nLUT_1D_INPUT_RANGE 0 1.2\nLUT_3D_INPUT_RANGE 0 2\n";
        let mut text = format!("LUT_3D_SIZE 5\n{head}0 0 0\n0.4 1 0.2\n2 1.8 1\n");
        for index in 0..125 {
            let axis = |step: u32| f64::from(step) / 4.0;
            let place = [index % 5, index / 5 % 5, index / 25].map(axis);
            let [red, green, blue] = bend(place);
            text += &format!("{red} {green} {blue}\n");
        }
        Lut::from_cube_file("both".into(), &text).unwrap()
    };
    for (what, table) in [
        ("куб", cube(9, "", bend)),
        ("куб с границами", cube(17, domain, bend)),
        ("кривая", Arc::new(curve_alone)),
        ("кривая и куб", Arc::new(both)),
    ] {
        let pixels = draw(None, vec![effect(table.clone(), LutInput::Screen, 1.0)]);
        check(&pixels, |signal| table.apply(signal), what);
    }
}

#[test]
fn strength_mixes_the_table_with_the_picture() {
    let swap = cube(2, "", |[red, green, blue]| [blue, red, 1.0 - green]);
    for strength in [0.0, 0.25, 1.0] {
        let pixels = draw(None, vec![effect(swap.clone(), LutInput::Screen, strength)]);
        let expected = |signal: Rgb| {
            let changed = swap.apply(signal);
            std::array::from_fn(|n| signal[n] + (changed[n] - signal[n]) * strength)
        };
        check(&pixels, expected, &format!("сила {strength}"));
    }
}

/// Таблица, проявляющая Log, получает от проявленного клипа ровно те числа, что писала камера.
/// Таблица здесь ничего не меняет, поэтому на экране виден её вход.
#[test]
fn a_developed_clip_reaches_the_table_as_the_camera_wrote_it() {
    let same = cube(2, "", |color| color);
    for profile in Profile::ALL.into_iter().filter(|profile| profile.is_log()) {
        let table = effect(same.clone(), LutInput::Log(profile), 1.0);
        let pixels = draw(Some(profile), vec![table]);
        let (scale, shift) = profile.recording().levels.from_signal(false);
        let written = |signal: Rgb| signal.map(|value| value * scale + shift);
        check(&pixels, written, profile.label());
    }
}

/// Проявить клип и отдать его таблице — то же, что отдать таблице непроявленный файл.
#[test]
fn a_developing_table_works_the_same_with_and_without_a_profile() {
    let contrast = cube(33, "", |color| {
        color.map(|value| ((value - 0.1) * 1.6).clamp(0.0, 1.0))
    });
    let raw = draw(None, vec![effect(contrast.clone(), LutInput::Screen, 1.0)]);
    let log = LutInput::Log(Profile::LogC3);
    let developed = draw(
        Some(Profile::LogC3),
        vec![effect(contrast.clone(), log, 1.0)],
    );
    check(&raw, |signal| contrast.apply(signal), "без профиля");
    check(&developed, |signal| contrast.apply(signal), "с профилем");
}

/// Таблицу поменяли на стоящем кадре, а прежнюю забыли: новая не путается с ней.
#[test]
fn a_replaced_table_is_not_mistaken_for_the_old_one() {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    for step in 0..6 {
        let level = f64::from(step) / 5.0;
        let table = effect(cube(2, "", |_| [level; 3]), LutInput::Screen, 1.0);
        let mut shown = clip(
            1,
            VisualContent::Media(segment(chart(), 0.0)),
            VisualStyle::default(),
        );
        shown.effects = vec![table].into();
        let timeline = timeline(vec![vec![shown]]);
        let frame = renderer.render(&timeline, seconds(0.5), CANVAS).unwrap();
        assert_color(
            read_pixels(&frame).at(0.5, 0.5),
            [(level * 255.0).round() as u8; 3],
        );
    }
}
