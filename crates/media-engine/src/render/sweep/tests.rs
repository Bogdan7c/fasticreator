//! Смаз движения от описания клипа до готового кадра. Источники — фотографии и титры, поэтому
//! проверки идут и на программном Vulkan.
#![allow(clippy::unwrap_used)]
use crate::{render::*, test_support::*, timeline::*};
use projection::{Projection, Quad};
use std::sync::Arc;

const BLACK: [u8; 3] = [0, 0, 0];
const RED: [u8; 3] = [255, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];
/// Кадр, на котором снимают; клип в нём на своём месте.
const SHOT: f64 = 0.5;
const FPS: f64 = 30.0;

const FILM: LayerShutter = LayerShutter {
    share: 0.5,
    most_samples: MOST_SAMPLES,
};

/// Вид слоя, посчитанный по секундам от снимаемого кадра.
struct Moving<F>(F);

impl<F> std::fmt::Debug for Moving<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Moving")
    }
}

impl<F: Fn(f64) -> VisualStyle + Send + Sync> StyleSource for Moving<F> {
    fn visual_at(&self, at: Moment<'_>) -> VisualStyle {
        self.0(at.at.as_secs_f64() - SHOT)
    }
    fn gain_at(&self, _at: MediaTime) -> f32 {
        1.0
    }
}

fn plain(id: u64, color: &str) -> VisualClip {
    let content = VisualContent::Media(segment(solid(color), 0.0));
    clip(id, content, VisualStyle::default())
}

fn moving(
    mut clip: VisualClip,
    look: impl Fn(f64) -> VisualStyle + Send + Sync + 'static,
) -> VisualClip {
    clip.style = Arc::new(Moving(look));
    clip.shutter = Some(FILM);
    clip
}

/// Прямоугольник 160×90, который за время открытого затвора проезжает `way` пикселей вправо.
fn driving(way: f64) -> impl Fn(f64) -> VisualStyle + Send + Sync {
    move |since| VisualStyle {
        scale_x: 0.25,
        scale_y: 0.25,
        offset_x: since * way * FPS / FILM.share,
        ..VisualStyle::default()
    }
}

