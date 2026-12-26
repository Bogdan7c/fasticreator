//! Сколько слой прошёл, пока затвор был открыт.
//!
//! Мгновенный прыжок — не движение: ключ с удержанием, склейка ключей. Камера увидела бы в таком
//! кадре два клипа сразу, а человек ждёт один. Поэтому затвор закрывается на прыжке.
use crate::time::{MediaRange, MediaTime};

/// Короче этого пути, в пикселях кадра, смаза не видно: он меньше самого пикселя. Это не настройка,
/// а быстрый путь для слоя, который почти стоит.
const LEAST_TRAVEL: f64 = 0.75;
/// В скольких местах выдержки смотрят на слой.
const LOOKS: usize = 5;
/// Во сколько раз короче становится отрезок, где ищут прыжок: два в этой степени.
const HALVINGS: usize = 12;
/// Больше прыжков за один кадр не разбирают: остаётся то, что ближе к самому кадру.
const MOST_JUMPS: usize = 4;

/// Движение слоя за выдержку.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Travel {
    pub(crate) open: MediaRange,
    /// Самый длинный путь точки слоя, в пикселях кадра.
    pub(crate) pixels: f64,
}

type Points = Vec<[f64; 2]>;

/// Где стоят одни и те же точки слоя в каждый момент. `None` — слоя не видно.
pub(crate) trait Course: FnMut(MediaTime) -> Option<Points> {}
impl<F: FnMut(MediaTime) -> Option<Points>> Course for F {}

/// Движение вокруг момента `at`. `None` — слой стоит.
pub(crate) fn travel(open: MediaRange, at: MediaTime, mut points: impl Course) -> Option<Travel> {
    let mut open = open;
    for _ in 0..=MOST_JUMPS {
        let times = moments(open, LOOKS);
        let looks: Option<Vec<Points>> = times.iter().map(|at| points(*at)).collect();
        let looks = looks?;
        let steps: Vec<f64> = looks
            .windows(2)
            .map(|pair| apart(&pair[0], &pair[1]))
            .collect();
        let pixels: f64 = steps.iter().sum();
        if pixels < LEAST_TRAVEL || !pixels.is_finite() {
            return None;
        }
        let longest =
            (0..steps.len()).max_by(|one, other| steps[*one].total_cmp(&steps[*other]))?;
        // Плавное движение проходит за каждый отрезок понемногу.
        let is_even = steps[longest] < pixels * 0.5;
        let suspect = MediaRange::new(times[longest], times[longest + 1]);
        let jump = (!is_even)
            .then(|| jump_within(suspect, steps[longest], &mut points))
            .flatten();
        let Some(jump) = jump else {
            return Some(Travel { open, pixels });
        };
        // Кадр принадлежит той стороне прыжка, где стоит его момент.
        if jump.end <= at {
            open.start = jump.end;
        } else {
            open.end = jump.start;
        }
        if open.start >= open.end {
            return None;
        }
    }
    None
}

/// Полёт, который ведёт физика: где стоят тела, знает только видеокарта, а сюда приходит верхняя граница пути.
pub(super) fn flight(open: MediaRange, pixels: f64) -> Option<Travel> {
    (pixels >= LEAST_TRAVEL && pixels.is_finite()).then_some(Travel { open, pixels })
}

/// `count` моментов поровну, от начала до конца.
fn moments(open: MediaRange, count: usize) -> Vec<MediaTime> {
    let last = count.saturating_sub(1).max(1) as i64;
    let length = open.duration().ticks();
    (0..count as i64)
        .map(|index| {
            open.start
                .saturating_add(MediaTime::from_ticks(length * index / last))
        })
        .collect()
}

/// Середины `count` равных долей.
pub(super) fn middles(open: MediaRange, count: usize) -> Vec<MediaTime> {
    let parts = 2 * count.max(1) as i64;
    let length = open.duration().ticks();
    let shares = (0..count as i64).map(|index| length * (index * 2 + 1) / parts);
    shares
        .map(|share| open.start.saturating_add(MediaTime::from_ticks(share)))
        .collect()
}

