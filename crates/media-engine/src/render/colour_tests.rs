//! Цвет от файла до готового кадра. Ожидаемые числа считает крейт `color` с двойной точностью,
//! а не шейдеры. Файлы декодирует процессор, поэтому проверки идут и на программном Vulkan.
use super::*;
use crate::{test_support::*, timeline::*};
use std::path::PathBuf;

/// Столбцов и строк в таблице цветов.
const COLUMNS: u32 = 8;
const ROWS: u32 = 4;

/// Цвета HDR10: слева направо ярче, сверху вниз меняется оттенок.
fn hdr_chart() -> PathBuf {
    media(
        "hdr-chart.mkv",
        "-f lavfi -i color=gray:s=640x360:r=30:d=1,format=yuv420p10le,\
setparams=range=tv:colorspace=bt2020nc:color_primaries=bt2020:color_trc=smpte2084,\
geq=lum=64+876*floor(X*8/W)/8:cb=512+(floor(Y*4/H)-1)*40:cr=512-(floor(Y*4/H)-1)*30 \
-c:v ffv1 -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc -color_range tv",
    )
}

/// Свет клетки этой таблицы в рабочем пространстве.
fn chart_light(column: u32, row: u32) -> color::Rgb {
    let luma = f64::from(column) / f64::from(COLUMNS);
    let shift = f64::from(row) - 1.0;
    let (blue, red) = (shift * 40.0 / 896.0, -shift * 30.0 / 896.0);
    // Обратный перевод YCbCr по BT.2020.
    let signal = [
        luma + 1.4746 * red,
        luma - 0.164_553 * blue - 0.571_353 * red,
        luma + 1.8814 * blue,
    ];
    let light = signal.map(|value| color::pq_to_nits(value) / color::REFERENCE_WHITE_NITS);
    color::conversion(color::BT2020, color::WORKING).apply(light)
}

/// Обычная картинка с плавными цветами: по ней видно, меняет ли что-нибудь сам рендер.
fn plain_colours() -> PathBuf {
    media(
        "plain-colours.png",
        "-f lavfi -i color=black:s=640x360,format=gbrp,\
geq=r=255*X/W:g=255*Y/H:b=255*mod(X+Y\\,200)/200,format=rgb24 -frames:v 1",
    )
}

fn shown(id: u64, file: PathBuf, effects: Vec<VideoEffect>, stops: f64) -> VisualClip {
    let style = VisualStyle {
        exposure_stops: stops,
        ..VisualStyle::default()
    };
    let mut clip = clip(id, VisualContent::Media(segment(file, 0.0)), style);
    clip.effects = effects.into();
    clip
}

fn untouched(id: u64, file: PathBuf) -> VisualClip {
    shown(id, file, Vec::new(), 0.0)
}

fn draw(tracks: Vec<Vec<VisualClip>>) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline(tracks), seconds(0.5), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn cell(pixels: &Pixels, column: u32, row: u32) -> [u8; 3] {
    let middle = |index: u32, count: u32| (f64::from(index) + 0.5) / f64::from(count);
    pixels.at(middle(column, COLUMNS), middle(row, ROWS))
}

fn on_screen(light: color::Rgb, tone: color::Tone) -> [u8; 3] {
    color::to_screen(light, tone).map(|value| (value * 255.0).round() as u8)
}

fn gap(first: [u8; 3], second: [u8; 3]) -> u8 {
    let gaps = first.iter().zip(second).map(|(a, b)| a.abs_diff(b));
    gaps.max().unwrap()
}

/// Сверяет каждую клетку таблицы HDR со светом, умноженным на `gain`.
fn check_chart(pixels: &Pixels, gain: f64, what: &str) {
    for (column, row) in (0..COLUMNS).flat_map(|column| (0..ROWS).map(move |row| (column, row))) {
        let expected = on_screen(
            chart_light(column, row).map(|value| value * gain),
            color::Tone::HDR,
        );
        let actual = cell(pixels, column, row);
        assert!(
            gap(actual, expected) <= 3,
            "{what}, клетка {column} {row}: {actual:?} вместо {expected:?}"
        );
    }
}

