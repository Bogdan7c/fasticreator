//! Рябь на картинке: сдвигает её там, где есть склон, стоит на месте кадра, а не клипа, и блестит. Файлов нет, поэтому проверки
//! идут и на программном Vulkan.
#![allow(clippy::unwrap_used)]
use crate::{render::*, test_support::*, timeline::*};
use std::sync::Arc;

/// Клеток в поле. Оно занимает весь кадр.
const SIZE: [u32; 2] = [64, 36];
const PLAIN: WaveLook = WaveLook {
    bends: 40.0,
    shine: 0.0,
    mix: 1.0,
};

#[derive(Debug)]
struct Still(Option<WaveFlow>);

impl WaveSource for Still {
    fn flow(&self) -> Option<WaveFlow> {
        self.0.clone()
    }
}

/// Вода, высота которой зависит от точки кадра в точках проекта.
fn water(height: impl Fn([f32; 2]) -> f32) -> WaveFlow {
    water_around(height, |_| false)
}

/// То же, но в клетках `is_banked` стоит предмет.
fn water_around(
    height: impl Fn([f32; 2]) -> f32,
    is_banked: impl Fn([f32; 2]) -> bool,
) -> WaveFlow {
    let sides = [CANVAS.width as f32, CANVAS.height as f32];
    let corner = sides.map(|side| -side / 2.0);
    let cells = (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| [x, y]));
    let cells: Vec<(f32, bool)> = cells
        .map(|cell| {
            let place = [0, 1].map(|axis| {
                corner[axis] + (cell[axis] as f32 + 0.5) / SIZE[axis] as f32 * sides[axis]
            });
            (height(place), is_banked(place))
        })
        .collect();
    // Клетка в единицу: склон равен разнице соседних высот.
    WaveFlow::of(&gpu(), &cells, (SIZE, 1.0), (corner, sides)).unwrap()
}

/// Прямоугольник: правая половина кадра красная, левая пустая.
fn half() -> VisualClip {
    half_in(VisualStyle::default())
}

fn half_in(style: VisualStyle) -> VisualClip {
    let sides = [f64::from(CANVAS.width), f64::from(CANVAS.height)];
    let look = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size: [sides[0], sides[1] * 2.0],
        shift: [sides[0] / 2.0, 0.0],
        fill: Some(ShapeInk::Flat([0.6, 0.0, 0.0, 1.0])),
        line: None,
    };
    let content = VisualContent::Shape(ShapeContent::Constant(Box::new(look)));
    clip(1, content, style)
}

fn with(clip: VisualClip, flow: Option<WaveFlow>, look: WaveLook) -> VisualClip {
    let waves = Waves(Arc::new(Still(flow)));
    VisualClip {
        effects: Effects::Constant(vec![VideoEffect::Ripples { waves, look }.into()]),
        ..clip
    }
}

fn shoot(tracks: Vec<Vec<VisualClip>>) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline(tracks), seconds(0.5), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Слой эффектов поверх красной половины кадра.
fn layered(flow: WaveFlow, look: WaveLook) -> Pixels {
    let layer = clip(2, VisualContent::Adjustment, VisualStyle::default());
    shoot(vec![vec![half()], vec![with(layer, Some(flow), look)]])
}

/// Где в средней строке кончается пустая половина, доля ширины кадра.
fn border(pixels: &Pixels) -> f64 {
    let places = (0..CANVAS.width).map(|x| (f64::from(x) + 0.5) / f64::from(CANVAS.width));
    let mut red = places.filter(|x| pixels.at(*x, 0.5)[0] > 70);
    red.next().unwrap()
}

