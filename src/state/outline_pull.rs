//! Край предмета, который тянут мышью: линия подаётся вокруг руки плавно, как резиновая.
use crate::model::mask::FixAction;

/// Замкнутая линия в долях сторон кадра. Последняя точка соединяется с первой.
pub type Ring = Vec<[f32; 2]>;

/// Точки линии стоят не реже этой доли высоты кадра: иначе край ломался бы углами.
const STEP: f32 = 0.005;
/// Точка, которая сдвинулась меньше этой доли высоты, осталась на месте.
const STILL: f32 = 0.0005;

#[derive(Debug, Clone, PartialEq)]
pub struct Pull {
    /// Линия, какой она была.
    ring: Ring,
    /// Она же сейчас.
    moved: Ring,
    /// Длина линии от захваченной точки до каждой, по короткой стороне, в долях высоты кадра.
    away: Vec<f32>,
    /// Где взялись.
    from: [f32; 2],
    /// Ширина кадра, делённая на высоту.
    aspect: f32,
}

impl Pull {
    /// Берётся за ближайшую линию не дальше `reach` долей высоты. `None` — рядом её нет.
    pub fn grab(rings: &[Ring], at: [f32; 2], reach: f32, aspect: f32) -> Option<Self> {
        let rings = rings.iter().filter(|ring| ring.len() > 2);
        let rings = rings.map(|ring| dense(ring, aspect));
        let near = |ring: &Ring| {
            let points = ring.iter().enumerate();
            let far = points.map(|(place, point)| (place, length(*point, at, aspect)));
            far.min_by(|a, b| a.1.total_cmp(&b.1))
        };
        let (ring, place, far) = rings
            .filter_map(|ring| near(&ring).map(|(place, far)| (ring, place, far)))
            .min_by(|a, b| a.2.total_cmp(&b.2))?;
        (far <= reach).then(|| Self {
            away: along(&ring, place, aspect),
            moved: ring.clone(),
            ring,
            from: at,
            aspect,
        })
    }

    /// Ведёт захваченную точку к `at`. `spread` — какой кусок линии подаётся следом; за далёкой рукой тянется
    /// больший, чтобы край не вытягивался иглой.
    pub fn lead(&mut self, at: [f32; 2], spread: f32) {
        let by = [0, 1].map(|axis| at[axis] - self.from[axis]);
        let spread = spread.max(length(at, self.from, self.aspect)).max(STEP);
        for ((moved, point), away) in self.moved.iter_mut().zip(&self.ring).zip(&self.away) {
            let share = (1.0 - away / spread).max(0.0);
            // Плавно у руки и плавно там, где линия уже стоит на месте.
            let share = share * share * (3.0 - 2.0 * share);
            *moved = [0, 1].map(|axis| (point[axis] + by[axis] * share).clamp(0.0, 1.0));
        }
    }

    pub fn line(&self) -> &[[f32; 2]] {
        &self.moved
    }

    /// Что прибавилось к предмету и что от него отошло: кольца между старой линией и новой. `rings` — все линии
    /// предмета: по ним видно, где у него внутренность, а где дыра.
    pub fn swept(&self, rings: &[Ring]) -> Vec<(FixAction, Ring)> {
        let count = self.ring.len();
        let action = |place: usize| {
            let (old, new) = (self.ring[place], self.moved[place]);
            if length(old, new, self.aspect) < STILL {
                return None;
            }
            let middle = [0, 1].map(|axis| f32::midpoint(old[axis], new[axis]));
            Some(if is_inside(rings, middle) {
                FixAction::Remove
            } else {
                FixAction::Add
            })
        };
        // Обход начинаем с точки, которая стоит на месте: иначе один кусок разрезало бы началом линии.
        let start = (0..count)
            .find(|place| action(*place).is_none())
            .unwrap_or(0);
        let mut swept = Vec::new();
        let mut run: Option<(FixAction, Vec<usize>)> = None;
        for step in 0..=count {
            let place = (start + step) % count;
            let own = action(place).filter(|_| step < count);
            if let Some((known, places)) = &mut run {
                if own == Some(*known) {
                    places.push(place);
                    continue;
                }
                swept.extend(
                    run.take()
                        .map(|(known, places)| (known, self.between(&places))),
                );
            }
            run = own.map(|own| (own, vec![place]));
        }
        swept
    }

    /// Кольцо: по старой линии туда, по новой обратно. По одной соседней точке берётся с каждого конца, там линии
    /// ещё вместе.
    fn between(&self, places: &[usize]) -> Ring {
        let count = self.ring.len();
        let (first, last) = (places[0], places[places.len() - 1]);
        let mut places = places.to_vec();
        places.insert(0, (first + count - 1) % count);
        places.push((last + 1) % count);
        let there = places.iter().map(|place| self.ring[*place]);
        let back = places.iter().rev().map(|place| self.moved[*place]);
        there.chain(back).collect()
    }
}

