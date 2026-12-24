//! Мозаика: клетка ровная и в ней средний свет, а не случайная точка. Файл декодирует процессор, поэтому проверка
//! идёт и на программном Vulkan.
use super::*;
use crate::{test_support::*, timeline::*};

/// Сверху чёрные и белые столбцы по восемь точек, с 176-й строки — ровный серый.
fn stripes() -> std::path::PathBuf {
    media(
        "stripes.mkv",
        "-f lavfi -i color=gray:s=640x360:r=30:d=1,format=yuv444p,\
setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709,\
geq=lum='if(lt(Y,176),if(mod(floor(X/8),2),235,16),126)':cb=128:cr=128 \
-c:v ffv1 -colorspace bt709 -color_range tv",
    )
}

fn drawn(effect: VideoEffect) -> Pixels {
    let content = VisualContent::Media(segment(stripes(), 0.0));
    let mut shown = clip(1, content, VisualStyle::default());
    shown.effects = vec![effect].into();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline(vec![vec![shown]]), seconds(0.5), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

#[test]
fn a_block_is_even_and_holds_the_average_light() {
    // Широкое размытие того же узора знает его средний свет без нас.
    let blurred = drawn(effect("gaussian_blur", &[("radius", 70.0)]));
    let average = i32::from(blurred.at(0.5, 80.0 / 360.0)[1]);
    let pixels = drawn(effect("pixelate", &[("size", 32.0)]));
    let gray = |x: u32, y: u32| {
        let share = |place: u32, side: u32| (f64::from(place) + 0.5) / f64::from(side);
        i32::from(pixels.at(share(x, 640), share(y, 360))[1])
    };
    for x in [0, 7, 9, 31, 32, 300, 639] {
        assert!((gray(x, 40) - average).abs() <= 1, "{x}: {}", gray(x, 40));
    }
    // Клетка на границе узора и серого одинаковая сверху донизу, а ниже неё серый не тронут.
    assert_eq!(gray(100, 161), gray(100, 190));
    assert!(gray(100, 161) > gray(100, 300) && gray(100, 161) < average);
    assert_eq!(gray(100, 300), gray(420, 340));
}

/// Крайние клетки неполные: за краем картинки света нет, и темнее от этого они не становятся.
#[test]
fn cut_blocks_at_the_edge_do_not_darken() {
    let pixels = drawn(effect("pixelate", &[("size", 96.0)]));
    let middle = i32::from(pixels.at(0.4, 0.98)[1]);
    let corner = i32::from(pixels.at(0.995, 0.98)[1]);
    assert!((middle - corner).abs() <= 1, "{middle} и {corner}");
}