/// Ровный склон сдвигает всю картинку на названное число точек, а гладкая вода не меняет ничего.
#[test]
fn a_slope_moves_the_picture_under_it() {
    let cell = CANVAS.width as f32 / SIZE[0] as f32;
    let still = layered(water(|_| 0.7), PLAIN);
    let plain = shoot(vec![vec![half()]]);
    assert_eq!(still.at(0.7, 0.5), plain.at(0.7, 0.5));
    // Пока воды нет, картинка стоит как была.
    let layer = clip(2, VisualContent::Adjustment, VisualStyle::default());
    let dry = shoot(vec![vec![half()], vec![with(layer, None, PLAIN)]]);
    assert_eq!(dry.at(0.7, 0.5), plain.at(0.7, 0.5));
    let start = border(&still);
    let moved = |bends: f32| {
        let slope = water(|[x, _]| (x / cell) * 0.05);
        (start - border(&layered(slope, WaveLook { bends, ..PLAIN }))) * f64::from(CANVAS.width)
    };
    for bends in [200.0, 400.0] {
        // Склон в одну двадцатую ещё почти пологий: сдвиг меньше прямого на шестую часть.
        let expected = f64::from(bends) * 0.05 / (1.0 + 0.05 * 3.0);
        assert!(
            (moved(bends) - expected).abs() < 1.6,
            "{bends}: {}",
            moved(bends)
        );
    }
}

/// Вода стоит в кадре: клип, который подвинули и повернули, рябит там, где она есть, а не там, где была.
#[test]
fn ripples_stay_in_the_frame_when_the_clip_moves() {
    // Склон есть только в левой половине кадра.
    let cell = CANVAS.width as f32 / SIZE[0] as f32;
    let flow = || water(|[x, _]| if x < 0.0 { x / cell * 0.1 } else { 0.0 });
    let look = WaveLook {
        shine: 3.0,
        ..PLAIN
    };
    let style = VisualStyle {
        rotation_degrees: 180.0,
        ..VisualStyle::default()
    };
    // Перевёрнутая красная половина стоит слева — там, где склон.
    let turned = half_in(style);
    let touched = |clip: VisualClip, x: f64| {
        let before = shoot(vec![vec![clip.clone()]]).at(x, 0.5);
        let after = shoot(vec![vec![with(clip, Some(flow()), look)]]).at(x, 0.5);
        before != after
    };
    assert!(touched(turned, 0.25));
    assert!(!touched(half(), 0.75));
}

/// Склон к свету светлее, от света темнее; без бликов цвет тот же, а доля эффекта смешивает.
#[test]
fn slopes_catch_the_light() {
    let shade = |steep: f32, shine: f32, mix: f64| {
        let cell = CANVAS.height as f32 / SIZE[1] as f32;
        let flow = water(|[_, y]| y / cell * steep);
        let look = WaveLook {
            bends: 0.0,
            shine,
            mix,
        };
        i32::from(layered(flow, look).at(0.75, 0.5)[0])
    };
    let plain = shade(0.1, 0.0, 1.0);
    let (light, dark) = (shade(0.1, 2.0, 1.0), shade(-0.1, 2.0, 1.0));
    assert!(
        light > plain + 5 && dark < plain - 5,
        "{light} {plain} {dark}"
    );
    let half = shade(0.1, 2.0, 0.5);
    assert!(half > plain && half < light, "{half}");
}

/// Точек предмета волна наружу не вытаскивает: рядом с ним картинка только темнеет и светлеет, но не едет.
#[test]
fn the_wave_does_not_pull_an_object_out_of_its_place() {
    let cell = CANVAS.width as f32 / SIZE[0] as f32;
    let slope = |[x, _]: [f32; 2]| x / cell * 0.05;
    let look = WaveLook {
        bends: 300.0,
        ..PLAIN
    };
    let plain = border(&shoot(vec![vec![half()]]));
    let pulled = border(&layered(water(slope), look));
    // Красная половина — предмет: берег идёт ровно по её краю.
    let kept = border(&layered(water_around(slope, |[x, _]| x > 0.0), look));
    let pixels = |far: f64| (plain - far) * f64::from(CANVAS.width);
    assert!(pixels(pulled) > 8.0, "{}", pixels(pulled));
    assert!(pixels(kept) < 4.0, "{}", pixels(kept));
}
