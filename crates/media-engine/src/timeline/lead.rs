//! Физика и чужие фигуры: куда тело увезло фигуру, по которой встают копии и с которой летят частицы, и куда оно увезло
//! само облако. Мест здесь нет: видеокарта берёт их из поз сама.
use super::{BentLine, Posture};
use std::fmt::Debug;

/// Строки перевода точки: `(a·x + b·y + c, d·x + e·y + f)`.
pub type FlatRows = [[f32; 3]; 2];

/// Тело, которое кого-то везёт: поза и её часть.
#[derive(Clone, Debug, PartialEq)]
pub struct Carrier {
    pub posture: Posture,
    pub part: usize,
}

/// Что физика сделала с чужой фигурой. Отрезки самой фигуры при этом стоят там, где она была бы без физики.
#[derive(Clone, Debug, PartialEq)]
pub struct GuideLead {
    /// Верёвка или пружина: ход линии видеокарта пишет вместо отрезков. `None` — форма та же.
    pub line: Option<BentLine>,
    /// Тело, которое везёт фигуру.
    pub source: Option<Carrier>,
    /// Тело, которое везёт того, кто на неё смотрит: облако едет вместе с картинкой, и без поправки уехало бы и место,
    /// откуда частицы летят.
    pub own: Option<Carrier>,
    /// Перевод точки того, кто смотрит, в точку кадра — тоже без физики.
    pub to_frame: FlatRows,
    /// Быстрее этого, в пикселях проекта в секунду, не движется ни одна точка фигуры.
    pub pace: f64,
}

impl GuideLead {
    /// То же самое глазами того, чьи точки получаются из прежних плоским переводом `[a, b, c, d, e, f]`:
    /// `(a·x + b·y + e, c·x + d·y + f)`. `None` — он всё сжимает в точку или в линию.
    pub fn placed(&self, [a, b, c, d, e, f]: [f64; 6]) -> Option<Self> {
        let onto = [[a, b, e], [c, d, f]].map(|row| row.map(|number| number as f32));
        let line = self.line.clone().map(|line| BentLine {
            to_clip: combined(onto, line.to_clip),
            ..line
        });
        Some(Self {
            line,
            to_frame: combined(self.to_frame, reversed(onto)?),
            ..self.clone()
        })
    }
}

/// Облако частиц, которое везёт тело.
#[derive(Clone, Debug, PartialEq)]
pub struct DustRide {
    pub carrier: Carrier,
    pub scope: RideScope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RideScope {
    /// Едут источник и силы, а вылетевшее остаётся в кадре: за предметом тянется след.
    Source,
    /// Едет вся картинка вместе с летящими частицами.
    Cloud,
}

/// Перевод обратно. `None` — он всё сжимает в точку или в линию.
fn reversed([[a, b, x], [c, d, y]]: FlatRows) -> Option<FlatRows> {
    let area = a * d - b * c;
    let rows = [
        [d / area, -b / area, (b * y - d * x) / area],
        [-c / area, a / area, (c * x - a * y) / area],
    ];
    rows.iter()
        .flatten()
        .all(|number| number.is_finite())
        .then_some(rows)
}

/// Сначала `first`, потом `then`.
fn combined(then: FlatRows, first: FlatRows) -> FlatRows {
    let [along, down] = first;
    then.map(|[a, b, shift]| {
        [
            a * along[0] + b * down[0],
            a * along[1] + b * down[1],
            a * along[2] + b * down[2] + shift,
        ]
    })
}

/// Отпечаток словами: у поз он собран из отпечатков расчёта, поэтому самих мест знать не надо.
pub(crate) fn print_of(one: &impl Debug) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut hasher = DefaultHasher::new();
    hasher.write(format!("{one:?}").as_bytes());
    // Ноль занят: он значит «физики нет».
    hasher.finish().max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reversed_move_brings_the_point_back() {
        let rows = [[2.0, 1.0, 30.0], [-1.0, 3.0, -7.0]];
        let whole = combined(reversed(rows).unwrap(), rows);
        let still = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        for (own, wanted) in whole.iter().flatten().zip(still.iter().flatten()) {
            assert!((own - wanted).abs() < 1e-4, "{whole:?}");
        }
        assert_eq!(reversed([[1.0, 2.0, 0.0], [2.0, 4.0, 0.0]]), None);
    }
}
