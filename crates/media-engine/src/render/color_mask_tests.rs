//! Маски по цвету: эффект находит своё место по картинке, которую получил.
use super::correction_tests::{gray, ramp, two_colours};
use super::*;
use crate::{
    color_range::{ColorRange, hue_degrees},
    test_support::*,
    timeline::*,
};
use std::path::PathBuf;

/// Цвета картинки `two_colours`.
const BRICK: [u8; 3] = [150, 80, 60];
const TEAL: [u8; 3] = [60, 130, 140];

fn signal(color: [u8; 3]) -> [f32; 3] {
    color.map(|part| f32::from(part) / 255.0)
}

fn hues_around(color: [u8; 3]) -> ColorRange {
    ColorRange {
        hue_degrees: hue_degrees(signal(color)),
        hue_width: 40.0,
        ..ColorRange::ANY
    }
}

fn levels(low: f32, high: f32) -> ColorRange {
    ColorRange {
        brightness: [low, high],
        ..ColorRange::ANY
    }
}

fn mask(shape: MaskShape) -> Mask {
    Mask {
        shape,
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [0.0; 2],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }
}

fn colors(range: ColorRange) -> Mask {
    mask(MaskShape::Color(range))
}

fn graded(file: PathBuf, effects: Vec<MaskedEffect>, masks: Vec<Mask>) -> Pixels {
    let content = VisualContent::Media(segment(file, 0.0));
    let mut clip = clip(1, content, VisualStyle::default());
    clip.effects = Effects::Constant(effects);
    clip.masks = masks.into();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let timeline = timeline(vec![vec![clip]]);
    let frame = renderer.render(&timeline, seconds(0.5), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn under(effect: VideoEffect, masks: Vec<Mask>) -> MaskedEffect {
    MaskedEffect {
        effect,
        masks,
        origin: None,
    }
}

/// Само место масок: белое на чёрном.
fn place(file: PathBuf, masks: Vec<Mask>) -> Pixels {
    graded(
        file,
        vec![under(VideoEffect::Stencil(1.0), masks)],
        Vec::new(),
    )
}

#[test]
fn an_effect_touches_only_the_chosen_colour() {
    let gray = |range| {
        let effect = under(effect("monochrome", &[]), vec![colors(range)]);
        let pixels = graded(two_colours(), vec![effect], Vec::new());
        [0.25, 0.75].map(|x| pixels.at(x, 0.5))
    };
    let is_gray = |[red, green, blue]: [u8; 3]| red.abs_diff(green) < 3 && green.abs_diff(blue) < 3;
    let [brick, teal] = gray(hues_around(BRICK));
    assert!(is_gray(brick), "{brick:?}");
    assert_color(teal, TEAL);
    let [brick, teal] = gray(hues_around(TEAL));
    assert_color(brick, BRICK);
    assert!(is_gray(teal), "{teal:?}");
}

#[test]
fn brightness_is_the_one_on_the_waveform() {
    let seen = place(ramp(), vec![colors(levels(0.4, 0.6))]);
    for (level, expected) in [
        (0.38, 0.0),
        (0.41, 1.0),
        (0.5, 1.0),
        (0.59, 1.0),
        (0.62, 0.0),
    ] {
        let shown = gray(&seen, level)[1];
        assert!((shown - expected).abs() < 0.02, "{level}: {shown}");
    }
    // Мягкость захватывает соседние уровни постепенно, а выбранные остаются выбраны целиком.
    let soft = ColorRange {
        softness: 0.4,
        ..levels(0.4, 0.6)
    };
    let seen = place(ramp(), vec![colors(soft)]);
    let shown = [0.25, 0.3, 0.35, 0.41].map(|level| gray(&seen, level)[1]);
    assert!(
        shown.is_sorted() && shown[1] > 0.3 && shown[1] < 0.7 && shown[3] > 0.99,
        "{shown:?}"
    );
}

#[test]
fn gray_has_no_hue_and_belongs_only_to_the_whole_circle() {
    let seen = place(ramp(), vec![colors(hues_around(BRICK))]);
    assert_eq!(seen.brightest(), 0);
    let seen = place(ramp(), vec![colors(ColorRange::ANY)]);
    assert_eq!(seen.at(0.01, 0.5), [255; 3]);
    assert_eq!(seen.at(0.99, 0.5), [255; 3]);
}

/// Кожа в кадре — это «такой цвет» и «вот здесь»: остаётся общее место.
#[test]
fn a_colour_and_a_shape_meet_in_their_common_place() {
    let middle = |operation| Mask {
        operation,
        ..mask(MaskShape::Rectangle {
            size: [320.0, 180.0],
            roundness: 0.0,
        })
    };
    let brick = |operation| Mask {
        operation,
        ..colors(hues_around(BRICK))
    };
    // Левая середина, левый край, правая середина.
    let look = |masks| {
        let seen = place(two_colours(), masks);
        [0.4, 0.1, 0.6].map(|x| seen.at(x, 0.5)[0])
    };
    use MaskOperation::{Add, Intersect, Subtract};
    assert_eq!(look(vec![middle(Add), brick(Intersect)]), [255, 0, 0]);
    assert_eq!(look(vec![brick(Add), middle(Intersect)]), [255, 0, 0]);
    assert_eq!(look(vec![middle(Add), brick(Subtract)]), [0, 0, 255]);
    assert_eq!(look(vec![middle(Add), brick(Add)]), [255, 255, 255]);
    assert_eq!(look(vec![brick(Intersect)]), [255, 255, 0]);
    // Пересечение вполсилы отрезает лишнее наполовину.
    let weak = Mask {
        opacity: 0.5,
        ..brick(Intersect)
    };
    let [kept, _, cut] = look(vec![middle(Add), weak]);
    assert!(kept == 255 && cut.abs_diff(128) < 3, "{kept} {cut}");
}

#[test]
fn a_mask_sees_the_picture_after_earlier_effects() {
    let brighter = MaskedEffect::from(effect("correction", &[("exposure", 1.0)]));
    let stencil = || under(VideoEffect::Stencil(1.0), vec![colors(levels(0.6, 0.7))]);
    let before = graded(ramp(), vec![stencil()], Vec::new());
    let after = graded(ramp(), vec![brighter, stencil()], Vec::new());
    assert!(gray(&before, 0.65)[1] > 0.99 && gray(&after, 0.65)[1] < 0.01);
    // Плюс ступень поднимает сигнал 0,47 примерно до 0,63.
    assert!(gray(&before, 0.47)[1] < 0.01 && gray(&after, 0.47)[1] > 0.99);
}

#[test]
fn feather_softens_the_border_between_colours() {
    for feather in [20.0, 100.0] {
        let soft = Mask {
            feather,
            ..colors(hues_around(BRICK))
        };
        let seen = place(two_colours(), vec![soft]);
        let width = f64::from(CANVAS.width);
        let at = |away: f64| i32::from(seen.at(0.5 + away * feather / width, 0.5)[0]);
        // Граница проходит между точками, поэтому ближайшая к ней чуть в стороне от половины.
        assert!((at(0.0) - 128).abs() < 16, "{feather}: {}", at(0.0));
        assert!(at(-0.4) > 200 && at(0.4) < 55, "{feather}");
        assert!(at(-1.1) > 252 && at(1.1) < 3, "{feather}");
    }
}

/// У маски самого клипа нет картинки «до эффекта»: такая фигура его не прячет.
#[test]
fn a_clip_is_not_limited_by_a_colour() {
    let pixels = graded(two_colours(), Vec::new(), vec![colors(hues_around(BRICK))]);
    assert_color(pixels.at(0.75, 0.5), TEAL);
}
