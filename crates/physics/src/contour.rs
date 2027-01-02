//! Край формы целиком: по нему узнают ту же самую форму.
//!
//! Облик ([`Profile`](crate::Profile)) — десяток чисел, и у двух разных краёв они могут совпасть все до одного. Он отсеивает непохожее быстро, а «та же» говорит только сам край.
use crate::form::Form;

type Point = [f32; 2];
type Side = [Point; 2];

/// Столько раз отрезок делят пополам, разыскивая, вдоль чего он идёт. Не настройка: ближе этого его кусочки уже короче любого допуска, а не нашли и тогда — значит, края разные.
const HALVINGS: u32 = 16;

/// Край формы, отсчитанный от её центра тяжести.
#[derive(Clone, Debug, PartialEq)]
pub enum Contour {
    /// Замкнутые линии.
    Rings(Vec<Vec<Point>>),
    /// У того, что гнётся, вместо края узелки: каждый отвечает сам за себя.
    Knots(Vec<Point>),
}

impl Contour {
    /// Сколько в нём точек: столько места он занимает в файле.
    pub fn points(&self) -> usize {
        match self {
            Self::Rings(rings) => rings.iter().map(Vec::len).sum(),
            Self::Knots(knots) => knots.len(),
        }
    }

    /// Расходятся ли края нигде не дальше чем на `most`. Испорченное число ни к чему не близко.
    pub fn is_within(&self, other: &Self, most: f32) -> bool {
        match (self, other) {
            (Self::Rings(one), Self::Rings(other)) => {
                let [one, other] = [one, other].map(|rings| sides_of(rings));
                // В обе стороны: вырез виден только со стороны того края, у которого он есть.
                runs_along(&one, &other, most) && runs_along(&other, &one, most)
            }
            (Self::Knots(one), Self::Knots(other)) => {
                let mut pairs = one.iter().zip(other);
                one.len() == other.len()
                    && pairs
                        .all(|(one, other)| (one[0] - other[0]).hypot(one[1] - other[1]) <= most)
            }
            (Self::Rings(_), Self::Knots(_)) | (Self::Knots(_), Self::Rings(_)) => false,
        }
    }
}

fn sides_of(rings: &[Vec<Point>]) -> Vec<Side> {
    let sides = rings.iter().flat_map(|ring| {
        let next = ring.iter().cycle().skip(1);
        ring.iter().zip(next).map(|(from, to)| [*from, *to])
    });
    sides.collect()
}

fn runs_along(own: &[Side], other: &[Side], most: f32) -> bool {
    own.iter()
        .all(|side| is_beside(*side, other, most, HALVINGS))
}

/// Идёт ли весь отрезок вдоль чужого края. Оба конца рядом с одним и тем же прямым отрезком — рядом с ним и всё, что между ними.
fn is_beside([from, to]: Side, other: &[Side], most: f32, halvings: u32) -> bool {
    let (mut has_from, mut has_to) = (false, false);
    for side in other {
        let (near_from, near_to) = (away(from, *side) <= most, away(to, *side) <= most);
        if near_from && near_to {
            return true;
        }
        has_from |= near_from;
        has_to |= near_to;
    }
    if !has_from || !has_to || halvings == 0 {
        return false;
    }
    let middle = [0, 1].map(|axis| f32::midpoint(from[axis], to[axis]));
    is_beside([from, middle], other, most, halvings - 1)
        && is_beside([middle, to], other, most, halvings - 1)
}