/// Расстояние в долях высоты кадра.
fn length(a: [f32; 2], b: [f32; 2], aspect: f32) -> f32 {
    ((a[0] - b[0]) * aspect).hypot(a[1] - b[1])
}

fn dense(ring: &Ring, aspect: f32) -> Ring {
    let mut points = Vec::with_capacity(ring.len());
    for (place, from) in ring.iter().enumerate() {
        let to = ring[(place + 1) % ring.len()];
        let parts = (length(*from, to, aspect) / STEP).ceil().max(1.0) as u32;
        points.extend((0..parts).map(|part| {
            let share = part as f32 / parts as f32;
            [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * share)
        }));
    }
    points
}

fn along(ring: &Ring, start: usize, aspect: f32) -> Vec<f32> {
    let count = ring.len();
    let mut away = vec![0.0; count];
    let mut passed = 0.0;
    for step in 1..count {
        let (before, place) = ((start + step - 1) % count, (start + step) % count);
        passed += length(ring[before], ring[place], aspect);
        away[place] = passed;
    }
    let whole = passed + length(ring[(start + count - 1) % count], ring[start], aspect);
    away.iter().map(|away| away.min(whole - away)).collect()
}

/// Внутри ли предмета точка. Дыра — это кольцо в кольце, поэтому считаются пересечения со всеми.
fn is_inside(rings: &[Ring], [x, y]: [f32; 2]) -> bool {
    let sides = rings.iter().flat_map(|ring| {
        (0..ring.len()).map(move |place| (ring[place], ring[(place + 1) % ring.len()]))
    });
    let crossed = sides.filter(|(from, to)| {
        (from[1] > y) != (to[1] > y)
            && x < from[0] + (y - from[1]) / (to[1] - from[1]) * (to[0] - from[0])
    });
    crossed.count() % 2 == 1
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const ASPECT: f32 = 16.0 / 9.0;

    fn square(low: f32, high: f32) -> Ring {
        vec![[low, low], [high, low], [high, high], [low, high]]
    }

    fn area(ring: &Ring) -> f32 {
        let sides = (0..ring.len()).map(|place| (ring[place], ring[(place + 1) % ring.len()]));
        sides
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum::<f32>()
            .abs()
            / 2.0
    }

    #[test]
    fn the_edge_follows_the_hand_and_stays_put_far_from_it() {
        let rings = [square(0.3, 0.7)];
        assert_eq!(Pull::grab(&rings, [0.5, 0.5], 0.02, ASPECT), None);
        assert_eq!(Pull::grab(&[], [0.5, 0.5], 1.0, ASPECT), None);
        let mut pull = Pull::grab(&rings, [0.7, 0.5], 0.02, ASPECT).unwrap();
        pull.lead([0.75, 0.5], 0.1);
        let furthest = pull.line().iter().map(|point| point[0]).fold(0.0, f32::max);
        assert!((furthest - 0.75).abs() < 0.003, "{furthest}");
        let far = pull
            .line()
            .iter()
            .filter(|point| point[1] < 0.35 || point[0] < 0.6);
        assert!(far.clone().count() > 20);
        assert!(far.into_iter().all(|point| {
            let near = |side: f32| (point[0] - side).abs() < 1e-4 || (point[1] - side).abs() < 1e-4;
            near(0.3) || near(0.7)
        }));
        let swept = pull.swept(&rings);
        assert_eq!(swept.len(), 1);
        assert_eq!(swept[0].0, FixAction::Add);
        assert!(area(&swept[0].1) > 0.002);
    }

    #[test]
    fn inwards_means_remove_and_a_hole_is_the_other_way_round() {
        // Предмет с дырой посередине.
        let rings = [square(0.2, 0.8), square(0.4, 0.6)];
        let pulled = |from: [f32; 2], to: [f32; 2]| {
            let mut pull = Pull::grab(&rings, from, 0.02, ASPECT).unwrap();
            pull.lead(to, 0.05);
            let swept = pull.swept(&rings);
            assert_eq!(swept.len(), 1);
            swept[0].0
        };
        assert_eq!(pulled([0.8, 0.5], [0.75, 0.5]), FixAction::Remove);
        assert_eq!(pulled([0.8, 0.5], [0.85, 0.5]), FixAction::Add);
        assert_eq!(
            pulled([0.6, 0.5], [0.55, 0.5]),
            FixAction::Add,
            "дыра сжалась"
        );
        assert_eq!(pulled([0.6, 0.5], [0.65, 0.5]), FixAction::Remove);
        // Вернули на место — ничего не изменилось.
        let mut pull = Pull::grab(&rings, [0.8, 0.5], 0.02, ASPECT).unwrap();
        pull.lead([0.9, 0.5], 0.05);
        pull.lead([0.8, 0.5], 0.05);
        assert_eq!(pull.swept(&rings), vec![]);
    }
}
