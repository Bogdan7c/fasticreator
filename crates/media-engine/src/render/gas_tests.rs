//! Дым и огонь на холсте: место, густота, свет пламени и путь между записями. Проверки идут и на программном Vulkan.
#![allow(clippy::unwrap_used)]
use crate::{render::*, test_support::*, timeline::*};
use std::sync::Arc;

/// Клеток в поле и какую часть кадра оно занимает, в точках проекта.
const SIZE: [u32; 2] = [64, 32];
const PLACE: ([f32; 2], [f32; 2]) = ([-160.0, -80.0], [320.0, 160.0]);

#[derive(Debug)]
struct Still(Matter);

impl MatterSource for Still {
    fn matter_at(&self, _: Moment<'_>) -> Option<Matter> {
        Some(self.0.clone())
    }
}

/// Клетки поля, у которых `is_full`, заняты, остальные пусты.
fn cells(full: [f32; 2], is_full: impl Fn(u32, u32) -> bool) -> Vec<[f32; 2]> {
    let rows = (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)));
    rows.map(|(x, y)| if is_full(x, y) { full } else { [0.0; 2] })
        .collect()
}

const GRAY: GasLook = GasLook {
    smoke: [0.8, 0.8, 0.8, 1.0],
    flame: [1.0, 0.45, 0.1, 1.0],
    thickness: 1.0,
    shading: 0.0,
};

/// Прямоугольник шире поля одним цветом.
fn ground_of(color: [f32; 4]) -> VisualClip {
    let look = ShapeLook {
        figure: ShapeFigure::Rectangle { corners: [0.0; 4] },
        size: [600.0, 300.0],
        shift: [0.0; 2],
        fill: Some(ShapeInk::Flat(color)),
        line: None,
    };
    let content = VisualContent::Shape(ShapeContent::Constant(Box::new(look)));
    clip(1, content, VisualStyle::default())
}

fn shoot(flow: GasFlow, look: GasLook, ground: Option<[f32; 4]>) -> Pixels {
    let source = MatterContent(Arc::new(Still(Matter::Gas { flow, look })));
    let gas = clip(2, VisualContent::Matter(source), VisualStyle::default());
    let ground = ground.map(|color| vec![ground_of(color)]);
    let tracks = ground.into_iter().chain([vec![gas]]).collect();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline(tracks), seconds(0.5), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Точка кадра от его середины, в точках проекта.
fn point(pixels: &Pixels, [x, y]: [f64; 2]) -> [u8; 3] {
    let (width, height) = (f64::from(CANVAS.width), f64::from(CANVAS.height));
    pixels.at((x + 0.5) / width + 0.5, (y + 0.5) / height + 0.5)
}

/// Дым стоит там, где его посчитали, и чем он гуще, тем меньше сквозь него видно.
#[test]
fn smoke_covers_what_is_behind_it() {
    let seen = |soot: f32, x: f64| {
        let own = cells([soot, 0.0], |x, _| x < 32);
        let flow = GasFlow::of(&gpu(), &own, SIZE, PLACE, false).unwrap();
        let blue = [0.0, 0.0, 1.0, 1.0];
        point(&shoot(flow, GRAY, Some(blue)), [x, 0.0])
    };
    let (thin, thick) = (seen(0.2, -80.0), seen(3.0, -80.0));
    assert!(thin[0] > 20 && thin[2] > thin[0] + 40, "{thin:?}");
    assert!(
        thick[0] > thin[0] + 40 && thick[2] < thick[0] + 25,
        "{thick:?}"
    );
    assert_eq!(seen(3.0, 80.0), [0, 0, 255], "там, где дыма нет");
}

/// Пламя светится само: на чёрном и на светлом его видно, а жаркое ярче тёплого.
#[test]
fn a_flame_shines() {
    let seen = |heat: f32, ground: [f32; 4]| {
        let own = cells([0.0, heat], |_, _| true);
        let flow = GasFlow::of(&gpu(), &own, SIZE, PLACE, true).unwrap();
        point(&shoot(flow, GRAY, Some(ground)), [0.0, 0.0])
    };
    let black = [0.0, 0.0, 0.0, 1.0];
    let bright = |[red, green, blue]: [u8; 3]| i32::from(red) + i32::from(green) + i32::from(blue);
    let [warm, hot, hottest] = [0.2, 0.5, 1.0].map(|heat| seen(heat, black));
    assert!(bright(warm) > 40 && warm[0] > warm[2] + 20, "{warm:?}");
    assert!(bright(hot) > bright(warm) + 60, "{hot:?}");
    assert!(bright(hottest) > bright(hot) + 60, "{hottest:?}");
    let on_white = seen(0.5, [1.0; 4]);
    assert!(on_white[2] < 200, "на белом пламя выцвело: {on_white:?}");
    assert_eq!(seen(0.0, black), [0, 0, 0]);
}

/// Между записями дым на полпути, а краски и тень меняют вид.
#[test]
fn it_blends_between_records_and_is_shaded_from_above() {
    let both = [cells([0.0; 2], |_, _| true), cells([4.0, 0.0], |_, _| true)];
    let [empty, full] = both.map(|own| GasFlow::of(&gpu(), &own, SIZE, PLACE, false).unwrap());
    let half = |part: f32| {
        let flow = GasFlow {
            before: empty.before.clone(),
            part,
            ..full.clone()
        };
        point(
            &shoot(
                flow,
                GasLook {
                    thickness: 0.3,
                    ..GRAY
                },
                None,
            ),
            [0.0, 0.0],
        )[0]
    };
    let [start, middle, end] = [0.0, 0.3, 1.0].map(half);
    assert_eq!(start, 0);
    assert!(middle > 20 && end > middle + 20, "{middle} {end}");

    let cloud = cells([1.0, 0.0], |_, y| (6..26).contains(&y));
    let flow = GasFlow::of(&gpu(), &cloud, SIZE, PLACE, false).unwrap();
    let shaded = GasLook {
        shading: 1.0,
        ..GRAY
    };
    let pixels = shoot(flow, shaded, None);
    let [top, bottom] = [-40.0, 40.0].map(|y| point(&pixels, [0.0, y])[0]);
    assert!(top > bottom + 15, "сверху {top}, снизу {bottom}");
}