/// Расстояние от точки до отрезка.
fn away([x, y]: Point, [[ax, ay], [bx, by]]: Side) -> f32 {
    let (along, own) = ([bx - ax, by - ay], [x - ax, y - ay]);
    let long = along[0].mul_add(along[0], along[1] * along[1]);
    let part = if long > 0.0 {
        (own[0].mul_add(along[0], own[1] * along[1]) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (along[0].mul_add(-part, own[0])).hypot(along[1].mul_add(-part, own[1]))
}

impl Form {
    /// Край этой формы.
    pub fn contour(&self) -> Contour {
        let mut rings: Vec<Vec<Point>> = Vec::new();
        let mut last = None;
        for [ax, ay, bx, by] in &self.segments {
            let from = [*ax, *ay];
            // Стороны одной линии идут подряд, и каждая начинается там, где кончилась прошлая.
            match rings.last_mut().filter(|_| last == Some(from)) {
                Some(ring) => ring.push(from),
                None => rings.push(vec![from]),
            }
            last = Some([*bx, *by]);
        }
        Contour::Rings(rings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Outline;

    fn contour(rings: &[Vec<Point>]) -> Contour {
        Form::new(&Outline::Rings(rings.to_vec()))
            .unwrap()
            .contour()
    }

    fn block([x, y]: Point, [width, height]: Point) -> Vec<Point> {
        vec![
            [x, y],
            [x + width, y],
            [x + width, y + height],
            [x, y + height],
        ]
    }

    /// Площадка с вырезами сверху, каждый шириной в единицу. `centers` — слева направо.
    fn notched(centers: [f32; 4]) -> Vec<Point> {
        let notches = centers.iter().flat_map(|center| {
            let (left, right) = (center - 0.5, center + 0.5);
            [[left, 0.0], [left, 3.0], [right, 3.0], [right, 0.0]]
        });
        let top = std::iter::once([-9.5, 0.0]).chain(notches);
        top.chain([[9.5, 0.0], [9.5, 5.0], [-9.5, 5.0]]).collect()
    }

    /// Вырезы переставили так, что размах, площадь, длина края, середина и вытянутость остались прежними. Облик двух площадок один, а край — нет.
    #[test]
    fn notches_in_other_places_make_another_edge() {
        let [one, other] = [[-8.0, -1.0, 1.0, 8.0], [-7.0, -4.0, 4.0, 7.0]].map(notched);
        let profiles = [&one, &other].map(|ring| {
            let form = Form::new(&Outline::Rings(vec![ring.clone()])).unwrap();
            form.profile()
        });
        assert!(profiles[0].distance(&profiles[1]) < 1e-5);
        let [one, other] = [one, other].map(|ring| contour(&[ring]));
        assert!(one.is_within(&one, 0.0));
        assert!(!one.is_within(&other, 0.5) && !other.is_within(&one, 0.5));
    }

    /// Дрогнувший край тот же, даже если на одной из прямых поставили лишнюю точку, а другой край — другой, с какой стороны ни сравни.
    #[test]
    fn a_shaken_edge_is_the_same_edge() {
        let square = contour(&[block([-1.0, -1.0], [2.0, 2.0])]);
        let shaken = contour(&[vec![
            [-1.001, -1.0],
            [0.3, -1.001],
            [1.0, -0.999],
            [1.001, 1.0],
            [-1.0, 1.0],
        ]]);
        assert!(square.is_within(&shaken, 0.004) && shaken.is_within(&square, 0.004));
        assert!(!square.is_within(&shaken, 0.0005));
        let holed = contour(&[
            block([-1.0, -1.0], [2.0, 2.0]),
            block([-0.1, -0.1], [0.2, 0.2]),
        ]);
        assert!(!square.is_within(&holed, 0.1) && !holed.is_within(&square, 0.1));
        assert!(holed.is_within(&holed, 0.0));
    }

    /// Ни к чему не близко и то, чего не посчитать, и узелки, которых стало больше.
    #[test]
    fn what_cannot_be_measured_is_not_close() {
        let knots = |points: &[Point]| Contour::Knots(points.to_vec());
        let two = knots(&[[0.0, 0.0], [1.0, 0.0]]);
        assert!(two.is_within(&knots(&[[0.0, 0.001], [1.0, 0.0]]), 0.01));
        assert!(!two.is_within(&knots(&[[0.0, 0.0]]), 10.0));
        assert!(!two.is_within(&knots(&[[0.0, f32::NAN], [1.0, 0.0]]), 10.0));
        let broken = Contour::Rings(vec![vec![[0.0, 0.0], [f32::NAN, 1.0], [1.0, 1.0]]]);
        assert!(!broken.is_within(&broken, 10.0));
        let empty = Contour::Rings(Vec::new());
        let square = contour(&[block([-1.0, -1.0], [2.0, 2.0])]);
        assert!(!square.is_within(&empty, 10.0) && !empty.is_within(&square, 10.0));
        assert!(!two.is_within(&square, 10.0));
    }
}
