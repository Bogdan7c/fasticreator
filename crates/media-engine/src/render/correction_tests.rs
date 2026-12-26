//! Правка цвета: что выходит на экран при каждой ручке. Приборы и круги обязаны говорить об одном.
use super::catalog_tests::id;
use super::*;
use crate::{effect_cost::EffectCost, scopes::chroma, test_support::*, timeline::*};
use property::KnobValue;
use std::path::PathBuf;

/// Серый переход от чёрного слева до белого справа.
pub(super) fn ramp() -> PathBuf {
    media(
        "gray-ramp.png",
        "-f lavfi -i color=black:s=640x360,format=gbrp,\
geq=r=255*X/(W-1):g=255*X/(W-1):b=255*X/(W-1),format=rgb24 -frames:v 1",
    )
}

/// Два цвета: слева кирпичный, справа бирюзовый.
pub(super) fn two_colours() -> PathBuf {
    media(
        "two-colours.png",
        "-f lavfi -i color=black:s=640x360,format=gbrp,\
geq=r=if(lt(X\\,W/2)\\,150\\,60):g=if(lt(X\\,W/2)\\,80\\,130):b=if(lt(X\\,W/2)\\,60\\,140),\
format=rgb24 -frames:v 1",
    )
}

pub(super) fn corrected(file: PathBuf, knobs: &[(&str, KnobValue)]) -> Pixels {
    let mut settings = tuned("correction", &[]);
    for (name, value) in knobs {
        settings = settings.with_value(id(name), value).unwrap();
    }
    let effect = VideoEffect::Catalog {
        settings,
        cost: EffectCost::BUILT_IN,
        head_start: MediaTime::ZERO,
        past: None,
    };
    let content = VisualContent::Media(segment(file, 0.0));
    let mut clip = clip(1, content, VisualStyle::default());
    clip.effects = vec![effect].into();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline(vec![vec![clip]]), seconds(0.5), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn wheel(blue: f32, red: f32, stops: f32) -> KnobValue {
    KnobValue::Vector3([blue, red, stops])
}

/// Место на переходе, где сигнал равен `signal`.
pub(super) fn gray(pixels: &Pixels, signal: f64) -> [f32; 3] {
    pixels.at(signal, 0.5).map(|part| f32::from(part) / 255.0)
}

pub(super) fn light(signal: f32) -> f32 {
    signal.powf(color::SCREEN_GAMMA as f32)
}

/// На сколько ступеней стало светлее серое место с сигналом `signal`.
pub(super) fn lift(pixels: &Pixels, signal: f64) -> f32 {
    (light(gray(pixels, signal)[1]) / light(signal as f32)).log2()
}

#[test]
fn an_untouched_correction_changes_nothing() {
    let pixels = corrected(ramp(), &[]);
    for step in 0..=40 {
        let signal = f64::from(step) / 40.0 * 0.998;
        let shown = gray(&pixels, signal);
        for part in shown {
            assert!(
                (f64::from(part) - signal).abs() < 0.008,
                "{signal}: {shown:?}"
            );
        }
    }
    let pixels = corrected(two_colours(), &[]);
    for (x, colour) in [(0.25, [150, 80, 60]), (0.75, [60, 130, 140])] {
        let shown = pixels.at(x, 0.5);
        let gaps = shown
            .iter()
            .zip(colour)
            .map(|(a, b): (&u8, u8)| a.abs_diff(b));
        assert!(gaps.max() <= Some(1), "{shown:?}");
    }
}

#[test]
fn exposure_and_wheels_speak_in_stops() {
    let brighter = corrected(ramp(), &[("exposure", 1.0.into())]);
    let by_wheel = corrected(ramp(), &[("whole", wheel(0.0, 0.0, 1.0))]);
    for signal in [0.25, 0.4, 0.5] {
        for pixels in [&brighter, &by_wheel] {
            let lift = lift(pixels, signal);
            assert!((lift - 1.0).abs() < 0.06, "{signal}: {lift}");
        }
    }
}

#[test]
fn every_wheel_works_in_its_own_zone() {
    // Тёмное место, середина и светлое. Ещё светлее мерить нельзя: у белого есть запас яркости,
    // который на экране сжат.
    let places = [0.15, 0.5, 0.8];
    for (name, zone) in [("shadows", 0), ("midtones", 1), ("highlights", 2)] {
        let pixels = corrected(ramp(), &[(name, wheel(0.0, 0.0, -1.0))]);
        let lifts = places.map(|signal| lift(&pixels, signal));
        for (place, lift) in lifts.into_iter().enumerate() {
            if place == zone {
                assert!(lift < -0.7, "{name}: {lifts:?}");
            } else {
                assert!(lift > -0.35, "{name}: {lifts:?}");
            }
        }
    }
    // Граница двигается: с нею тени доходят до середины.
    let knobs = [
        ("shadows", wheel(0.0, 0.0, -1.0)),
        ("borders", KnobValue::Vector2([2.0, 4.0])),
    ];
    let lift = lift(&corrected(ramp(), &knobs), 0.5);
    assert!(lift < -0.7, "{lift}");
}

/// Как ни крути яркость зон, светлое место не становится темнее соседнего тёмного.
#[test]
fn zones_never_turn_the_brightness_over() {
    let extremes = [-3.0, 0.0, 3.0];
    for shadows in extremes {
        for midtones in extremes {
            for highlights in extremes {
                let knobs = [
                    ("shadows", wheel(0.0, 0.0, shadows)),
                    ("midtones", wheel(0.0, 0.0, midtones)),
                    ("highlights", wheel(0.0, 0.0, highlights)),
                ];
                let pixels = corrected(ramp(), &knobs);
                let row = (0..320).map(|x| gray(&pixels, (f64::from(x) + 0.5) / 320.0)[1]);
                let row: Vec<f32> = row.collect();
                let falls = row.windows(2).position(|pair| pair[1] < pair[0] - 0.0045);
                assert_eq!(falls, None, "{shadows} {midtones} {highlights}");
            }
        }
    }
}

/// Куда потянули круг, туда же уходит след на векторскопе, а серое не темнеет и не светлеет.
#[test]
fn a_wheel_pulls_where_the_vectorscope_shows() {
    for eighth in 0..8 {
        let angle = eighth as f32 * std::f32::consts::FRAC_PI_4;
        let (red, blue) = angle.sin_cos();
        let pixels = corrected(ramp(), &[("whole", wheel(blue * 0.5, red * 0.5, 0.0))]);
        let shown = gray(&pixels, 0.5);
        let [to_blue, to_red] = chroma(shown);
        assert!(to_blue.hypot(to_red) > 0.02, "{eighth}: {shown:?}");
        let turn = (to_red.atan2(to_blue) - angle).rem_euclid(std::f32::consts::TAU);
        let turn = turn.min(std::f32::consts::TAU - turn).to_degrees();
        assert!(turn < 9.0, "{eighth}: повёрнут на {turn}°");
        let weights = color::WORKING.luminance_weights().map(|part| part as f32);
        let bright: f32 = shown
            .iter()
            .zip(weights)
            .map(|(it, weight)| light(*it) * weight)
            .sum();
        let change = (bright / light(0.5)).log2();
        assert!(change.abs() < 0.12, "{eighth}: {change} ступени");
    }
}

#[test]
fn white_balance_contrast_and_saturation_do_what_they_say() {
    let warm = gray(&corrected(ramp(), &[("temperature", 60.0.into())]), 0.5);
    assert!(warm[0] > warm[1] && warm[1] > warm[2] + 0.02, "{warm:?}");
    let magenta = gray(&corrected(ramp(), &[("tint", 60.0.into())]), 0.5);
    assert!(
        magenta[0].min(magenta[2]) > magenta[1] + 0.01,
        "{magenta:?}"
    );

    let hard = corrected(ramp(), &[("contrast", 50.0.into())]);
    // Средний серый в сигнале экрана.
    let middle = 0.18_f64.powf(1.0 / color::SCREEN_GAMMA);
    assert!(lift(&hard, middle).abs() < 0.06);
    assert!(lift(&hard, 0.25) < -0.5 && lift(&hard, 0.7) > 0.2);

    let mono = corrected(two_colours(), &[("saturation", (-100.0).into())]);
    for x in [0.25, 0.75] {
        let [red, green, blue] = mono.at(x, 0.5);
        assert!(red.abs_diff(green) <= 1 && green.abs_diff(blue) <= 1);
    }
    let vivid = corrected(two_colours(), &[("saturation", 50.0.into())]).at(0.25, 0.5);
    assert!(vivid[0] > 155 && vivid[2] < 55, "{vivid:?}");
}