fn shoot(timeline: &Timeline) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer.render(timeline, seconds(SHOT), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

fn draw(tracks: Vec<Vec<VisualClip>>) -> Pixels {
    shoot(&timeline(tracks))
}

/// Точка кадра от его середины.
fn point(pixels: &Pixels, x: f64, y: f64) -> [u8; 3] {
    pixels.at(x / 640.0 + 0.5, y / 360.0 + 0.5)
}

/// Как выглядит `share` света на экране.
fn lit(share: f64) -> u8 {
    (share.powf(1.0 / ::color::SCREEN_GAMMA) * 255.0).round() as u8
}

/// Край слоя размазан поровну в обе стороны, а света в нём ровно столько, сколько времени слой
/// провёл над точкой.
#[test]
fn a_fast_layer_leaves_an_even_trail_of_light() {
    let pixels = draw(vec![vec![moving(plain(1, "FF0000"), driving(100.0))]]);
    assert_color(point(&pixels, 0.0, 0.0), RED);
    for (x, share) in [
        (40.0, 0.9),
        (80.0, 0.5),
        (110.0, 0.2),
        (-80.0, 0.5),
        (-110.0, 0.2),
    ] {
        assert_color(point(&pixels, x, 0.0), [lit(share), 0, 0]);
    }
    assert_color(point(&pixels, 135.0, 0.0), BLACK);
    assert_color(point(&pixels, -135.0, 0.0), BLACK);
    // Поперёк движения край остался резким.
    assert_color(point(&pixels, 0.0, 43.0), RED);
    assert_color(point(&pixels, 0.0, 47.0), BLACK);
}

#[test]
fn a_still_layer_is_drawn_to_the_last_bit_as_before() {
    let still = |since: f64| driving(0.0)(since);
    let mut before = moving(plain(1, "FF0000"), still);
    before.shutter = None;
    let before = draw(vec![vec![plain(9, "336699"), before]]);
    let now = draw(vec![vec![
        plain(9, "336699"),
        moving(plain(1, "FF0000"), still),
    ]]);
    assert!(before.tight() == now.tight());
}

#[test]
fn the_shutter_angle_sets_the_length_and_zero_turns_the_blur_off() {
    let shot = |share| {
        let mut clip = moving(plain(1, "FF0000"), driving(100.0));
        clip.shutter = Some(LayerShutter { share, ..FILM });
        draw(vec![vec![clip]])
    };
    assert_color(point(&shot(0.5), 145.0, 0.0), BLACK);
    let long = point(&shot(1.0), 145.0, 0.0);
    assert!(long[0] > 60, "{long:?}");
    let sharp = shot(0.0);
    assert_color(point(&sharp, 78.0, 0.0), RED);
    assert_color(point(&sharp, 82.0, 0.0), BLACK);
}

/// Ключ с удержанием посреди выдержки: в кадре один слой, а не два полупрозрачных.
#[test]
fn a_jump_leaves_no_ghost() {
    for jump in [-0.004, 0.0, 0.004] {
        let look = move |since: f64| VisualStyle {
            offset_x: if since < jump { -200.0 } else { 200.0 },
            ..driving(0.0)(since)
        };
        let pixels = draw(vec![vec![moving(plain(1, "FF0000"), look)]]);
        let (shown, hidden) = if jump <= 0.0 {
            (200.0, -200.0)
        } else {
            (-200.0, 200.0)
        };
        assert_color(point(&pixels, shown, 0.0), RED);
        assert_color(point(&pixels, hidden, 0.0), BLACK);
    }
}

#[test]
fn turning_and_growing_smear_the_edges_but_not_the_middle() {
    let turning = |since: f64| VisualStyle {
        scale_x: 0.8,
        scale_y: 0.2,
        rotation_degrees: since * 1200.0,
        ..VisualStyle::default()
    };
    let pixels = draw(vec![vec![moving(plain(1, "FF0000"), turning)]]);
    assert_color(point(&pixels, 0.0, 0.0), RED);
    // У середины край стоит, а у конца прошёл заметный путь.
    assert_color(point(&pixels, 0.0, 32.0), RED);
    let end = point(&pixels, 230.0, 40.0);
    assert!((60..250).contains(&end[0]), "{end:?}");

    let growing = |since: f64| VisualStyle {
        scale_x: 0.5 + since * 12.0,
        scale_y: 0.5 + since * 12.0,
        ..VisualStyle::default()
    };
    let pixels = draw(vec![vec![moving(plain(1, "FF0000"), growing)]]);
    assert_color(point(&pixels, 0.0, 0.0), RED);
    assert_color(point(&pixels, 160.0, 0.0), [lit(0.5), 0, 0]);
}

/// Слой в перспективе едет по своей плоскости.
#[test]
fn a_laid_layer_smears_along_its_plane() {
    let frame = Quad::upright([0.0, 0.0], [640.0, 360.0]);
    let away = Quad([
        [-300.0, -160.0],
        [200.0, -60.0],
        [210.0, 70.0],
        [-290.0, 150.0],
    ]);
    let laid = Projection::between(&frame, &away).unwrap();
    let look = move |since: f64| VisualStyle {
        laid,
        ..driving(100.0)(since)
    };
    let pixels = draw(vec![vec![moving(plain(1, "FF0000"), look)]]);
    let seen = |x: f64| {
        let [x, y] = laid.apply([x, 0.0]).unwrap();
        point(&pixels, x, y)
    };
    assert_color(seen(0.0), RED);
    let edge = seen(80.0);
    assert!(
        (i32::from(edge[0]) - i32::from(lit(0.5))).abs() < 8,
        "{edge:?}"
    );
    assert_color(seen(138.0), BLACK);
}

fn left_half(anchor: MaskAnchor) -> Mask {
    Mask {
        shape: MaskShape::Rectangle {
            size: [320.0, 400.0],
            roundness: 0.0,
        },
        operation: MaskOperation::Add,
        anchor,
        center: [-160.0, 0.0],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }
}

/// Маска клипа едет вместе с ним, и край её смазан; маска кадра стоит, и край у неё резкий.
#[test]
fn a_mask_rides_with_what_it_is_fixed_to() {
    let shot = |anchor| {
        let mut clip = moving(plain(1, "FF0000"), driving(60.0));
        clip.masks = vec![left_half(anchor)].into();
        draw(vec![vec![clip]])
    };
    let riding = shot(MaskAnchor::Clip);
    assert_color(point(&riding, 0.0, 0.0), [lit(0.5), 0, 0]);
    assert_color(point(&riding, 15.0, 0.0), [lit(0.25), 0, 0]);
    let standing = shot(MaskAnchor::Frame);
    assert_color(point(&standing, -3.0, 0.0), RED);
    assert_color(point(&standing, 3.0, 0.0), BLACK);
    // Свой край у слоя смазан и там и там.
    for pixels in [&riding, &standing] {
        assert_color(point(pixels, -80.0, 0.0), [lit(0.5), 0, 0]);
    }
}

/// Режим наложения работает на каждом месте следа, а не на готовом полупрозрачном следе.
#[test]
fn blend_modes_and_opacity_keep_working() {
    let over = |blend, opacity| {
        let mut clip = moving(plain(2, "00FF00"), move |since| VisualStyle {
            opacity,
            ..driving(100.0)(since)
        });
        clip.blend = blend;
        draw(vec![vec![plain(1, "FF0000")], vec![clip]])
    };
    let added = over(BlendMode::Add, 1.0);
    assert_color(point(&added, 0.0, 0.0), [255, 255, 0]);
    assert_color(point(&added, 80.0, 0.0), [255, lit(0.5), 0]);
    let faint = over(BlendMode::Normal, 0.5);
    assert_color(point(&faint, 0.0, 0.0), [128, 128, 0]);
    assert_color(point(&faint, 200.0, 0.0), RED);
}

#[test]
fn a_layer_in_a_compound_is_blurred_by_the_time_that_passes_inside() {
    let shot = |speed: i64| {
        let mover = moving(plain(1, "FF0000"), driving(100.0));
        let mut inner = timeline(vec![vec![plain(2, "000000")], vec![mover]]);
        inner.duration = seconds(2.0);
        let mut segment = MediaSegment::new(Material::Montage(Arc::new(inner)), seconds(SHOT));
        segment.pace = steady(speed);
        let mut outer = clip(7, VisualContent::Media(segment), VisualStyle::default());
        outer.range = range(SHOT, 2.0);
        draw(vec![vec![outer]])
    };
    let usual = shot(1);
    assert_color(point(&usual, 80.0, 0.0), [lit(0.5), 0, 0]);
    assert_color(point(&usual, 135.0, 0.0), BLACK);
    // Вдвое быстрее — след вдвое длиннее; назад — такой же, как вперёд; стоп-кадр не резче хода.
    assert_color(point(&shot(2), 130.0, 0.0), [lit(0.25), 0, 0]);
    assert_color(point(&shot(-1), 110.0, 0.0), [lit(0.2), 0, 0]);
    assert_color(point(&shot(0), 110.0, 0.0), [lit(0.2), 0, 0]);
}

/// За краем клипа его нет, и затвор туда не заглядывает: первый кадр не светлеет.
#[test]
fn the_first_frame_is_as_solid_as_the_others() {
    let mut clip = moving(plain(1, "FF0000"), driving(100.0));
    clip.range = range(SHOT, 2.0);
    let pixels = draw(vec![vec![clip]]);
    assert_color(point(&pixels, 40.0, 0.0), RED);
    assert_color(point(&pixels, 105.0, 0.0), [lit(0.5), 0, 0]);
    assert_color(point(&pixels, -83.0, 0.0), BLACK);
}

/// Слой вошёл из ничего: у нулевого размера нет картинки, но кадр от этого не ломается.
#[test]
fn a_layer_growing_out_of_nothing_is_drawn() {
    let look = |since: f64| VisualStyle {
        scale_x: (0.02 + since * 6.0).max(0.0),
        scale_y: (0.02 + since * 6.0).max(0.0),
        ..VisualStyle::default()
    };
    let pixels = draw(vec![vec![moving(plain(1, "FF0000"), look)]]);
    let middle = point(&pixels, 0.0, 0.0);
    assert!(middle[0] > 180, "{middle:?}");
}

const INK: Rgba = Rgba {
    red: 255,
    green: 255,
    blue: 255,
    alpha: 255,
};

/// Все буквы едут вбок и вниз с одной скоростью, в пикселях за выдержку.
#[derive(Debug)]
struct Flight([f64; 2], TextUnit);

impl TextMotionSource for Flight {
    fn poses_at(&self, at: Moment<'_>, count: &TextCount) -> Vec<UnitPoses> {
        let since = (at.at.as_secs_f64() - SHOT) * FPS / FILM.share;
        let pose = TextPose {
            offset: self.0.map(|way| way * since),
            scale: 1.0,
            stretch: 1.0,
            about: None,
            rotation_degrees: 0.0,
            blur: 0.0,
            opacity: 1.0,
        };
        vec![UnitPoses {
            unit: self.1,
            poses: vec![pose; count.of(self.1)],
        }]
    }
    fn most_blur(&self, _at: Moment<'_>) -> f64 {
        0.0
    }
}

/// Титр из одной сплошной подложки: по прямым краям след легко померить.
fn title(motion: Option<Flight>) -> VisualClip {
    let mut look = TextLook::plain(80.0, INK);
    look.plate = Some(TextPlate {
        color: INK,
        padding: 10.0,
        roundness: 0.0,
        shape: PlateShape::Block,
    });
    let content = TextContent {
        text: "MOTION".into(),
        font: TextFont::default(),
        parts: Vec::new(),
        alignment: TextAlignment::Center,
        placement: TextPlacement::MIDDLE,
        motion: motion.map(|motion| Arc::new(motion) as Arc<dyn TextMotionSource>),
        word_starts: Vec::new(),
        digits: Digits::AsDrawn,
        counting: None,
        look: TextLooks::Constant(look),
    };
    let content = VisualContent::Text(Box::new(content));
    clip(1, content, VisualStyle::default())
}

/// Титр без подложки: одни буквы.
fn letters_only(mut title: VisualClip) -> VisualClip {
    if let VisualContent::Text(content) = &mut title.content {
        content.look = TextLooks::Constant(TextLook::plain(80.0, INK));
    }
    title
}

/// Буквы, летящие внутри титра, смазаны так же, как титр, летящий целиком.
#[test]
fn flying_letters_smear_like_a_flying_title() {
    let flown = |title: VisualClip| {
        let look = |since: f64| VisualStyle {
            offset_x: since * 90.0 * FPS / FILM.share,
            ..VisualStyle::default()
        };
        draw(vec![vec![moving(title, look)]])
    };
    let own = |mut title: VisualClip| {
        title.shutter = Some(FILM);
        draw(vec![vec![title]])
    };
    let block = Flight([90.0, 0.0], TextUnit::Whole);
    let letters = Flight([90.0, 0.0], TextUnit::Letter);
    for (whole, inside, sharp) in [
        (flown(title(None)), own(title(Some(block))), title(None)),
        (
            flown(letters_only(title(None))),
            own(letters_only(title(Some(letters)))),
            letters_only(title(None)),
        ),
    ] {
        let close = likeness(&whole, &inside);
        assert!(close > 32.0, "{close}");
        // Без смаза это была бы совсем другая картинка.
        let far = likeness(&draw(vec![vec![sharp]]), &inside);
        assert!(far < close - 12.0, "{far} против {close}");
    }
}

/// Быстрый титр смазан, а стоящий рядом — резкий: до последнего бита такой же, как без смаза.
#[test]
fn a_standing_title_stays_sharp() {
    let mut standing = title(Some(Flight([0.0, 0.0], TextUnit::Letter)));
    let before = draw(vec![vec![standing.clone()]]);
    standing.shutter = Some(FILM);
    assert!(before.tight() == draw(vec![vec![standing]]).tight());
    let point = point(&before, 0.0, 0.0);
    assert_color(point, WHITE);
}

/// Полсотни картинок летящих букв складываются по одной: память занимают лишь несколько из них.
#[test]
fn flying_letters_take_the_memory_of_a_few_canvases() {
    let own = gpu::Gpu::headless(gpu::Validation::Strict).unwrap();
    let mut letters = title(Some(Flight([300.0, 0.0], TextUnit::Letter)));
    letters.shutter = Some(FILM);
    let mut renderer = FrameRenderer::new(own.clone(), RenderPace::Offline);
    let timeline = timeline(vec![vec![letters]]);
    let frame = renderer.render(&timeline, seconds(SHOT), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    let canvas = u64::from(CANVAS.width * CANVAS.height * 8);
    let used = own.memory().used(gpu::Purpose::Canvas);
    // Холст кадра, картинка титра и две суммы, каждая вдвое больше холста; остальное — запас.
    assert!(used < canvas * 9, "{} холстов", used / canvas);
}

/// Эффект ложится на каждую картинку летящих букв.
#[test]
fn effects_stay_on_flying_letters() {
    let mut letters = title(Some(Flight([90.0, 0.0], TextUnit::Letter)));
    letters.shutter = Some(FILM);
    letters.effects = vec![plain_effect(VideoEffect::Stencil(0.0))].into();
    let pixels = draw(vec![vec![plain(9, "FFFFFF")], vec![letters]]);
    assert_color(point(&pixels, 0.0, 0.0), BLACK);
    assert_color(point(&pixels, 300.0, 170.0), WHITE);
}

fn plain_effect(effect: VideoEffect) -> MaskedEffect {
    MaskedEffect {
        effect,
        masks: Vec::new(),
        origin: None,
    }
}

/// Сколько стоит смаз в полном кадре. Запускать без проверки Vulkan: `FASTICREATOR_GPU_CHECK=0`.
#[test]
#[ignore = "замер скорости"]
fn price_of_the_blur() {
    let size = PixelSize {
        width: 1920,
        height: 1080,
    };
    let price = |name: &str, clip: VisualClip| {
        for shutter in [None, Some(FILM)] {
            let mut clip = clip.clone();
            clip.shutter = shutter;
            let mut timeline = timeline(vec![vec![plain(9, "336699")], vec![clip]]);
            timeline.canvas = size;
            timeline.material_frame = timeline.canvas;
            let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
            let mut took = Vec::new();
            for _ in 0..12 {
                let start = std::time::Instant::now();
                let frame = renderer.render(&timeline, seconds(SHOT), size).unwrap();
                let drawn = start.elapsed();
                read_pixels(&frame);
                took.push((start.elapsed(), drawn));
            }
            took.sort();
            println!("{name}, смаз {}: {:?}", shutter.is_some(), took[6]);
        }
    };
    let whole = |way: f64| {
        move |since: f64| VisualStyle {
            offset_x: since * way * FPS / FILM.share,
            ..VisualStyle::default()
        }
    };
    price(
        "кадр целиком, 60 пикселей",
        moving(plain(1, "FF0000"), whole(60.0)),
    );
    price(
        "кадр целиком, 300 пикселей",
        moving(plain(1, "FF0000"), whole(300.0)),
    );
    price(
        "четверть, 300 пикселей",
        moving(plain(1, "FF0000"), driving(300.0)),
    );
    let letters = |way: f64| title(Some(Flight([way, 0.0], TextUnit::Letter)));
    price("буквы, 40 пикселей", letters(40.0));
    price("буквы, 300 пикселей", letters(300.0));
}
