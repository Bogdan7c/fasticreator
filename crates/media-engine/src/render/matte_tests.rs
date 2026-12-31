//! Клип, вырезанный картинкой другого. Всё нарисовано фигурами, поэтому проверки идут и на программном
//! Vulkan.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::{test_support::*, timeline::*};
use std::sync::Arc;

const BLACK: [u8; 3] = [0, 0, 0];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// Середина серой шкалы экрана: в линейном свете это около 0,21.
const GRAY: [f32; 4] = [0.5, 0.5, 0.5, 1.0];

/// Плашка во весь кадр или уже него, сдвинутая от середины.
fn plate(id: u64, size: [f64; 2], shift: f64, color: [f32; 4]) -> VisualClip {
    let look = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size,
        shift: [0.0; 2],
        fill: Some(ShapeInk::Flat(color)),
        line: None,
    };
    let style = VisualStyle {
        offset_x: shift,
        ..VisualStyle::default()
    };
    let content = ShapeContent::Constant(Box::new(look));
    clip(id, VisualContent::Shape(content), style)
}

fn whole() -> [f64; 2] {
    [f64::from(CANVAS.width), f64::from(CANVAS.height)]
}

/// Половина кадра: правая.
fn right_half(id: u64, color: [f32; 4]) -> VisualClip {
    let [width, height] = whole();
    plate(id, [width / 2.0, height], width / 4.0, color)
}

fn cut_by(mut clip: VisualClip, source: VisualClip, reading: MatteReading) -> VisualClip {
    clip.matte = Some(Arc::new(LayerMatte {
        tracks: vec![VisualTrack {
            clips: vec![source],
            ..VisualTrack::default()
        }],
        reading,
        is_inverted: false,
    }));
    clip
}

fn inverted(mut clip: VisualClip) -> VisualClip {
    let mut matte = clip.matte.as_deref().unwrap().clone();
    matte.is_inverted = true;
    clip.matte = Some(Arc::new(matte));
    clip
}

fn shoot(tracks: Vec<Vec<VisualClip>>, at: f64) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline(tracks), seconds(at), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Красный лист виден только там, где стоит маска, а под ним — синий.
#[test]
fn a_clip_shows_only_inside_another_one() {
    let ground = || plate(1, whole(), 0.0, BLUE);
    let sheet = cut_by(
        plate(2, whole(), 0.0, RED),
        right_half(3, WHITE),
        MatteReading::Shape,
    );
    let pixels = shoot(vec![vec![ground()], vec![sheet.clone()]], 0.5);
    assert_eq!(pixels.at(0.25, 0.5), [0, 0, 255]);
    assert_eq!(pixels.at(0.75, 0.5), [255, 0, 0]);
    let pixels = shoot(vec![vec![ground()], vec![inverted(sheet)]], 0.5);
    assert_eq!(pixels.at(0.25, 0.5), [255, 0, 0]);
    assert_eq!(pixels.at(0.75, 0.5), [0, 0, 255]);
}

/// По яркости серая маска показывает клип наполовину, чёрная — не показывает, хотя обе непрозрачны.
#[test]
fn brightness_is_read_as_the_eye_sees_it() {
    let shown = |color| {
        let source = plate(3, whole(), 0.0, color);
        let sheet = cut_by(
            plate(2, whole(), 0.0, WHITE),
            source,
            MatteReading::Brightness,
        );
        let [red, ..] = shoot(vec![vec![sheet]], 0.5).at(0.5, 0.5);
        red
    };
    assert_eq!(shown(WHITE), 255);
    assert_eq!(shown([0.0, 0.0, 0.0, 1.0]), 0);
    // Половина белого света на экране выглядит светлее середины шкалы.
    let half = shown(GRAY);
    assert!((184..=192).contains(&half), "{half}");
}

/// Маска кончилась раньше клипа: показывать стало негде. Наоборот — видно всё.
#[test]
fn nothing_is_left_when_the_mask_is_over() {
    let mut source = right_half(3, WHITE);
    source.range = range(0.0, 1.0);
    let sheet = cut_by(plate(2, whole(), 0.0, RED), source, MatteReading::Shape);
    let pixels = shoot(vec![vec![sheet.clone()]], 1.5);
    assert_eq!(pixels.at(0.75, 0.5), BLACK);
    let pixels = shoot(vec![vec![inverted(sheet)]], 1.5);
    assert_eq!(pixels.at(0.25, 0.5), [255, 0, 0]);
}

/// Маску саму можно вырезать, а одну и ту же — отдать двум клипам.
#[test]
fn masks_can_be_chained_and_shared() {
    let [width, height] = whole();
    let middle = plate(4, [width / 2.0, height], 0.0, WHITE);
    let source = cut_by(right_half(3, WHITE), middle, MatteReading::Shape);
    let red = cut_by(
        plate(2, whole(), 0.0, RED),
        source.clone(),
        MatteReading::Shape,
    );
    let pixels = shoot(vec![vec![red.clone()]], 0.5);
    let seen = [0.1, 0.4, 0.6, 0.9].map(|x| pixels.at(x, 0.5));
    assert_eq!(seen, [BLACK, BLACK, [255, 0, 0], BLACK]);
    let blue = cut_by(
        plate(5, [width, height / 2.0], 0.0, BLUE),
        source,
        MatteReading::Shape,
    );
    let pixels = shoot(vec![vec![red], vec![blue]], 0.5);
    assert_eq!(pixels.at(0.6, 0.5), [0, 0, 255]);
    assert_eq!(pixels.at(0.6, 0.1), [255, 0, 0]);
}

/// Слой эффектов действует только внутри маски: здесь это проверяет его режим наложения.
#[test]
fn an_effect_layer_can_be_masked_too() {
    let mut layer = clip(2, VisualContent::Adjustment, VisualStyle::default());
    layer.blend = BlendMode::Screen;
    let layer = cut_by(layer, right_half(3, WHITE), MatteReading::Shape);
    let ground = plate(1, whole(), 0.0, GRAY);
    let pixels = shoot(vec![vec![ground], vec![layer]], 0.5);
    let [outside, inside] = [0.25, 0.75].map(|x| pixels.at(x, 0.5)[0]);
    assert!(
        outside.abs_diff(128) <= 1 && inside > 150,
        "{outside} {inside}"
    );
}
