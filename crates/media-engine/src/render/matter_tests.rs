//! Вещество на холсте: слитая поверхность, зёрна и пустота там, где крупинок нет. Проверки идут и на программном Vulkan.
#![allow(clippy::unwrap_used)]
use crate::{render::*, test_support::*, timeline::*};
use std::sync::Arc;

const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
/// Клетка расчёта в точках проекта: между крупинками в покое её половина.
const CELL: f32 = 8.0;

#[derive(Debug)]
struct Still(Matter);

impl MatterSource for Still {
    fn matter_at(&self, _: Moment<'_>) -> Option<Matter> {
        Some(self.0.clone())
    }
}

/// Крупинки рядами внутри прямоугольника вокруг `middle`.
fn heap(middle: [f32; 2], sides: [f32; 2]) -> Vec<[f32; 2]> {
    let apart = CELL / 2.0;
    let count = sides.map(|side| (side / apart) as i32);
    let rows = (0..count[1]).flat_map(|y| (0..count[0]).map(move |x| [x, y]));
    rows.map(|[x, y]| {
        [
            middle[0] - sides[0] / 2.0 + (x as f32 + 0.5) * apart,
            middle[1] - sides[1] / 2.0 + (y as f32 + 0.5) * apart,
        ]
    })
    .collect()
}

fn smooth(foam: f32) -> MatterLook {
    MatterLook {
        texture: MatterTexture::Smooth { foam },
        color: BLUE,
        shine: 0.0,
    }
}