#[test]
fn ordinary_pictures_pass_through_unchanged() {
    let picture = draw(vec![vec![untouched(1, plain_colours())]]);
    for y in (3..360).step_by(17) {
        for x in (3..640).step_by(13) {
            let expected = [
                255.0 * f64::from(x) / 640.0,
                255.0 * f64::from(y) / 360.0,
                255.0 * f64::from((x + y) % 200) / 200.0,
            ];
            let place = [(f64::from(x) + 0.5) / 640.0, (f64::from(y) + 0.5) / 360.0];
            let actual = picture.at(place[0], place[1]);
            // Файл сам округляет цвет вниз или до ближайшего, ещё ступень — точность холста.
            for (actual, expected) in actual.iter().zip(expected) {
                let difference = (f64::from(*actual) - expected).abs();
                assert!(difference <= 2.0, "{x} {y}: {actual} вместо {expected}");
            }
        }
    }
}

#[test]
fn hdr_colours_match_the_exact_formulas() {
    check_chart(
        &draw(vec![vec![untouched(1, hdr_chart())]]),
        1.0,
        "как есть",
    );
}

/// Главное, ради чего всё считается в свете: пересвет возвращается, а не остаётся серым пятном.
#[test]
fn lowering_the_exposure_brings_the_highlights_back() {
    let darker = shown(1, hdr_chart(), Vec::new(), -2.0);
    let pixels = draw(vec![vec![darker]]);
    check_chart(&pixels, 0.25, "на две ступени темнее");
    // Восемьсот и две с половиной тысячи нит на экране были одинаково белыми.
    let bright = [6, 7].map(|column| cell(&pixels, column, 1)[1]);
    assert!(bright[1] > bright[0] + 8, "{bright:?}");
}

/// Одна правка увела свет за белое, следующая его вернула: между ними ничего не потерялось.
#[test]
fn edits_do_not_clip_what_the_next_one_needs() {
    let table = |stops, contrast| {
        let adjust = ColorAdjust {
            contrast,
            ..ColorAdjust::default()
        };
        shown(
            1,
            hdr_chart(),
            vec![VideoEffect::ColorAdjust(adjust)],
            stops,
        )
    };
    // Контраст 0,6 и обратный ему: (1 + 0,6k)(1 + 0,6m) = 1.
    let there = ColorAdjust {
        contrast: 1.0,
        ..ColorAdjust::default()
    };
    let back = ColorAdjust {
        contrast: (1.0 / 1.6 - 1.0) / 0.6,
        ..ColorAdjust::default()
    };
    let both = [there, back].map(VideoEffect::ColorAdjust).to_vec();
    check_chart(
        &draw(vec![vec![shown(1, hdr_chart(), both, 0.0)]]),
        1.0,
        "туда и обратно",
    );
    check_chart(
        &draw(vec![vec![table(-1.0, 0.0)]]),
        0.5,
        "на ступень темнее",
    );
}

/// Вложенный монтаж уже проявлен: второй раз его не проявляют.
#[test]
fn a_compound_is_not_developed_twice() {
    let inner = timeline(vec![vec![untouched(7, hdr_chart())]]);
    let source = MediaSegment::new(Material::Montage(inner.into()), seconds(0.0));
    let compound = clip(1, VisualContent::Media(source), VisualStyle::default());
    check_chart(&draw(vec![vec![compound]]), 1.0, "в составном клипе");
}

/// Слой эффектов видит готовый холст, но яркое на нём разжимается так же, как у обычного видео.
#[test]
fn an_adjustment_layer_darkens_highlights_with_their_detail() {
    let style = VisualStyle {
        exposure_stops: -1.0,
        ..VisualStyle::default()
    };
    let layer = clip(2, VisualContent::Adjustment, style);
    let pixels = draw(vec![vec![untouched(1, solid("F0F0F0"))], vec![layer]]);
    let light =
        color::from_screen([240.0 / 255.0; 3], color::Tone::SCREEN).map(|value| value / 2.0);
    let actual = pixels.at(0.5, 0.5);
    assert!(
        gap(actual, on_screen(light, color::Tone::SCREEN)) <= 2,
        "{actual:?}"
    );
}

