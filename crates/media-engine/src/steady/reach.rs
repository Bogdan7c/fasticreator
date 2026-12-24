//! Насколько далеко за край кадра можно верить достроенному. Путь камеры получает от этого простор:
//! приближать картинку приходится меньше.
use super::rim::MARGIN;
use crate::tracking::motion::Motion;
use std::sync::Arc;

/// Лучей из середины кадра. Они идут через точки, стоящие вдоль края поровну: сначала верх слева
/// направо, потом правая сторона, низ и левая. Так же стоят и частые лучи в `rim_reach.wgsl`.
pub(super) const RAYS: usize = 128;
const SIDE: usize = RAYS / 4;
/// Видеокарта смотрит по стольким лучам на каждый наш: зазубрина между лучами тоже видна на экране.
const FINER: usize = 4;
pub(super) const PROBES: usize = RAYS * FINER;
/// Насколько яркость на шве вправе расходиться, от нуля до единицы: дальше сосед показывает уже
/// что-то другое, и лучше приблизить картинку, чем показать излом.
const MOST_MISS: f64 = 0.07;
/// Шов судят по стольким лучам в обе стороны.
const DOUBT: usize = 2;

/// Во сколько раз каждый луч длиннее, чем до края кадра.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Reach(pub(super) Arc<[f32; RAYS]>);

/// Где луч пересекает край кадра. Единица — ширина картинки, ноль — её середина.
fn edge_point(ray: usize, aspect: f64) -> [f64; 2] {
    let [x, y] = border(ray * FINER, 1.0);
    [x, y * aspect]
}

/// Конец частого луча. Высота картинки здесь равна её ширине: на ответ она не влияет.
fn border(probe: usize, long: f64) -> [f64; 2] {
    let side = SIDE * FINER;
    let along = (probe % side) as f64 / side as f64 - 0.5;
    let place = match probe / side % 4 {
        0 => [along, -0.5],
        1 => [0.5, along],
        2 => [-along, 0.5],
        _ => [-0.5, -along],
    };
    place.map(|part| part * long)
}

/// Во сколько раз продлить `point`, чтобы он дошёл до прямой через `ends`. `None` — не дойдёт.
fn crossing([one, other]: [[f64; 2]; 2], point: [f64; 2]) -> Option<f64> {
    let way = [other[0] - one[0], other[1] - one[1]];
    let across = |left: [f64; 2], right: [f64; 2]| left[0] * right[1] - left[1] * right[0];
    let speed = across(point, way);
    (speed.abs() > f64::EPSILON).then(|| across(one, way) / speed)
}

impl Reach {
    /// Из ответа видеокарты: длина каждого частого луча и расхождение яркости на шве.
    pub(super) fn trusted(probes: &[[f32; 2]; PROBES]) -> Self {
        let most = 1.0 + 2.0 * MARGIN;
        let long = |probe: usize| f64::from(probes[probe % PROBES][0]).clamp(1.0, most);
        // Граница между нашими лучами — отрезок. Если пустое место заходит внутрь него, оба луча
        // укорачиваются.
        let kept = |ray: usize| {
            let ends = [ray * FINER, (ray + 1) * FINER].map(|probe| border(probe, long(probe)));
            let shares = (1..FINER).map(|step| {
                let probe = ray * FINER + step;
                let known = border(probe, long(probe));
                crossing(ends, known).map_or(1.0, |chord| 1.0 / chord)
            });
            shares.fold(1.0, f64::min)
        };
        Self(Arc::new(std::array::from_fn(|ray| {
            // Одна несхожая точка — это зерно или лист, а не излом: судим по участку.
            let first = ray * FINER + PROBES - DOUBT * FINER;
            let near = 0..=2 * DOUBT * FINER;
            let count = near.clone().count() as f64;
            let misses = near.map(|shift| f64::from(probes[(first + shift) % PROBES][1]));
            if misses.sum::<f64>() > MOST_MISS * count {
                return 1.0;
            }
            let share = kept(ray).min(kept((ray + RAYS - 1) % RAYS));
            (long(ray * FINER) * share).max(1.0) as f32
        })))
    }

