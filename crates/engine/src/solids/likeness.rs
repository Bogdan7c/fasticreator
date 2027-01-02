//! Та ли это самая физика, если тела собрал другой компьютер.
//!
//! Отпечаток собранных тел сходится только на той же видеокарте: силуэты картинок на другой обводятся чуть иначе. Поэтому рядом с ним в файле лежит облик каждого предмета и сам его край. Облик —
//! десяток чисел, и непохожее он отсеивает сразу, но у двух разных краёв он бывает один и тот же, поэтому «та же» говорит только край.
use super::cast::Cast;
use media_engine::cutouts::OUTLINE_TOLERANCE;
use physics::{Contour, Form, Profile};
use sha2::{Digest as _, Sha256};
use std::collections::{HashMap, HashSet};

/// Насколько облик одного и того же предмета расходится на двух видеокартах, в долях его величины. Что прибавляет к этому обводка, считает [`between_cards`].
///
/// Это не вкус, а измеренная погрешность (проверка `the_same_picture_on_two_cards`, 01.01.2027): у одних и тех же картинок, букв и верёвки облик на программной видеокарте и на Radeon 780M
/// разошёлся самое большее на 0,0018. Сами края там ещё не сверяли, а на одной карте с шумом в один и два уровня яркости они разошлись самое большее на 0,0063: это 0,42 всего допуска. Самые
/// похожие из разных картинок, квадрат и он же со сдвигом на три точки из ста восьмидесяти, расходятся на 0,027, вдвое дальше своего допуска. Больше допуска — картинка другая, и физику считают заново.
const BETWEEN_CARDS: f32 = 0.004;

/// На той же видеокарте силуэт повторяется точь-в-точь, и разойтись может только последний знак.
const ON_SAME_CARD: f32 = 1e-5;

/// Больше точек края в файл не кладут: это защита памяти, а не вкус. Хватает на предмет из сотни точек, который меняет форму пять минут подряд.
const MOST_POINTS: usize = 1 << 20;

/// Облик всех предметов мира.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Shapes {
    /// На какой видеокарте их обводили.
    pub(super) card: u64,
    /// Разные формы: одну и ту же делят десятки букв.
    pub(super) faces: Vec<Face>,
    /// Предметы по порядку тел.
    pub(super) stands: Vec<Stand>,
}

/// Форма, какой её узнают.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Face {
    pub(super) profile: Profile,
    /// `None` — края не поместились. Узнать такую форму можно только по точному отпечатку тел.
    pub(super) contour: Option<Contour>,
    /// Величина точки силуэта, по которому край обвели, в единицах расчёта. Ноль — край посчитан, а не снят.
    pub(super) dot: f32,
}

/// Предмет, который стоит на своей картинке.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Stand {
    /// Которая у него форма. `None` — на этом кадре предмета не видно.
    pub(super) face: Option<usize>,
    /// Где на картинке его середина.
    pub(super) middle: [f32; 2],
}

/// Число, по которому узнают видеокарту и её драйвер.
pub(super) fn card_number(card: &str) -> u64 {
    let digest: [u8; 32] = Sha256::digest(card.as_bytes()).into();
    let mut first = [0; 8];
    first.copy_from_slice(&digest[..8]);
    u64::from_le_bytes(first)
}

impl Shapes {
    pub(super) fn of(cast: &Cast, card: &str) -> Self {
        Self::within(MOST_POINTS, cast, card)
    }

    /// То же, но точек края не больше `most`.
    pub(super) fn within(most: usize, cast: &Cast, card: &str) -> Self {
        let mut faces = Faces {
            forms: &cast.forms,
            dots: &cast.dots,
            known: HashMap::new(),
            own: Vec::new(),
        };
        let mut stands = Vec::new();
        for body in &cast.bodies {
            match &body.living {
                // Кадр, на котором предмета не видно, занимает своё место пустым.
                Some(living) => {
                    let frames = living.forms.iter();
                    stands.extend(frames.map(|form| Stand {
                        face: form.and_then(|form| faces.number_of(form)),
                        middle: [0.0; 2],
                    }));
                }
                // Одну форму делят предметы, которые стоят на своих картинках по-разному: место у каждого своё.
                None => stands.push(Stand {
                    face: faces.number_of(body.form),
                    middle: cast.middle_of(body),
                }),
            }
        }
        let mut faces = faces.own;
        for strip in &cast.strips {
            let spots: Vec<[f32; 2]> = strip.knots.iter().map(|knot| knot.spot).collect();
            let profile = Profile::of_points(&spots);
            stands.push(Stand {
                face: Some(faces.len()),
                middle: profile.middle(),
            });
            faces.push(Face {
                profile,
                contour: Some(Contour::Knots(spots)),
                dot: 0.0,
            });
        }
        let contours = faces.iter().filter_map(|face| face.contour.as_ref());
        if contours.map(Contour::points).sum::<usize>() > most {
            faces.iter_mut().for_each(|face| face.contour = None);
        }
        Self {
            card: card_number(card),
            faces,
            stands,
        }
    }

