use super::*;
use crate::test_support::knob;
use effect_catalog::{Settings, built_in};

const BRICK: [f32; 3] = [0.75, 0.31, 0.24];
const GRAY: [f32; 3] = [0.5; 3];

fn correction() -> Settings {
    Settings::new(built_in::effect(knob("correction")).unwrap().clone())
}

fn take(settings: &Settings, tool: ColorTool, signal: [f32; 3]) -> Result<ColorGrip, NoGrip> {
    let value_of = |id| settings.value(id).cloned();
    ColorGrip::take(tool, signal, settings.effect(), &value_of)
}

fn up(points: f32) -> Pull {
    Pull {
        up: points,
        ..Pull::NONE
    }
}

fn curve(pulled: &Pulled, name: &str) -> Vec<[f32; 2]> {
    let KnobValue::Curve(curve) = &pulled.values[&knob(name)] else {
        panic!("{name} — кривая");
    };
    curve.points().to_vec()
}

#[test]
fn a_still_hand_leaves_every_knob_in_place() {
    let settings = correction();
    for tool in [
        ColorTool::Wheels,
        ColorTool::Tone(knob("luma")),
        ColorTool::Hue,
        ColorTool::Ranges,
        ColorTool::Warper,
    ] {
        let still = take(&settings, tool, BRICK).unwrap().pulled(Pull::NONE);
        for (id, value) in still.values {
            assert_eq!(Some(&value), settings.value(id), "{tool:?} {id:?}");
        }
    }
}

#[test]
fn moved_borders_change_the_zone_of_the_same_tone() {
    let settings = correction();
    let zone = |settings: &Settings, level: f32| {
        let grip = take(settings, ColorTool::Wheels, [level; 3]).unwrap();
        grip.main_knob().as_str()
    };
    assert_eq!(
        [0.1, 0.5, 0.95].map(|level| zone(&settings, level)),
        ["shadows", "midtones", "highlights"]
    );
    let raised = KnobValue::Vector2([1.0, 2.0]);
    let raised = settings.with_value(knob("borders"), &raised).unwrap();
    assert_eq!(zone(&raised, 0.5), "shadows");
}

/// До кривой синего канала цвет проходит общую: точка встаёт там, где он в неё войдёт.
#[test]
fn a_channel_curve_is_held_where_the_shared_one_brings_the_colour() {
    let half = Curve::new(vec![[0.0, 0.0], [1.0, 0.5]]).unwrap();
    let half = KnobValue::Curve(half);
    let settings = correction().with_value(knob("master"), &half).unwrap();
    for (name, place) in [("master", 0.5), ("blue", 0.25), ("luma", 0.25)] {
        let grip = take(&settings, ColorTool::Tone(knob(name)), GRAY).unwrap();
        let pulled = grip.pulled(up(30.0));
        let points = curve(&pulled, name);
        assert_eq!(points.len(), 3, "{name}");
        assert!((points[1][0] - place).abs() < 1e-3, "{name}: {points:?}");
        assert_eq!(pulled.sideways, None);
    }
}

#[test]
fn the_same_place_is_held_again_without_a_second_point() {
    let settings = correction();
    let tool = ColorTool::Tone(knob("master"));
    let grip = take(&settings, tool, GRAY).unwrap();
    let raised = grip.pulled(up(60.0)).values[&knob("master")].clone();
    let settings = settings.with_value(knob("master"), &raised).unwrap();
    let grip = take(&settings, tool, [0.51; 3]).unwrap();
    let points = curve(&grip.pulled(up(-60.0)), "master");
    assert_eq!(points.len(), 3);
    assert!((points[1][1] - 0.5).abs() < 1e-3, "{points:?}");
}

/// Красный стоит на обоих концах круга оттенков.
#[test]
fn the_end_of_the_hue_circle_is_its_beginning() {
    let settings = correction();
    // Чуть холоднее красного: место на круге — почти единица.
    let signal = [0.8, 0.2, 0.24];
    let place = color::hue_place(signal.map(f64::from)).unwrap();
    assert!(place > 0.97, "{place}");
    let grip = take(&settings, ColorTool::Hue, signal).unwrap();
    let points = curve(&grip.pulled(up(120.0)), "hue-brightness");
    assert_eq!(points[0], [0.0, 0.5]);
    assert_eq!(points.len(), 6);
}

#[test]
fn gray_has_no_hue_but_still_has_a_tone() {
    let settings = correction();
    for tool in [ColorTool::Hue, ColorTool::Ranges, ColorTool::Warper] {
        assert_eq!(take(&settings, tool, GRAY), Err(NoGrip::Colorless));
    }
    assert!(take(&settings, ColorTool::Wheels, GRAY).is_ok());
}

#[test]
fn an_effect_without_these_knobs_gives_no_grip() {
    let blur = Settings::new(built_in::gaussian_blur().clone());
    for tool in [
        ColorTool::Wheels,
        ColorTool::Tone(knob("master")),
        ColorTool::Hue,
        ColorTool::Ranges,
        ColorTool::Warper,
    ] {
        assert_eq!(take(&blur, tool, BRICK), Err(NoGrip::MissingKnobs));
    }
}

#[test]
fn values_stop_at_the_limits_of_their_knobs() {
    let settings = correction();
    let far = Pull {
        up: 9000.0,
        right: -9000.0,
        sideways: Sideways::Hue,
    };
    let ranges = take(&settings, ColorTool::Ranges, BRICK).unwrap();
    let pulled = ranges.pulled(far);
    let KnobValue::Vector4([_, hue, saturation, brightness]) = pulled.values[&ranges.main_knob()]
    else {
        panic!("диапазон");
    };
    assert_eq!((hue, saturation, brightness), (-1.0, 0.0, 1.0));
    assert_eq!(pulled.upright.amount, "+100%");
}

/// Инструмент видит всё, что стоит до него, и ничего из того, что после.
#[test]
fn earlier_knobs_have_already_worked() {
    let settings = correction();
    let waiting = |tool: ColorTool| {
        let ids = tool.not_yet_applied(settings.effect());
        ids.into_iter().map(Id::as_str).collect::<Vec<_>>()
    };
    let wheels = waiting(ColorTool::Wheels);
    assert!(!wheels.contains(&"exposure") && !wheels.contains(&"contrast"));
    assert!(wheels.contains(&"shadows") && wheels.contains(&"master"));
    let hue = waiting(ColorTool::Hue);
    assert!(!hue.contains(&"luma") && hue.contains(&"hue-turn") && hue.contains(&"range-red"));
    assert_eq!(waiting(ColorTool::Warper), ["warper", "mix"]);
}
