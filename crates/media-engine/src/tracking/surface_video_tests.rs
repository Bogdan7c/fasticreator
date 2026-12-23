#![allow(clippy::unwrap_used)]
//! Плоскость предмета на видео с заранее известной перспективой: от чтения файла до углов рамки.
use super::{
    tests::{FRAME, HEIGHT, WIDTH, neural, order},
    *,
};
use crate::test_support::{gpu, media};

/// Рамка предмета внутри его картинки 640 на 360.
const HOME: Quad = Quad([
    [200.0, 110.0],
    [440.0, 110.0],
    [440.0, 250.0],
    [200.0, 250.0],
]);

/// Где на экране углы всей картинки предмета в кадре `n`: по паре выражений на угол, порядок
/// углов — как у фильтра, сначала верхние, затем нижние.
type Corners = [[&'static str; 2]; 4];

/// Правый край уходит от камеры, а сам предмет едет вправо и вниз.
const TURNING: Corners = [
    ["n*0.6", "n*0.2-n*0.5"],
    ["640-n*1.1", "n*0.2+n*1.1"],
    ["n*0.6", "360+n*0.2+n*0.5"],
    ["640-n*1.1", "360+n*0.2-n*1.1"],
];

/// Картинка с узором ложится на другую в настоящей перспективе. Вокруг предмета она прозрачная.
fn tilting(name: &str, corners: &Corners, over: &str) -> PathBuf {
    let pattern = |size: &str, seed: u32| {
        format!(
            "color=gray:s={size}:r=30:d=3,format=gray,noise=c0s=100:c0_seed={seed},gblur=sigma=1.6,\
eq=contrast=3"
        )
    };
    let places: Vec<String> = corners
        .iter()
        .enumerate()
        .map(|(index, [x, y])| {
            // Фильтр считает кадры с единицы.
            let [x, y] = [x, y].map(|text| text.replace('n', "(on-1)"));
            format!("x{index}={x}:y{index}={y}")
        })
        .collect();
    let graph = format!(
        "{}[far];{},format=gbrap,pad=640:360:200:110:color=black@0,perspective={}:sense=destination\
:eval=frame:interpolation=cubic[near];[far]crop=640:360:x=150-n:y=40,format=gbrp[back];\
[back][near]overlay=format=gbrp{over},scale=out_color_matrix=bt709,format=yuv420p",
        pattern("1000x500", 11),
        pattern("240x140", 5),
        places.join(":"),
    );
    media(
        name,
        &format!(
            "-filter_complex {graph} -t 3 -c:v ffv1 -g 1 \
-colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv"
        ),
    )
}

/// Те же числа для проверки: простые суммы вида `640-n*1.1`.
fn value(text: &str, n: f64) -> f64 {
    let signed = text.replace('-', "+-");
    let parts = signed.split('+').filter(|part| !part.is_empty());
    let number = |part: &str| -> f64 {
        part.split('*')
            .map(|factor| match factor {
                "n" => n,
                "-n" => -n,
                other => other.parse::<f64>().unwrap(),
            })
            .product()
    };
    parts.map(number).sum()
}

fn known(corners: &Corners, frame: i32) -> Quad {
    let [a, b, c, d] =
        corners.map(|[x, y]| [value(x, f64::from(frame)), value(y, f64::from(frame))]);
    let whole = Quad::upright([WIDTH / 2.0, HEIGHT / 2.0], [WIDTH, HEIGHT]);
    let plane = projection::Projection::between(&whole, &Quad([a, b, d, c])).unwrap();
    plane.apply_quad(&HOME).unwrap()
}

fn worst_corner(sighting: &Sighting, known: &Quad) -> f64 {
    let found = sighting
        .surface
        .map(|[x, y]| [x * WIDTH + WIDTH / 2.0, y * WIDTH + HEIGHT / 2.0]);
    let pairs = found.0.iter().zip(&known.0);
    pairs
        .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
        .fold(0.0, f64::max)
}

fn path(file: PathBuf) -> Vec<(i32, Sighting)> {
    let order = order(file, 0.0, [320.0, 180.0], [240.0, 140.0]);
    let mut seen = Vec::new();
    track(&gpu(), &neural(), &order, &mut |sighting, _| {
        let number = (sighting.from.as_secs_f64() / FRAME).round() as i32;
        seen.push((number, sighting));
        true
    })
    .unwrap();
    seen
}

/// Предмет растёт вдвое, заваливается назад и поворачивается: первый вид к концу уже не узнать.
const FALLING: Corners = [
    ["0-n*1.1", "0-n*0.2"],
    ["640+n*1.1", "0-n*0.6"],
    ["0-n*2.6", "360+n*2.2"],
    ["640+n*2.8", "360+n*1.6"],
];

#[test]
fn corners_stay_on_a_surface_that_grows_and_falls_back() {
    let path = path(tilting("surface-fall.mkv", &FALLING, ""));
    assert_eq!(path.len(), 90);
    for (frame, sighting) in &path {
        let miss = worst_corner(sighting, &known(&FALLING, *frame));
        assert!(miss < 2.0, "кадр {frame}: промах {miss:.2}, {sighting:?}");
    }
}

#[test]
fn corners_return_after_the_surface_was_covered() {
    let cover = ",drawbox=x=0:y=0:w=640:h=360:color=black:t=fill:enable='between(n,30,42)'";
    let path = path(tilting("surface-cover.mkv", &TURNING, cover));
    for (frame, sighting) in &path {
        let miss = worst_corner(sighting, &known(&TURNING, *frame));
        if (31..42).contains(frame) {
            assert_eq!(sighting.trust, Trust::Hidden, "кадр {frame}");
        } else if !(30..=45).contains(frame) {
            assert!(miss < 1.0, "кадр {frame}: промах {miss:.2}, {sighting:?}");
        }
    }
}

#[test]
fn corners_stay_on_a_surface_that_turns_away() {
    let path = path(tilting("surface-turn.mkv", &TURNING, ""));
    assert_eq!(path.len(), 90);
    for (frame, sighting) in &path {
        let miss = worst_corner(sighting, &known(&TURNING, *frame));
        assert!(miss < 1.0, "кадр {frame}: промах {miss:.2}, {sighting:?}");
        assert!(sighting.is_surface_sure, "кадр {frame}");
    }
}
