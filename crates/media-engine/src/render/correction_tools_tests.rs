//! Кривые, диапазоны и сетка цвета внутри правки: что видно на экране.
use super::correction_tests::{corrected, gray, lift, light, ramp, two_colours};
use crate::{scopes::chroma, test_support::*};
use effect_catalog::{Curve, CurveEnds, Grid, KnobValue, WarperKnob};
use std::path::PathBuf;

/// Места кирпичного и бирюзового на картинке [`two_colours`].
const BRICK: f64 = 0.25;
const TEAL: f64 = 0.75;

fn curve(points: &[[f32; 2]]) -> KnobValue {
    KnobValue::Curve(Curve::new(points.to_vec()).unwrap())
}

/// Кривая по кругу оттенков с одним холмом высотой `height` на месте `place`.
fn hill(place: f64, height: f32) -> KnobValue {
    let place = place as f32;
    let around = [place - 0.12, place, place + 0.12].map(|x| x.rem_euclid(1.0));
    let mut points: Vec<_> = around.into_iter().zip([0.0, height, 0.0]).collect();
    points.sort_by(|(left, _), (right, _)| left.total_cmp(right));
    let points = points.into_iter().map(|(x, y)| [x, y]).collect();
    KnobValue::Curve(Curve::with_ends(points, CurveEnds::Joined).unwrap())
}

fn colour(pixels: &Pixels, x: f64) -> [f64; 3] {
    pixels.at(x, 0.5).map(|part| f64::from(part) / 255.0)
}

/// Оттенок, насыщенность и яркость так, как их различает глаз.
fn seen(pixels: &Pixels, x: f64) -> [f64; 3] {
    let signal = colour(pixels, x);
    let [lightness, red, yellow] = color::to_oklab(signal.map(color::decode));
    let hue = color::hue_place(signal).unwrap_or_default();
    [hue, red.hypot(yellow) / lightness, lightness]
}

fn same(left: [u8; 3], right: [u8; 3]) -> bool {
    left.iter().zip(right).all(|(a, b)| a.abs_diff(b) <= 2)
}

/// Кирпичный изменился, а бирюзовый остался прежним.
fn only_brick(knobs: &[(&str, KnobValue)]) -> ([f64; 3], [f64; 3]) {
    let before = corrected(two_colours(), &[]);
    let after = corrected(two_colours(), knobs);
    let (kept, now) = (before.at(TEAL, 0.5), after.at(TEAL, 0.5));
    assert!(
        same(kept, now),
        "{knobs:?}: бирюзовый {kept:?} стал {now:?}"
    );
    (seen(&before, BRICK), seen(&after, BRICK))
}

#[test]
fn tone_curves_bend_the_whole_picture_or_one_channel() {
    let dark = corrected(
        ramp(),
        &[("master", curve(&[[0.0, 0.0], [0.5, 0.3], [1.0, 1.0]]))],
    );
    assert!((gray(&dark, 0.5)[1] - 0.3).abs() < 0.01);
    let warm = corrected(ramp(), &[("blue", curve(&[[0.0, 0.0], [1.0, 0.5]]))]);
    let [red, green, blue] = gray(&warm, 0.6);
    assert!((red - 0.6).abs() < 0.01 && (green - 0.6).abs() < 0.01);
    assert!((blue - 0.3).abs() < 0.01, "{blue}");
}

/// Общая кривая делает контрастный цвет насыщеннее, а кривая яркости цвета не трогает.
#[test]
fn the_luma_curve_keeps_the_colour() {
    let contrast = || curve(&[[0.0, 0.0], [0.4, 0.2], [1.0, 1.0]]);
    let share = |pixels: &Pixels| {
        let [red, _, blue] = colour(pixels, BRICK).map(|part| light(part as f32));
        red / blue
    };
    let plain = corrected(two_colours(), &[]);
    let by_luma = corrected(two_colours(), &[("luma", contrast())]);
    let by_master = corrected(two_colours(), &[("master", contrast())]);
    assert!(seen(&by_luma, BRICK)[2] < seen(&plain, BRICK)[2] - 0.08);
    assert!((share(&by_luma) / share(&plain) - 1.0).abs() < 0.08);
    assert!(share(&by_master) / share(&plain) > 1.2);
    // Приподнятый чёрный остаётся серым.
    let lifted = corrected(ramp(), &[("luma", curve(&[[0.0, 0.2], [1.0, 1.0]]))]);
    let black = gray(&lifted, 0.002);
    assert!(
        black.iter().all(|part| (part - 0.2).abs() < 0.02),
        "{black:?}"
    );
}

#[test]
fn a_hue_curve_changes_one_colour_and_leaves_the_other() {
    let [place, ..] = seen(&corrected(two_colours(), &[]), BRICK);
    let (before, after) = only_brick(&[("hue-turn", hill(place, 0.5))]);
    let turn = (after[0] - before[0]).rem_euclid(1.0);
    assert!((turn - 1.0 / 12.0).abs() < 0.012, "повёрнут на {turn}");
    assert!((after[2] - before[2]).abs() < 0.01, "яркость прежняя");
    let (before, after) = only_brick(&[("hue-saturation", hill(place, -1.0))]);
    assert!(after[1] < before[1] * 0.1, "{after:?}");
    let (before, after) = only_brick(&[("hue-brightness", hill(place, -0.5))]);
    // Ступень темнее: корень кубический из половины.
    assert!((after[2] / before[2] - 0.5_f64.cbrt()).abs() < 0.03);
    assert!((after[1] / before[1] - 1.0).abs() < 0.1, "{after:?}");
}

