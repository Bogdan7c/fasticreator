//! Картинка и титр на гибкой сетке до самого кадра. Проверки идут и на программном Vulkan.
#![allow(clippy::unwrap_used)]
use crate::{render::*, test_support::*, time::MediaTime, timeline::*};
use std::sync::Arc;

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLACK: [u8; 3] = [0, 0, 0];
const SEEN_RED: [u8; 3] = [255, 0, 0];

/// Гнётся с полсекунды.
#[derive(Debug)]
struct Crumpled(LimpLook);

impl LimpSource for Crumpled {
    fn limp_at(&self, at: Moment<'_>) -> Option<LimpLook> {
        (at.at >= MediaTime::from_secs_f64(0.5)).then(|| self.0.clone())
    }
}

/// Сетка пять на пять на прямоугольнике от середины клипа. `place` ставит каждый узелок.
fn mesh(half: [f32; 2], place: impl Fn([f32; 2]) -> [f32; 3]) -> KnotMesh {
    let knots = (0..25).map(|number| {
        let part = [number % 5, number / 5].map(|side| side as f32 / 2.0 - 1.0);
        place([part[0] * half[0], part[1] * half[1]])
    });
    KnotMesh {
        columns: 5,
        window: [[-half[0], -half[1]], half],
        places: knots.collect(),
        torn: Vec::new(),
    }
}

fn plate(size: [f64; 2]) -> VisualClip {
    let look = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size,
        shift: [0.0; 2],
        fill: Some(ShapeInk::Flat(RED)),
        line: None,
    };
    let content = VisualContent::Shape(ShapeContent::Constant(Box::new(look)));
    clip(1, content, VisualStyle::default())
}

fn crumpled(mut clip: VisualClip, pieces: Vec<KnotMesh>, shading: f32) -> VisualClip {
    clip.limp = Some(Arc::new(Crumpled(LimpLook { pieces, shading })));
    clip
}

