//! Правки, которые работают рядом: каждая получает одну и ту же картинку, изменения складываются.
use super::correction_tests::{lift, ramp, two_colours};
use super::*;
use crate::{test_support::*, timeline::*};
use std::path::PathBuf;

fn brighter(stops: f32) -> MaskedEffect {
    effect("correction", &[("exposure", stops)]).into()
}

fn together(members: Vec<MaskedEffect>) -> Vec<MaskedEffect> {
    vec![VideoEffect::SideBySide(members).into()]
}

fn graded(file: PathBuf, effects: Vec<MaskedEffect>) -> Pixels {
    let content = VisualContent::Media(segment(file, 0.0));
    let mut clip = clip(1, content, VisualStyle::default());
    clip.effects = Effects::Constant(effects);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let timeline = timeline(vec![vec![clip]]);
    let frame = renderer.render(&timeline, seconds(0.5), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Правка, которая видна только слева от середины кадра (`side` = -1.0) или справа (1.0).
fn on_side(mut correction: MaskedEffect, side: f64) -> MaskedEffect {
    let width = f64::from(CANVAS.width);
    correction.masks = vec![Mask {
        shape: MaskShape::Rectangle {
            size: [width, f64::from(CANVAS.height) * 2.0],
            roundness: 0.0,
        },
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Frame,
        center: [side * width / 2.0, 0.0],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }];
    correction
}

fn assert_stops(pixels: &Pixels, signal: f64, stops: f32) {
    let shown = lift(pixels, signal);
    assert!(
        (shown - stops).abs() < 0.05,
        "{signal}: {shown}, а не {stops}"
    );
}

#[test]
fn changes_add_up_and_opposite_ones_cancel() {
    let twice = graded(ramp(), together(vec![brighter(0.5), brighter(0.5)]));
    assert_stops(&twice, 0.4, 1.0);
    let nothing = graded(ramp(), together(vec![brighter(1.0), brighter(-1.0)]));
    for signal in [0.4, 0.6] {
        assert_stops(&nothing, signal, 0.0);
    }
    // У самого чёрного ступени переходят в обычное сложение: след остаётся, но небольшой.
    assert!(lift(&nothing, 0.2).abs() < 0.2, "{}", lift(&nothing, 0.2));
    let three = together(vec![brighter(0.5), brighter(-1.0), brighter(0.25)]);
    assert_stops(&graded(ramp(), three), 0.5, -0.25);
}

#[test]
fn every_member_sees_the_same_picture() {
    // Насыщенность после чёрно-белого не вернулась бы, а рядом с ним картинка наполовину цветная.
    let gray = || MaskedEffect::from(effect("monochrome", &[]));
    let plain = graded(two_colours(), Vec::new());
    let in_order = graded(two_colours(), vec![gray(), brighter(0.5)]);
    let beside = graded(two_colours(), together(vec![gray(), brighter(0.5)]));
    // Чёрно-белое снимает цвет у нетронутой картинки, и свет поверх ложится одинаково.
    let gaps = |a: &Pixels, b: &Pixels| {
        let (a, b) = (a.at(0.25, 0.5), b.at(0.25, 0.5));
        a.into_iter().zip(b).map(|(a, b)| a.abs_diff(b)).max()
    };
    assert!(
        gaps(&in_order, &beside) <= Some(4),
        "{:?}",
        gaps(&in_order, &beside)
    );
    assert!(gaps(&plain, &beside) > Some(20));
    // Два чёрно-белых рядом снимают цвет дважды: он уходит в противоположный. По очереди — нет.
    let doubled = graded(two_colours(), together(vec![gray(), gray()])).at(0.25, 0.5);
    let original = plain.at(0.25, 0.5);
    assert!(
        original[0] > original[2] && doubled[0] < doubled[2],
        "{doubled:?}"
    );
}

#[test]
fn masks_keep_every_member_on_its_own_place() {
    let members = vec![on_side(brighter(1.0), -1.0), on_side(brighter(-1.0), 1.0)];
    let pixels = graded(ramp(), together(members));
    assert_stops(&pixels, 0.4, 1.0);
    assert_stops(&pixels, 0.6, -1.0);
}

#[test]
fn an_idle_member_leaves_the_others_alone() {
    // Одна правка с нулевой силой: рядом с ней остаётся вторая.
    let idle = MaskedEffect::from(effect("correction", &[("exposure", 2.0), ("mix", 0.0)]));
    let pixels = graded(ramp(), together(vec![idle.clone(), brighter(0.5)]));
    assert_stops(&pixels, 0.4, 0.5);
    let pixels = graded(ramp(), together(vec![idle.clone(), idle]));
    assert_stops(&pixels, 0.4, 0.0);
}

/// Размытие читает соседей, поэтому рисуется отдельным проходом.
#[test]
fn a_blur_can_work_beside_a_correction() {
    let blur = MaskedEffect::from(effect("gaussian_blur", &[("radius", 12.0)]));
    let pixels = graded(ramp(), together(vec![blur, brighter(0.5)]));
    // На ровном переходе размытие ничего не меняет, и виден один свет.
    assert_stops(&pixels, 0.4, 0.5);
}

/// Вырезанное одним не возвращает другой.
#[test]
fn a_key_beside_a_correction_still_cuts() {
    let key = effect(
        "chroma_key",
        &[("hue", 187.0), ("similarity", 40.0), ("softness", 5.0)],
    );
    let alone = graded(two_colours(), vec![key.clone().into()]);
    assert_eq!(alone.at(0.75, 0.5), [0, 0, 0], "бирюзовое вырезано");
    let beside = graded(two_colours(), together(vec![key.into(), brighter(1.0)]));
    assert_eq!(beside.at(0.75, 0.5), [0, 0, 0]);
    assert!(beside.at(0.25, 0.5)[0] > alone.at(0.25, 0.5)[0]);
}
