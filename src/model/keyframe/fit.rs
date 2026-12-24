//! Подбор кривой под готовое движение: столько кусков, чтобы разницы не было видно, и не больше.
//!
//! Кусок — кубическая кривая по времени. Её концы стоят на самом движении, а две средние точки
//! ищутся методом наименьших квадратов. Поэтому дуга становится парой ключей, которые человек
//! может править, а не ключом на каждый кадр.
use super::{Curve, CurveHandle, Easing};
use crate::model::time::Time;

/// Разница, которой не видно, в пикселях проекта.
pub(super) const INVISIBLE: f32 = 0.25;
/// Каждый отрезок делится не больше стольких раз подряд: дальше куски короче кадра.
const MOST_HALVINGS: u8 = 6;
/// По стольким равным шагам кусок сравнивается с настоящим движением.
const STEPS: usize = 16;

/// Движение на куске: значения через равные доли времени, оба конца включены.
pub(super) type Samples<T> = [T; STEPS + 1];

/// Доля времени, на которой взят образец.
pub(super) fn share_of(step: usize) -> f32 {
    step as f32 / STEPS as f32
}

/// Делит отрезок, пока `fit` не подберёт каждому куску кривую. Возвращает куски по порядку.
/// Последним кускам хватает и `rough`: дальше делить уже нечего.
pub(super) fn pieces<T: Copy, P>(
    (start, end): (Time, Time),
    value_at: impl Fn(Time) -> T,
    fit: impl Fn(&Samples<T>) -> Option<P>,
    rough: impl Fn(&Samples<T>) -> P,
) -> Vec<(Time, P)> {
    let mut waiting = vec![(start, end, 0)];
    let mut found = Vec::new();
    while let Some((from, to, halvings)) = waiting.pop() {
        let length = to.ticks() - from.ticks();
        let samples = std::array::from_fn(|step| {
            let passed = length * step as i64 / STEPS as i64;
            value_at(Time::from_ticks(from.ticks() + passed))
        });
        match fit(&samples) {
            Some(piece) => found.push((from, piece)),
            None if halvings == MOST_HALVINGS || length < 2 => found.push((from, rough(&samples))),
            None => {
                let middle = Time::from_ticks(from.ticks() + length / 2);
                waiting.extend([(middle, to, halvings + 1), (from, middle, halvings + 1)]);
            }
        }
    }
    found
}

/// Две средние точки кубической кривой, которая ближе всего к образцам.
pub(super) fn middle_points(samples: &Samples<f32>) -> [f32; 2] {
    let (first, last) = (samples[0], samples[STEPS]);
    // Нормальные уравнения два на два: матрица зависит только от шагов, поэтому не вырождена.
    let (mut near, mut both, mut far) = (0.0_f32, 0.0_f32, 0.0_f32);
    let (mut to_near, mut to_far) = (0.0_f32, 0.0_f32);
    for (step, value) in samples.iter().enumerate() {
        let [start, second, third, end] = weights(share_of(step));
        let left = value - start * first - end * last;
        near += second * second;
        both += second * third;
        far += third * third;
        to_near += second * left;
        to_far += third * left;
    }
    let area = near * far - both * both;
    [
        (to_near * far - to_far * both) / area,
        (to_far * near - to_near * both) / area,
    ]
}

/// Насколько весит каждая из четырёх точек кубической кривой.
fn weights(at: f32) -> [f32; 4] {
    let rest = 1.0 - at;
    [
        rest * rest * rest,
        3.0 * rest * rest * at,
        3.0 * rest * at * at,
        at * at * at,
    ]
}

/// Плавность, с которой значение идёт по образцам. `None` — одной кривой не хватает.
pub(super) fn easing(samples: &Samples<f32>, tolerance: f32) -> Option<Easing> {
    let (first, last) = (samples[0], samples[STEPS]);
    let way = last - first;
    let is_even = samples
        .iter()
        .enumerate()
        .all(|(step, value)| (first + way * share_of(step) - value).abs() <= tolerance);
    if is_even {
        return Some(Easing::default());
    }
    let middle = middle_points(samples);
    let is_near = samples.iter().enumerate().all(|(step, value)| {
        let [start, second, third, end] = weights(share_of(step));
        let fitted = start * first + second * middle[0] + third * middle[1] + end * last;
        (fitted - value).abs() <= tolerance
    });
    // Плавность считается в долях пути: туда и обратно за один ключ она не водит.
    if !is_near || way.abs() <= tolerance {
        return None;
    }
    let share = |value: f32| (value - first) / way;
    // Ручки на третях времени: тогда время идёт ровно, и кривая — та самая кубическая.
    let start = CurveHandle::new(1.0 / 3.0, share(middle[0]))?;
    let finish = CurveHandle::new(2.0 / 3.0, share(middle[1]))?;
    Some(Easing::Curve(Curve { start, finish }))
}