/// Смешивается свет: на границе белого с чёрным середина светлее, чем полусумма сигналов.
#[test]
fn blur_mixes_light_like_a_lens() {
    let edge = media(
        "edge.png",
        "-f lavfi -i color=black:s=640x360,drawbox=x=320:y=0:w=320:h=360:color=white:t=fill,format=rgb24 -frames:v 1",
    );
    let white = color::from_screen([1.0; 3], color::Tone::SCREEN);
    // Второе и третье размытия считаются на уменьшенном холсте: вид обязан быть тем же.
    for radius in [9.0, 24.0, 100.0] {
        let blur = vec![VideoEffect::GaussianBlur { radius }];
        let pixels = draw(vec![vec![shown(1, edge.clone(), blur, 0.0)]]);
        for step in -5..=5 {
            let from_edge = (radius * f64::from(step) / 6.0).round() + 0.5;
            let expected = on_screen(
                white.map(|value| value * share_of_white(from_edge, radius)),
                color::Tone::SCREEN,
            );
            let actual = pixels.at((320.0 + from_edge) / 640.0, 0.5);
            assert!(
                gap(actual, expected) <= 5,
                "радиус {radius}, {from_edge} от края: {actual:?} вместо {expected:?}"
            );
        }
        assert_eq!(pixels.at(0.01, 0.5), [0; 3]);
        assert_eq!(pixels.at(0.99, 0.5), [255; 3]);
    }
}

/// Доля белого справа от края после размытия: сумма колокола по пикселям.
fn share_of_white(from_edge: f64, radius: f64) -> f64 {
    let sigma = radius / 3.0;
    let weight = |offset: i32| (-0.5 * (f64::from(offset) / sigma).powi(2)).exp();
    let reach = radius.ceil() as i32;
    let total: f64 = (-reach..=reach).map(weight).sum();
    let white = (-reach..=reach).filter(|offset| from_edge + f64::from(*offset) > 0.0);
    white.map(weight).sum::<f64>() / total
}

/// Переход Blur на ярком огне не показывает сетку: от огня к краям яркость только падает.
#[test]
fn the_blur_transition_is_smooth_around_a_light() {
    let lamp = media(
        "lamp.png",
        "-f lavfi -i color=black:s=640x360,drawbox=x=318:y=178:w=4:h=4:color=white:t=fill,format=rgb24 -frames:v 1",
    );
    let mut sides = [untouched(1, lamp.clone()), untouched(2, lamp)];
    sides[0].range = range(0.0, 2.0);
    sides[1].range = range(1.0, 4.0);
    let mut timeline = timeline(vec![sides.to_vec()]);
    timeline.visual_tracks[0].transitions = vec![Transition {
        kind: TransitionKind::Blur,
        range: range(1.0, 2.0),
        outgoing: 1,
        incoming: 2,
    }];
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer.render(&timeline, seconds(1.5), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    let pixels = read_pixels(&frame);
    let along: Vec<_> = (320..360)
        .map(|x| pixels.at((f64::from(x) + 0.5) / 640.0, 0.5)[0])
        .collect();
    assert!(along[0] > 20 && along[39] == 0, "{along:?}");
    assert!(along.is_sorted_by(|near, far| near >= far), "{along:?}");
}

/// Красная краска в чёрно-белом — тёмно-серая: это не лампа.
#[test]
fn saturated_paint_does_not_glow_without_its_colour() {
    let mono = vec![VideoEffect::Monochrome];
    let gray = draw(vec![vec![shown(1, solid("FF0000"), mono, 0.0)]]).at(0.5, 0.5);
    assert_color(gray, [54; 3]);
}