    /// Во сколько раз приблизить экран, чтобы за достроенным не показалась пустота. `turn` ставит
    /// кадр на экран. `slack` — на сколько его ещё сдвигают изгибы.
    pub(super) fn needed_zoom(&self, turn: &Motion, slack: f64, aspect: f64) -> f64 {
        let border = |ray: usize| {
            let long = f64::from(self.0[ray]);
            turn.apply(edge_point(ray, aspect).map(|part| part * long))
        };
        // Насколько близко к середине экрана подходит граница, в долях его половины.
        let mut nearest = f64::INFINITY;
        let mut wound = 0.0;
        let mut before = border(RAYS - 1);
        for ray in 0..RAYS {
            let now = border(ray);
            let away = (now[0].abs() / 0.5).max(now[1].abs() / (aspect / 2.0));
            nearest = nearest.min(away);
            let across = before[0] * now[1] - before[1] * now[0];
            wound += across.atan2(before[0] * now[0] + before[1] * now[1]);
            before = now;
        }
        // Граница обходит середину экрана ровно один раз, иначе середина уже за ней.
        if wound.abs() < std::f64::consts::PI || nearest <= slack {
            return f64::INFINITY;
        }
        1.0 / (nearest - slack)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASPECT: f64 = 9.0 / 16.0;

    fn zoom(reach: &Reach, turn: Motion) -> f64 {
        reach.needed_zoom(&turn, 0.0, ASPECT)
    }

    #[test]
    fn a_wider_picture_lets_the_frame_move_without_zoom() {
        let wide = Reach::trusted(&[[1.4, 0.01]; PROBES]);
        let bare = Reach::trusted(&[[1.0, 0.01]; PROBES]);
        let aside = Motion::shift([0.1, 0.0]);
        assert!((zoom(&bare, Motion::STILL) - 1.0).abs() < 1e-6);
        assert!((zoom(&bare, aside) - 1.25).abs() < 1e-6);
        assert!(zoom(&wide, aside) < 1.0, "запас ещё есть");
        // Кадр ушёл с экрана совсем: не поможет ничто.
        assert_eq!(zoom(&bare, Motion::shift([0.7, 0.0])), f64::INFINITY);
    }

    #[test]
    fn a_gap_matters_only_where_the_screen_looks_at_it() {
        let mut rays = [[1.4, 0.01]; PROBES];
        // Правая сторона не достроена.
        rays[SIDE * FINER..=2 * SIDE * FINER].fill([1.0, 0.01]);
        let reach = Reach::trusted(&rays);
        assert!(zoom(&reach, Motion::shift([0.1, 0.0])) <= 1.0);
        assert!(zoom(&reach, Motion::shift([-0.1, 0.0])) > 1.24);
    }

    #[test]
    fn a_notch_between_rays_is_not_shown_and_corners_are_not_cut() {
        let mut rays = [[1.4, 0.01]; PROBES];
        rays[SIDE / 2 * FINER + 1][0] = 1.1;
        let reach = Reach::trusted(&rays);
        assert!((reach.0[SIDE / 2] - 1.1).abs() < 0.01 && reach.0[SIDE / 2 + 2] > 1.39);
        // Достроено только вбок: экран уезжает туда без приближения.
        let wide = std::array::from_fn(|probe| {
            let [x, y] = border(probe, 1.0);
            [(0.7 / x.abs()).min(0.5 / y.abs()) as f32, 0.01]
        });
        let needed = zoom(&Reach::trusted(&wide), Motion::shift([0.05, 0.0]));
        assert!(needed < 1.005, "{needed}");
    }

    #[test]
    fn a_seam_that_does_not_join_is_not_shown() {
        let mut rays = [[1.4, 0.01]; PROBES];
        // Одинокая точка ничего не значит, а целый участок значит.
        rays[3 * SIDE * FINER][1] = 0.5;
        let middle = SIDE / 2 * FINER;
        for ray in &mut rays[middle - 2 * FINER..=middle + 2 * FINER] {
            ray[1] = 0.3;
        }
        let reach = Reach::trusted(&rays);
        assert!(reach.0[3 * SIDE] > 1.3);
        assert_eq!(reach.0[SIDE / 2], 1.0);
        assert!(reach.0[SIDE / 2 + 2 * DOUBT + 1] > 1.3);
        assert!(zoom(&reach, Motion::shift([0.0, 0.05])) > 1.1);
        assert!(zoom(&reach, Motion::shift([0.0, -0.05])) <= 1.0);
    }
}