fn shoot(places: [&[[f32; 2]]; 2], part: f32, look: MatterLook) -> Pixels {
    let basin = ([-400.0, -300.0], [800.0, 600.0], CELL);
    let mut flow = MatterFlow::of(&gpu(), places, basin).unwrap();
    flow.part = part;
    let source = MatterContent(Arc::new(Still(Matter::Grains { flow, look })));
    let clip = clip(1, VisualContent::Matter(source), VisualStyle::default());
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline(vec![vec![clip]]), seconds(0.5), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Точка кадра от его середины, в точках проекта.
fn point(pixels: &Pixels, [x, y]: [f64; 2]) -> [u8; 3] {
    let (width, height) = (f64::from(CANVAS.width), f64::from(CANVAS.height));
    pixels.at((x + 0.5) / width + 0.5, (y + 0.5) / height + 0.5)
}

/// Вода сливается в ровное пятно без дыр, а край у него там, где кончаются крупинки.
#[test]
fn water_is_one_surface_with_a_clean_edge() {
    let own = heap([0.0, 0.0], [80.0, 48.0]);
    let pixels = shoot([&own, &own], 0.0, smooth(0.0));
    for x in (-36..=36).step_by(3) {
        for y in (-20..=20).step_by(3) {
            let seen = point(&pixels, [f64::from(x), f64::from(y)]);
            assert_eq!(seen, [0, 0, 255], "дыра в {x} {y}");
        }
    }
    for at in [[-50.0, 0.0], [50.0, 0.0], [0.0, 34.0], [0.0, -34.0]] {
        assert_eq!(point(&pixels, at), [0, 0, 0], "{at:?}");
    }
    // Край прямой: вдоль него вода кончается в одном и том же месте.
    let ends = (-24..=24).step_by(4).map(|x| {
        let lit = (0..60).filter(|y| point(&pixels, [f64::from(x), f64::from(*y)])[2] > 128);
        lit.max().unwrap()
    });
    let ends: Vec<i32> = ends.collect();
    let (first, last) = (ends.iter().min().unwrap(), ends.iter().max().unwrap());
    assert!(last - first <= 1, "{ends:?}");
}

/// Одинокая капля видна, а крупинки между записями стоят на полпути.
#[test]
fn a_drop_is_seen_on_its_way() {
    let pixels = shoot([&[[-40.0, 0.0]], &[[40.0, 0.0]]], 0.5, smooth(0.0));
    assert!(point(&pixels, [0.0, 0.0])[2] > 128);
    assert_eq!(point(&pixels, [-40.0, 0.0]), [0, 0, 0]);
    assert_eq!(point(&pixels, [40.0, 0.0]), [0, 0, 0]);
}

/// Быстрые брызги белеют, а спокойная вода и ровная струя — нет.
#[test]
fn fast_water_foams() {
    let spray = |x: f32| -> Vec<[f32; 2]> {
        let whole = heap([x, 0.0], [40.0, 40.0]);
        whole.into_iter().step_by(2).collect()
    };
    let (from_, to) = (spray(-10.0), spray(10.0));
    let jet = [-10.0, 10.0].map(|x| heap([x, 0.0], [40.0, 40.0]));
    let red = |places, foam| point(&shoot(places, 0.5, smooth(foam)), [0.0, 0.0])[0];
    assert!(red([&from_, &to], 1.0) > 100);
    assert_eq!(red([&from_, &to], 0.0), 0);
    assert_eq!(red([&from_, &from_], 1.0), 0);
    assert_eq!(red([&jet[0], &jet[1]], 1.0), 0);
}

/// У песка видны зёрна разных оттенков, но сквозь кучу ничего не просвечивает.
#[test]
fn sand_shows_its_grains_and_no_holes() {
    let own = heap([0.0, 0.0], [80.0, 60.0]);
    let look = MatterLook {
        texture: MatterTexture::Grainy {
            size: 1.0,
            mottled: 0.5,
        },
        color: [0.4, 0.2, 0.05, 1.0],
        shine: 0.0,
    };
    let pixels = shoot([&own, &own], 0.0, look);
    let inside = (-30..30).flat_map(|x| (-20..20).map(move |y| [f64::from(x), f64::from(y)]));
    let mut shades: Vec<u8> = inside.map(|at| point(&pixels, at)[0]).collect();
    shades.sort_unstable();
    assert!(shades[0] > 40, "дыра: {}", shades[0]);
    shades.dedup();
    assert!(shades.len() > 20, "зёрна одинаковые: {shades:?}");
}

/// Кадры крупно: смотреть глазами. `MATTER_FRAMES=папка cargo test … matter_looks -- --ignored`
#[test]
#[ignore = "рисует картинки, а не проверяет"]
fn matter_looks() {
    let folder = std::path::PathBuf::from(std::env::var("MATTER_FRAMES").unwrap());
    let mut places = heap([-150.0, 90.0], [200.0, 80.0]);
    // Капли, струйка и круг с дрожью: такого вещества больше всего.
    places.extend([
        [-200.0, -80.0],
        [-180.0, -80.0],
        [-177.0, -78.0],
        [-150.0, -90.0],
        [-146.0, -90.0],
        [-148.0, -86.0],
        [-145.0, -87.0],
    ]);
    places.extend((0..40).map(|own| {
        [
            own as f32 * 2.5 - 120.0,
            (own as f32 * 0.25).sin() * 12.0 - 40.0,
        ]
    }));
    places.extend((0..900).map(|own| {
        let turn = own as f32 * 2.399_963;
        let far = (own as f32 / 900.0).sqrt() * 68.0;
        [130.0 + turn.cos() * far, turn.sin() * far]
    }));
    let looks = [
        (
            "water",
            [0.02, 0.2, 0.8, 1.0],
            MatterTexture::Smooth { foam: 0.5 },
            1.0,
        ),
        (
            "honey",
            [0.8, 0.3, 0.01, 1.0],
            MatterTexture::Smooth { foam: 0.0 },
            1.0,
        ),
        (
            "sand",
            [0.65, 0.4, 0.15, 1.0],
            MatterTexture::Grainy {
                size: 1.0,
                mottled: 0.35,
            },
            0.2,
        ),
        (
            "snow",
            [0.85, 0.9, 1.0, 1.0],
            MatterTexture::Grainy {
                size: 1.2,
                mottled: 0.1,
            },
            0.3,
        ),
    ];
    for (name, color, texture, shine) in looks {
        let basin = ([-400.0, -300.0], [800.0, 600.0], CELL);
        let flow = MatterFlow::of(&gpu(), [&places, &places], basin).unwrap();
        let look = MatterLook {
            texture,
            color,
            shine,
        };
        let source = MatterContent(Arc::new(Still(Matter::Grains { flow, look })));
        let mut montage = timeline(vec![vec![clip(
            1,
            VisualContent::Matter(source),
            VisualStyle::default(),
        )]]);
        montage.canvas = PixelSize {
            width: 640,
            height: 360,
        };
        let size = PixelSize {
            width: 1280,
            height: 720,
        };
        let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
        let pixels = read_pixels(&renderer.render(&montage, seconds(0.5), size).unwrap());
        let mut bytes = format!("P6 {} {} 255\n", size.width, size.height).into_bytes();
        for y in 0..size.height {
            for x in 0..size.width {
                let place = |at: u32, side: u32| (f64::from(at) + 0.5) / f64::from(side);
                bytes.extend(pixels.at(place(x, size.width), place(y, size.height)));
            }
        }
        std::fs::write(folder.join(format!("look-{name}.ppm")), bytes).unwrap();
    }
}
