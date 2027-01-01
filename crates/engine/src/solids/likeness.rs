//! Та ли это самая физика, если тела собрал другой компьютер.
//!
//! Отпечаток собранных тел сходится только на той же видеокарте: силуэты картинок на другой обводятся чуть иначе. Поэтому рядом с ним в файле лежит облик каждого предмета, и по нему видно, та же
//! это картинка или другая под тем же именем.
use super::cast::Cast;
use physics::{Form, Profile};
use sha2::{Digest as _, Sha256};

/// Насколько могут разойтись края одного и того же силуэта на двух видеокартах, в долях величины предмета.
///
/// Это не вкус, а измеренная погрешность (проверка `the_same_picture_on_two_cards`, 01.01.2027): одни и те же картинки, буквы и верёвка на программной видеокарте и на Radeon 780M разошлись самое
/// большее на 0,0018. А самые похожие из разных картинок, квадрат и он же со сдвигом на три точки из ста восьмидесяти, расходятся на 0,023. Допуск стоит между ними с запасом в обе стороны:
/// расхождение больше — картинка другая, и физику считают заново.
const BETWEEN_CARDS: f32 = 0.004;

/// На той же видеокарте силуэт повторяется точь-в-точь, и разойтись может только последний знак.
const ON_SAME_CARD: f32 = 1e-5;

/// Облик всех предметов мира, по порядку тел.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Shapes {
    /// На какой видеокарте их обводили.
    pub(super) card: u64,
    pub(super) profiles: Vec<Profile>,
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
        // Одну форму делят десятки букв, и меряют её один раз.
        let forms: Vec<Profile> = cast.forms.iter().map(Form::profile).collect();
        let form = |number: usize| forms.get(number).copied().unwrap_or_default();
        let mut profiles = Vec::new();
        for body in &cast.bodies {
            match &body.living {
                // Кадр, на котором предмета не видно, занимает своё место пустым.
                Some(living) => {
                    let frames = living.forms.iter();
                    profiles.extend(frames.map(|own| own.map_or_else(Profile::default, form)));
                }
                // Одну форму делят предметы, которые стоят на своих картинках по-разному: место у каждого своё.
                None => profiles.push(form(body.form).standing_at(cast.middle_of(body))),
            }
        }
        for strip in &cast.strips {
            let spots: Vec<[f32; 2]> = strip.knots.iter().map(|knot| knot.spot).collect();
            profiles.push(Profile::of_points(&spots));
        }
        Self {
            card: card_number(card),
            profiles,
        }
    }

    /// Те же ли это предметы.
    pub(super) fn are_like(&self, other: &Self) -> bool {
        let most = if self.card == other.card {
            ON_SAME_CARD
        } else {
            BETWEEN_CARDS
        };
        self.profiles.len() == other.profiles.len() && self.distance(other) <= most
    }

    fn distance(&self, other: &Self) -> f32 {
        let pairs = self.profiles.iter().zip(&other.profiles);
        let distances = pairs.map(|(one, other)| one.distance(other));
        distances.fold(0.0, f32::max)
    }
}

#[cfg(test)]
#[path = "likeness_tests.rs"]
pub(super) mod tests;
