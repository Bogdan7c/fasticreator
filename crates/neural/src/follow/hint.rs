//! Как человек показывает предмет: рамка, точки «это он» и «это лишнее» и то прочтение, которое ему
//! подсветилось. Трекер получает ту же подсказку, поэтому ведёт ровно то, что было видно под мышью.

use super::decide::ANSWERS;

/// Столько точек помещается в подсказку. Это форма самой сети, а не вкус: под каждую точку в ней
/// заведено место, и считается оно всегда.
pub const MOST_CLUES: usize = 13;

/// Чем точка приходится предмету.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Object,
    Extra,
}

/// Точка в долях сторон кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clue {
    pub at: [f32; 2],
    pub side: Side,
}

/// Одно из прочтений подсказки: вещь целиком, её часть, часть части. Номер понимает только сеть.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading(pub(super) u8);

impl Reading {
    /// Прочтение, записанное раньше. `None` — такого номера у сети нет.
    pub fn from_number(number: u8) -> Option<Self> {
        (u32::from(number) < ANSWERS).then_some(Self(number))
    }

    /// Под этим номером выбор хранят в проекте.
    pub const fn number(self) -> u8 {
        self.0
    }
}

/// Подсказка целиком. В ней есть хотя бы рамка или точка предмета.
///
/// Точки стоят в том порядке, в каком их ставил человек: каждая следующая поправляет ответ на предыдущие. С чистого
/// листа сеть на те же точки отвечает хуже: новая точка меняла бы и то, что уже было хорошо.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hint {
    frame: Option<[f32; 4]>,
    clues: [Option<Clue>; MOST_CLUES],
    /// Как понять начало подсказки.
    reading: Option<Reading>,
}

impl Hint {
    /// `frame` — левый, верхний, правый и нижний край в долях кадра. `None` — показывать нечего (одни
    /// только лишние точки предмета не называют) или точек больше [`MOST_CLUES`].
    pub fn new(frame: Option<[f32; 4]>, clues: &[Clue]) -> Option<Self> {
        let names_object = frame.is_some() || clues.iter().any(|clue| clue.side == Side::Object);
        let mut places = [None; MOST_CLUES];
        let taken = places.get_mut(..clues.len())?;
        for (place, clue) in taken.iter_mut().zip(clues) {
            *place = Some(*clue);
        }
        names_object.then_some(Self {
            frame,
            clues: places,
            reading: None,
        })
    }

    /// Предмет в рамке.
    pub const fn framed(sides: [f32; 4]) -> Self {
        Self {
            frame: Some(sides),
            clues: [None; MOST_CLUES],
            reading: None,
        }
    }

    /// Предмет под одной точкой.
    pub const fn point(at: [f32; 2]) -> Self {
        let mut clues = [None; MOST_CLUES];
        let side = Side::Object;
        clues[0] = Some(Clue { at, side });
        Self {
            frame: None,
            clues,
            reading: None,
        }
    }

    /// Та же подсказка, прочтение которой человек уже выбрал.
    pub const fn read_as(self, reading: Reading) -> Self {
        Self {
            reading: Some(reading),
            ..self
        }
    }

    /// Сколько раз спросить сеть: о начале подсказки и ещё по разу о каждой следующей точке.
    pub(super) fn rounds(&self) -> usize {
        self.clues().count() - self.opening() + 1
    }

    /// Подсказка, какой она была в этом круге, считая с нуля.
    pub(super) fn round(&self, number: usize) -> Self {
        let known = self.opening() + number;
        let mut clues = self.clues;
        clues.iter_mut().skip(known).for_each(|clue| *clue = None);
        Self {
            frame: self.frame,
            clues,
            // Дальше начала человек уже видит один предмет, и выбирать не из чего.
            reading: self.reading.filter(|_| number == 0),
        }
    }

    /// Сколько первых точек вместе называют предмет: рамке точки не нужны.
    fn opening(&self) -> usize {
        if self.frame.is_some() {
            return 0;
        }
        let mut clues = self.clues();
        clues
            .position(|clue| clue.side == Side::Object)
            .map_or(0, |place| place + 1)
    }

    pub(super) const fn frame(&self) -> Option<[f32; 4]> {
        self.frame
    }

    pub(super) fn clues(&self) -> impl Iterator<Item = &Clue> {
        self.clues.iter().flatten()
    }

    pub(super) const fn reading(&self) -> Option<Reading> {
        self.reading
    }

    /// Одну точку можно понять по-разному; рамку и несколько точек сеть понимает одинаково.
    pub fn is_vague(&self) -> bool {
        self.frame.is_none() && self.clues().count() == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hint_always_names_the_object() {
        let clue = |side| Clue { at: [0.5; 2], side };
        assert_eq!(Hint::new(None, &[]), None);
        assert_eq!(Hint::new(None, &[clue(Side::Extra)]), None);
        assert!(Hint::new(Some([0.0, 0.0, 1.0, 1.0]), &[clue(Side::Extra)]).is_some());
        assert_eq!(Hint::new(None, &[clue(Side::Object); MOST_CLUES + 1]), None);
        assert!(Hint::new(None, &[clue(Side::Object); MOST_CLUES]).is_some());
        assert_eq!(
            Hint::new(None, &[clue(Side::Object)]),
            Some(Hint::point([0.5; 2]))
        );
    }

    #[test]
    fn every_next_clue_is_a_round_of_its_own() {
        let clue = |x, side| Clue { at: [x, 0.5], side };
        let clues = [
            clue(0.1, Side::Object),
            clue(0.2, Side::Extra),
            clue(0.3, Side::Object),
        ];
        let hint = Hint::new(None, &clues).unwrap().read_as(Reading(2));
        assert_eq!(hint.rounds(), 3);
        assert_eq!(hint.round(0), Hint::point([0.1, 0.5]).read_as(Reading(2)));
        assert_eq!(hint.round(1), Hint::new(None, &clues[..2]).unwrap());
        assert_eq!(hint.round(2), Hint::new(None, &clues).unwrap());
        // Рамка называет предмет сама, а лишняя точка одна — нет.
        let frame = [0.0, 0.0, 1.0, 1.0];
        let framed = Hint::new(Some(frame), &clues[..1]).unwrap();
        assert_eq!((framed.rounds(), framed.round(0)), (2, Hint::framed(frame)));
        let late = Hint::new(None, &clues[1..]).unwrap();
        assert_eq!((late.rounds(), late.round(0)), (1, late));
        assert_eq!(Hint::point([0.5; 2]).rounds(), 1);
    }

    #[test]
    fn only_a_lone_point_is_vague() {
        let object = Clue {
            at: [0.5; 2],
            side: Side::Object,
        };
        let extra = Clue {
            at: [0.1; 2],
            side: Side::Extra,
        };
        assert!(Hint::point([0.5; 2]).is_vague());
        assert!(!Hint::new(None, &[object, extra]).unwrap().is_vague());
        assert!(
            !Hint::new(Some([0.0, 0.0, 1.0, 1.0]), &[])
                .unwrap()
                .is_vague()
        );
    }
}