/// Серое не имеет оттенка: кривые по оттенку не делают его ни цветным, ни темнее.
#[test]
fn gray_does_not_listen_to_hue() {
    let everywhere = |height| {
        let points = vec![[0.0, height], [0.5, height]];
        KnobValue::Curve(Curve::with_ends(points, CurveEnds::Joined).unwrap())
    };
    let ranges = ["red", "skin", "yellow", "green", "cyan", "blue", "magenta"];
    let names = ranges.map(|name| format!("range-{name}"));
    let mut knobs = vec![
        ("hue-turn", everywhere(1.0)),
        ("hue-saturation", everywhere(1.0)),
        ("hue-brightness", everywhere(-1.0)),
        ("tone-saturation", curve(&[[0.0, 1.0], [1.0, 1.0]])),
    ];
    for (name, place) in names.iter().zip([0.0, 0.08, 0.224, 0.33, 0.46, 0.65, 0.83]) {
        knobs.push((name.as_str(), KnobValue::Vector4([place, 1.0, 1.0, -1.0])));
    }
    let pixels = corrected(ramp(), &knobs);
    for signal in [0.15, 0.3, 0.6, 0.9] {
        assert!(lift(&pixels, signal).abs() < 0.12, "{signal}");
        let [red, green, blue] = pixels.at(signal, 0.5);
        assert!(red.abs_diff(green) <= 2 && green.abs_diff(blue) <= 2);
    }
}

#[test]
fn saturation_follows_brightness_and_saturation() {
    let plain = corrected(two_colours(), &[]);
    let [_, vivid, _] = seen(&plain, BRICK);
    let place = (vivid / 0.42) as f32;
    let mono = [[0.0, 0.0], [place, -1.0], [1.0, 0.0]];
    let pale = corrected(two_colours(), &[("vivid-saturation", curve(&mono))]);
    assert!(seen(&pale, BRICK)[1] < 0.02);
    assert!(
        seen(&pale, TEAL)[1] > 0.01,
        "бирюзовый бледнее, и его кривая задела слабее"
    );
    let shadows = curve(&[[0.0, -1.0], [0.05, -1.0], [0.1, 0.0], [1.0, 0.0]]);
    let kept = corrected(two_colours(), &[("tone-saturation", shadows)]);
    assert!(same(kept.at(BRICK, 0.5), plain.at(BRICK, 0.5)));
}

#[test]
fn a_range_works_on_its_own_colour() {
    // Кирпичный — почти красный: середина диапазона встаёт прямо на него.
    let red = |changes: [f32; 3]| {
        let [hue, saturation, brightness] = changes;
        [(
            "range-red",
            KnobValue::Vector4([0.021, hue, saturation, brightness]),
        )]
    };
    let (before, after) = only_brick(&red([0.0, 0.5, 0.0]));
    assert!(after[1] > before[1] * 1.2, "{before:?} {after:?}");
    let (before, after) = only_brick(&red([0.0, 0.0, 1.0]));
    assert!(after[2] > before[2] * 1.15, "{before:?} {after:?}");
    let (before, after) = only_brick(&red([0.6, 0.0, 0.0]));
    assert!(after[0] - before[0] > 0.03, "{before:?} {after:?}");
}

/// Узел сетки ведёт свой цвет туда, куда его потянули на векторскопе.
#[test]
fn the_warper_moves_a_colour_as_the_vectorscope_shows() {
    let trace = |pixels: &Pixels, x: f64| chroma(colour(pixels, x).map(|part| part as f32));
    let plain = corrected(two_colours(), &[]);
    let [blue, red] = trace(&plain, BRICK);
    // Двигаем все узлы вокруг кирпичного одинаково: он сдвинется ровно на столько же.
    let [hues, rings] = [12, 3];
    let turn = red.atan2(blue).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
    let column = (turn * hues as f32) as usize;
    let mut shifts = vec![[0.0; 2]; hues * rings];
    for side in 0..4 {
        for ring in 0..rings {
            shifts[ring * hues + (column + hues + side - 1) % hues] = [0.1, -0.1];
        }
    }
    let grid = KnobValue::Grid(Grid::new([hues, rings], shifts).unwrap());
    let moved = corrected(two_colours(), &[("warper", grid)]);
    let [new_blue, new_red] = trace(&moved, BRICK);
    let reach = blue.hypot(red) / WarperKnob::REACH;
    // Ближе к середине круга сдвиг слабеет: сама она неподвижна.
    let share = if reach >= 1.0 / 3.0 { 1.0 } else { reach * 3.0 };
    let expected = 0.1 * WarperKnob::REACH * share;
    assert!(
        (new_blue - blue - expected).abs() < 0.012,
        "{blue} {new_blue} {expected}"
    );
    assert!(
        (red - new_red - expected).abs() < 0.012,
        "{red} {new_red} {expected}"
    );
    assert!(same(moved.at(TEAL, 0.5), plain.at(TEAL, 0.5)));
    let grays = corrected(
        ramp(),
        &[("warper", {
            KnobValue::Grid(Grid::new([hues, rings], vec![[0.5, 0.5]; hues * rings]).unwrap())
        })],
    );
    let gray = grays.at(0.5, 0.5);
    assert!(
        gray.iter().all(|part| part.abs_diff(gray[0]) <= 1),
        "{gray:?}"
    );
}

/// Яркое место, ушедшее за белый, кривыми не обрезается.
#[test]
fn highlights_survive_the_curves() {
    let file: PathBuf = ramp();
    let knobs = [
        ("exposure", 2.0.into()),
        ("luma", curve(&[[0.0, 0.0], [1.0, 0.5]])),
    ];
    let pixels = corrected(file, &knobs);
    let [middle, bright] = [0.6, 0.95].map(|signal| gray(&pixels, signal)[1]);
    assert!(bright > middle + 0.1, "{middle} {bright}");
}