fn shoot_at(clip: VisualClip, at: f64) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let montage = timeline(vec![vec![clip]]);
    let frame = renderer.render(&montage, seconds(at), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Точка кадра от его середины, в пикселях проекта.
fn point(pixels: &Pixels, [x, y]: [f64; 2]) -> [u8; 3] {
    let (width, height) = (f64::from(CANVAS.width), f64::from(CANVAS.height));
    pixels.at((x + 0.5) / width + 0.5, (y + 0.5) / height + 0.5)
}

/// Прямая сетка ничего не меняет, а сдвинутая ставит картинку, куда велит, мимо места самого клипа.
#[test]
fn a_flat_mesh_is_the_same_picture() {
    let still = shoot_at(plate([40.0; 2]), 0.5);
    let flat = || mesh([20.0; 2], |[x, y]| [x, y, 0.0]);
    let laid = shoot_at(crumpled(plate([40.0; 2]), vec![flat()], 1.0), 0.5);
    for at in [
        [0.0, 0.0],
        [18.0, 0.0],
        [21.0, 0.0],
        [0.0, 18.0],
        [-18.0, -18.0],
    ] {
        assert_eq!(point(&still, at), point(&laid, at), "{at:?}");
    }
    let moved = mesh([20.0; 2], |[x, y]| [x + 50.0, y - 10.0, 0.0]);
    let aside = VisualStyle {
        offset_x: -500.0,
        ..VisualStyle::default()
    };
    let shifted = clip(1, plate([40.0; 2]).content, aside);
    let pixels = shoot_at(crumpled(shifted, vec![moved.clone()], 0.0), 0.5);
    assert_eq!(point(&pixels, [50.0, -10.0]), SEEN_RED);
    assert_eq!(point(&pixels, [0.0, 0.0]), BLACK);
    // До того, как физика началась, клип лежит как обычно.
    let before = shoot_at(crumpled(plate([40.0; 2]), vec![moved], 0.0), 0.2);
    assert_eq!(point(&before, [0.0, 0.0]), SEEN_RED);
}

/// Складка темнее и светлее ровного, порванная клетка — дыра, а испорченная сетка не рисует ничего.
#[test]
fn folds_are_lit_and_tears_are_holes() {
    let tilted = |slope: f32| mesh([40.0; 2], move |[x, y]| [x, y, y * slope]);
    let light_of = |slope: f32| {
        let clip = crumpled(plate([80.0; 2]), vec![tilted(slope)], 1.0);
        point(&shoot_at(clip, 0.5), [0.0, 0.0])[0]
    };
    // Верх дальше зрителя — ткань смотрит вверх, к свету.
    let (up, down) = (light_of(1.0), light_of(-1.0));
    assert!(down < 200 && up > down + 40, "{up} {down}");
    let mut torn = mesh([40.0; 2], |[x, y]| [x, y, 0.0]);
    torn.torn = vec![6];
    let pixels = shoot_at(crumpled(plate([80.0; 2]), vec![torn], 0.0), 0.5);
    assert_eq!(point(&pixels, [-10.0, -10.0]), BLACK, "дыра");
    assert_eq!(point(&pixels, [10.0, 10.0]), SEEN_RED);
    let broken = KnotMesh {
        columns: 7,
        ..mesh([40.0; 2], |[x, y]| [x, y, 0.0])
    };
    let pixels = shoot_at(crumpled(plate([80.0; 2]), vec![broken], 0.0), 0.5);
    assert_eq!(point(&pixels, [0.0, 0.0]), BLACK);
}

/// Титр, вторая буква которого уехала и растянута вдвое.
#[derive(Debug)]
struct Kneaded;

impl TextMotionSource for Kneaded {
    fn poses_at(&self, _: Moment<'_>, _: &TextCount) -> Vec<UnitPoses> {
        Vec::new()
    }

    fn bends_at(&self, _: Moment<'_>, count: &TextCount) -> Option<UnitBends> {
        assert_eq!(count.letters, 2);
        let own = |shift: f32, scale: f32| {
            let half = [CANVAS.width, CANVAS.height].map(|side| side as f32 / 2.0);
            Some(Arc::new(mesh(half, move |[x, y]| {
                [x, y * scale + shift, 0.0]
            })))
        };
        Some(UnitBends {
            unit: TextUnit::Letter,
            meshes: vec![own(0.0, 1.0), own(40.0, 2.0)],
        })
    }

    fn most_blur(&self, _: Moment<'_>) -> f64 {
        0.0
    }
}

/// Буква на прямой сетке — та же буква, а на растянутой выше, и край у неё остаётся резким.
#[test]
fn letters_bend_one_by_one() {
    let title = |motion: Option<Arc<dyn TextMotionSource>>| {
        let white = Rgba {
            red: 255,
            green: 255,
            blue: 255,
            alpha: 255,
        };
        let content = TextContent {
            text: "II".to_owned(),
            font: TextFont::default(),
            parts: Vec::new(),
            alignment: TextAlignment::Center,
            placement: TextPlacement::MIDDLE,
            motion,
            word_starts: Vec::new(),
            digits: Digits::AsDrawn,
            counting: None,
            look: TextLooks::Constant(TextLook::plain(60.0, white)),
        };
        shoot_at(
            clip(
                1,
                VisualContent::Text(Box::new(content)),
                VisualStyle::default(),
            ),
            0.5,
        )
    };
    let (still, bent) = (title(None), title(Some(Arc::new(Kneaded))));
    let (width, height) = (CANVAS.width as usize, CANVAS.height as usize);
    let lit = |pixels: &Pixels, from: usize, to: usize| {
        let at = |x: usize, y: usize| {
            pixels.at(
                (x as f64 + 0.5) / width as f64,
                (y as f64 + 0.5) / height as f64,
            )[1]
        };
        let column = |x: usize| (0..height).filter(|y| at(x, *y) > 127).count();
        (from..to).map(column).max().unwrap()
    };
    let half = width / 2;
    assert_eq!(lit(&still, 0, half), lit(&bent, 0, half));
    let (before, after) = (lit(&still, half, width), lit(&bent, half, width));
    assert!(after.abs_diff(before * 2) <= 2, "{before} {after}");
}