    /// Те же ли это предметы.
    pub(super) fn are_like(&self, other: &Self) -> bool {
        if self.card == other.card {
            self.are_within(other, |_, _| ON_SAME_CARD)
        } else {
            self.are_within(other, between_cards)
        }
    }

    /// Не дальше ли `most` разошлись у них края, в долях величины предмета. Сколько можно этой паре форм, решает `most`.
    pub(super) fn are_within(&self, other: &Self, most: impl Fn(&Face, &Face) -> f32) -> bool {
        // Одну пару форм встречают столько раз, сколько у неё предметов, а край у неё один.
        let mut same_edges = HashSet::new();
        let mut pairs = self.stands.iter().zip(&other.stands);
        self.stands.len() == other.stands.len()
            && pairs.all(|(one, other_stand)| match (one.face, other_stand.face) {
                (None, None) => true,
                (Some(own), Some(theirs)) => {
                    let (Some(face), Some(known)) = (self.faces.get(own), other.faces.get(theirs))
                    else {
                        return false;
                    };
                    let most = most(face, known);
                    let [standing, known_standing] = [(face, one), (known, other_stand)]
                        .map(|(face, stand)| face.profile.standing_at(stand.middle));
                    standing.distance(&known_standing) <= most
                        && (same_edges.contains(&(own, theirs))
                            || face.has_edge_of(known, most) && same_edges.insert((own, theirs)))
                }
                (Some(_), None) | (None, Some(_)) => false,
            })
    }
}

/// Сколько можно разойтись одной и той же форме на двух видеокартах. Снятый край ещё и обводят линией, а она вправе отойти от него на [`OUTLINE_TOLERANCE`] точек силуэта, на каждой карте в свою
/// сторону: у мелкого предмета это заметная доля. Величину точки берут меньшую из двух: слову файла, которое расширило бы допуск, не верят.
fn between_cards(own: &Face, theirs: &Face) -> f32 {
    let (dot, size) = (own.dot.min(theirs.dot), own.size_beside(theirs));
    let lines = if size > f32::MIN_POSITIVE {
        2.0 * OUTLINE_TOLERANCE * dot / size
    } else {
        0.0
    };
    BETWEEN_CARDS + lines
}

/// Формы, которые уже встретились. Осколки и узелки в облик не входят: они следуют из того, что в него вошло.
struct Faces<'a> {
    forms: &'a [Form],
    dots: &'a HashMap<usize, f32>,
    /// Какой по счёту стала форма мира.
    known: HashMap<usize, usize>,
    own: Vec<Face>,
}

impl Faces<'_> {
    fn number_of(&mut self, form: usize) -> Option<usize> {
        if let Some(known) = self.known.get(&form) {
            return Some(*known);
        }
        let dot = self.dots.get(&form).copied().unwrap_or_default();
        let face = Face::of(self.forms.get(form)?, dot);
        self.own.push(face);
        let number = self.own.len() - 1;
        self.known.insert(form, number);
        Some(number)
    }
}

impl Face {
    fn of(form: &Form, dot: f32) -> Self {
        Self {
            profile: form.profile(),
            contour: Some(form.contour()),
            dot,
        }
    }

    fn size_beside(&self, other: &Self) -> f32 {
        self.profile.size().max(other.profile.size())
    }

    /// Тот же ли у них край. Не записан — значит, неизвестно, и за тот же его не выдают.
    fn has_edge_of(&self, other: &Self, most: f32) -> bool {
        let size = self.size_beside(other);
        let edges = self.contour.as_ref().zip(other.contour.as_ref());
        edges.is_some_and(|(one, other)| one.is_within(other, most * size))
    }
}

#[cfg(test)]
#[path = "likeness_tests.rs"]
pub(super) mod tests;