/// Сужает отрезок вокруг самой быстрой его части. Путь плавного движения при этом тает, а прыжок
/// остаётся целиком.
fn jump_within(within: MediaRange, way: f64, points: &mut impl Course) -> Option<MediaRange> {
    let mut within = within;
    let (mut before, mut after) = (points(within.start)?, points(within.end)?);
    for _ in 0..HALVINGS {
        let half = within.duration().ticks() / 2;
        if half == 0 {
            break;
        }
        let middle = within.start.saturating_add(MediaTime::from_ticks(half));
        let look = points(middle)?;
        if apart(&before, &look) > apart(&look, &after) {
            within.end = middle;
            after = look;
        } else {
            within.start = middle;
            before = look;
        }
    }
    (apart(&before, &after) > way * 0.5).then_some(within)
}

/// Самый длинный сдвиг точки. Если точек стало другое число, это уже другая картинка.
fn apart(before: &Points, after: &Points) -> f64 {
    if before.len() != after.len() {
        return f64::MAX.sqrt();
    }
    let moved = before.iter().zip(after);
    moved
        .map(|(from, to)| (to[0] - from[0]).hypot(to[1] - from[1]))
        .fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: MediaTime = MediaTime::from_ticks(1_000_000);

    fn open() -> MediaRange {
        MediaRange::new(
            MediaTime::from_ticks(500_000),
            MediaTime::from_ticks(1_500_000),
        )
    }

    fn along(x: impl Fn(f64) -> f64) -> impl FnMut(MediaTime) -> Option<Points> {
        move |at| Some(vec![[0.0, 0.0], [x(at.ticks() as f64 / 1e6), 0.0]])
    }

    #[test]
    fn a_smooth_move_keeps_the_whole_exposure() {
        let found = travel(open(), AT, along(|at| at * 40.0)).unwrap();
        assert_eq!(found.open, open());
        assert!((found.pixels - 40.0).abs() < 1e-6);
        // Рывок в начале пути — всё ещё движение, а не прыжок.
        let burst = travel(
            open(),
            AT,
            along(|at| 90.0 * (1.0 - (-(at - 0.5) * 30.0).exp())),
        );
        assert_eq!(burst.unwrap().open, open());
    }

    #[test]
    fn a_still_or_trembling_layer_is_left_alone() {
        assert_eq!(travel(open(), AT, along(|_| 5.0)), None);
        assert_eq!(travel(open(), AT, along(|at| at * 0.5)), None);
        assert_eq!(travel(open(), AT, |_| None), None);
    }

    /// Ключ с удержанием: слой стоит до прыжка и после него, и в кадре он один.
    #[test]
    fn a_jump_is_not_smeared() {
        for jump in [0.7, 0.9999, 1.0, 1.2] {
            let place = move |at: f64| if at < jump { 0.0 } else { 300.0 };
            assert_eq!(travel(open(), AT, along(place)), None, "{jump}");
        }
    }

    /// Слой летел, прыгнул и летит дальше: смазан тот полёт, к которому относится кадр.
    #[test]
    fn a_jump_in_a_flight_splits_it() {
        let place = |at: f64| {
            if at < 0.8 {
                at * 40.0
            } else {
                900.0 + at * 40.0
            }
        };
        let found = travel(open(), AT, along(place)).unwrap();
        assert!(
            (found.open.start.ticks() - 800_000).abs() < 200,
            "{found:?}"
        );
        assert_eq!(found.open.end, open().end);
        assert!((found.pixels - 28.0).abs() < 0.5, "{found:?}");
    }

    #[test]
    fn another_number_of_points_is_another_picture() {
        let points = |at: MediaTime| Some(vec![[0.0, 0.0]; if at < AT { 3 } else { 4 }]);
        assert_eq!(travel(open(), AT, points), None);
    }
}
