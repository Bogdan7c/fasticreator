#![allow(clippy::unwrap_used)]
//! Насколько привязанное держится на месте долго: ошибка углов, накопленный увод и дрожание между
//! кадрами. Поверхность движется по формуле, поэтому настоящее место углов известно точно.
use super::{
    tests::{FRAME, HEIGHT, WIDTH, neural, order},
    *,
};
use crate::test_support::{gpu, media, range};

const SECONDS: f64 = 20.0;
/// Узор поверхности внутри картинки 640 на 360.
const HOME: Quad = Quad([
    [200.0, 110.0],
    [440.0, 110.0],
    [440.0, 250.0],
    [200.0, 250.0],
]);

/// Камера в руке: `(смещение, скорость, размах)` колебания каждой координаты каждого угла картинки.
/// Углы ходят почти вместе, поэтому поверхность едет, покачивается и слегка наклоняется.
const SWAYS: [[(f64, f64, f64); 2]; 4] = [
    [(0.0, 0.031, 42.0), (0.0, 0.023, 26.0)],
    [(0.2, 0.031, 46.0), (0.3, 0.023, 34.0)],
    [(0.1, 0.031, 30.0), (0.5, 0.023, 18.0)],
    [(0.3, 0.031, 52.0), (0.2, 0.023, 30.0)],
];
/// Где стоят углы картинки без качания, в порядке фильтра: сначала верхние, потом нижние.
const STILL: [[f64; 2]; 4] = [[0.0, 0.0], [640.0, 0.0], [0.0, 360.0], [640.0, 360.0]];

fn corner(index: usize, axis: usize, frame: f64) -> f64 {
    let (from, speed, sway) = SWAYS[index][axis];
    // В первом кадре углы стоят ровно: рамку обводят по прямой поверхности.
    STILL[index][axis] + sway * ((from + speed * frame).sin() - from.sin())
}

pub(crate) fn known(frame: i32) -> Quad {
    let [a, b, c, d] =
        std::array::from_fn(|index| [0, 1].map(|axis| corner(index, axis, f64::from(frame))));
    let whole = Quad::upright([WIDTH / 2.0, HEIGHT / 2.0], [WIDTH, HEIGHT]);
    let plane = projection::Projection::between(&whole, &Quad([a, b, d, c])).unwrap();
    plane.apply_quad(&HOME).unwrap()
}

/// Ролик, где поверхность качается перед чужим фоном. `over` — что испортить поверх.
fn handheld(name: &str, over: &str) -> PathBuf {
    let pattern = |size: &str, seed: u32| {
        format!(
            "color=gray:s={size}:r=30:d={SECONDS},format=gray,noise=c0s=100:c0_seed={seed},\
gblur=sigma=1.6,eq=contrast=2.4"
        )
    };
    let places: Vec<String> = (0..4)
        .flat_map(|index| [0, 1].map(|axis| (index, axis)))
        .map(|(index, axis)| {
            let (from, speed, sway) = SWAYS[index][axis];
            let side = ["x", "y"][axis];
            // Фильтр считает кадры с единицы.
            format!(
                "{side}{index}={}+{sway}*(sin({from}+{speed}*(on-1))-sin({from}))",
                STILL[index][axis]
            )
        })
        .collect();
    let graph = format!(
        "{}[far];{},format=gbrap,pad=640:360:200:110:color=black@0,perspective={}:sense=destination\
:eval=frame:interpolation=cubic[near];[far]crop=640:360:x=150+60*sin(n*0.02):y=40,format=gbrp[back];\
[back][near]overlay=format=gbrp{over},scale=out_color_matrix=bt709,format=yuv420p",
        pattern("1000x500", 11),
        pattern("240x140", 5),
        places.join(":"),
    );
    media(
        name,
        &format!(
            "-filter_complex {graph} -t {SECONDS} -c:v ffv1 -g 1 \
-colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv"
        ),
    )
}

/// Как держались углы, в пикселях картинки шириной 640.
#[derive(Debug)]
struct Steadiness {
    /// Средний промах угла. Читают глазами, поэтому поле есть только в печати.
    #[expect(dead_code, reason = "виден в печати")]
    miss: f64,
    worst: f64,
    /// На сколько средний промах последних двух секунд больше, чем первых двух.
    drift: f64,
    /// Среднее изменение промаха от кадра к кадру: это глаз видит как дрожь.
    shake: f64,
    /// Доля кадров, где наклон подтверждён.
    sure: f64,
}

fn measure(file: PathBuf) -> Steadiness {
    let mut order = order(file, 0.0, [320.0, 180.0], [240.0, 140.0]);
    order.span = range(0.0, SECONDS);
    let mut misses: Vec<[[f64; 2]; 4]> = Vec::new();
    let mut sure = 0_u32;
    track(&gpu(), &neural(), &order, &mut |sighting, _| {
        let frame = (sighting.from.as_secs_f64() / FRAME).round() as i32;
        let known = known(frame);
        misses.push(std::array::from_fn(|index| {
            let [x, y] = sighting.surface.0[index];
            let [at_x, at_y] = known.0[index];
            [
                x * WIDTH + WIDTH / 2.0 - at_x,
                y * WIDTH + HEIGHT / 2.0 - at_y,
            ]
        }));
        sure += u32::from(sighting.is_surface_sure);
        true
    })
    .unwrap();
    assert_eq!(misses.len() as f64, SECONDS / FRAME);
    let length = |[x, y]: [f64; 2]| x.hypot(y);
    let mean = |numbers: &mut dyn Iterator<Item = f64>| {
        let (sum, count) = numbers.fold((0.0, 0_u32), |(sum, count), it| (sum + it, count + 1));
        sum / f64::from(count)
    };
    let average = |part: &[[[f64; 2]; 4]]| mean(&mut part.iter().flatten().map(|it| length(*it)));
    let steps = misses.windows(2).flat_map(|pair| {
        (0..4).map(|index| length([0, 1].map(|axis| pair[1][index][axis] - pair[0][index][axis])))
    });
    Steadiness {
        miss: average(&misses),
        worst: misses
            .iter()
            .flatten()
            .map(|it| length(*it))
            .fold(0.0, f64::max),
        drift: average(&misses[misses.len() - 60..]) - average(&misses[..60]),
        shake: mean(&mut steps.collect::<Vec<_>>().into_iter()),
        sure: f64::from(sure) / misses.len() as f64,
    }
}

#[test]
fn a_surface_filmed_by_hand_neither_drifts_nor_shakes() {
    // Шум матрицы свой в каждом кадре.
    let over = ",noise=alls=10:allf=t";
    let steady = measure(handheld("steady-noise.mkv", over));
    println!("{steady:.3?}");
    assert!(steady.worst < 1.0 && steady.drift < 0.1, "{steady:?}");
    assert!(steady.shake < 0.15 && steady.sure > 0.98, "{steady:?}");
}

#[test]
fn light_that_changes_does_not_move_the_corners() {
    // Свет плавно гаснет почти вдвое и возвращается, а сбоку лежит яркое пятно блика.
    let over = ",eq=brightness=0.18*sin(n*0.03):contrast=1-0.25*sin(n*0.021):eval=frame\
,drawbox=x=300:y=150:w=46:h=30:color=white@0.8:t=fill,noise=alls=6:allf=t";
    let steady = measure(handheld("steady-light.mkv", over));
    println!("{steady:.3?}");
    assert!(steady.worst < 1.5 && steady.drift < 0.15, "{steady:?}");
    assert!(steady.shake < 0.2 && steady.sure > 0.95, "{steady:?}");
}

/// Рука с чужим узором дважды проходит поперёк и закрывает до половины поверхности.
pub(crate) fn behind_a_hand() -> PathBuf {
    let over = format!(
        "[seen];color=gray:s={}x{}:r=30:d={SECONDS},format=gray,noise=c0s=100:c0_seed=77,\
gblur=sigma=2,eq=contrast=2.4,format=gbrp,colorchannelmixer=rr=1:gg=0.62:bb=0.45[hand];\
[seen][hand]overlay=x=-120+mod(n*3\\,900):y=-20+20*sin(n*0.1):eval=frame:format=gbrp",
        HAND[0], HAND[1]
    );
    handheld("steady-skin.mkv", &over)
}

const HAND: [f64; 2] = [110.0, 400.0];

/// Под рукой ли точка кадра.
pub(crate) fn is_under_the_hand(frame: i32, [x, y]: [f64; 2]) -> bool {
    let n = f64::from(frame);
    let left = -120.0 + (n * 3.0) % 900.0;
    let top = -20.0 + 20.0 * (n * 0.1).sin();
    (left..left + HAND[0]).contains(&x) && (top..top + HAND[1]).contains(&y)
}

#[test]
fn a_hand_that_passes_in_front_does_not_drag_the_corners() {
    let steady = measure(behind_a_hand());
    println!("{steady:.3?}");
    assert!(steady.worst < 2.0 && steady.drift < 0.15, "{steady:?}");
    assert!(steady.shake < 0.2, "{steady:?}");
}
