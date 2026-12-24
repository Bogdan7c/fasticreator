//! Вопрос к сети «что здесь?»: рамка, точки или ничего, если предмет она уже помнит. Точки после первой — поправки:
//! о каждой сеть спрашивают отдельно и показывают ей её прошлый ответ.
use super::{
    decide::{Decide, POINT, POINTS},
    hint::{Hint, Reading, Side},
    image::Image,
    run::GivenShape,
};
use crate::{
    error::Result,
    session::{Input, Session},
};
use gpu::{Computation, Slice};

/// Виды точек подсказки, как их знает сеть.
const EMPTY: f32 = -1.0;
const OUTSIDE: f32 = 0.0;
const INSIDE: f32 = 1.0;
const TOP_LEFT: f32 = 2.0;
const BOTTOM_RIGHT: f32 = 3.0;

const NOTHING: [f32; POINT as usize] = [0.0, 0.0, EMPTY, 0.0];

pub(super) struct Question {
    subject: Subject,
    /// Сторона кадра, каким его видит сеть.
    picture: u32,
}

/// О чём спрашивают.
enum Subject {
    Hinted(Hint),
    /// Форма уже известна, от сети нужны только приметы предмета.
    Given(GivenShape),
    /// Предмет, который сеть помнит.
    Remembered,
}

/// Числа одного круга.
struct Round {
    points: [[f32; POINT as usize]; POINTS as usize],
    rules: [f32; 4],
}

impl Question {
    /// Предмет, который показал человек.
    pub(super) const fn hinted(hint: Hint, picture: u32) -> Self {
        Self {
            subject: Subject::Hinted(hint),
            picture,
        }
    }

    /// Предмет, форму которого дали целиком.
    pub(super) const fn given(shape: GivenShape, picture: u32) -> Self {
        Self {
            subject: Subject::Given(shape),
            picture,
        }
    }

    /// Предмет, который сеть помнит.
    pub(super) const fn remembered(picture: u32) -> Self {
        Self {
            subject: Subject::Remembered,
            picture,
        }
    }

    /// На сколько порций делится вопрос вместе со всеми поправками.
    pub(super) fn portions(&self, decide: &Decide) -> usize {
        let rounds = match &self.subject {
            Subject::Hinted(hint) => hint.rounds(),
            Subject::Given(_) | Subject::Remembered => 1,
        };
        rounds * decide.network.portions()
    }

    /// Записывает порцию ответа. `recalled` — мелкие признаки кадра со всем, что помнится.
    pub(super) fn ask(
        &self,
        computation: &mut Computation,
        portion: usize,
        (decide, session): (&Decide, &mut Session),
        (image, seen): (&Image, &Session),
        recalled: Slice<'_>,
    ) -> Result<()> {
        let one = decide.network.portions();
        let (number, portion) = (portion / one, portion % one);
        if portion > 0 {
            return session.run_portion(computation, portion, &[]);
        }
        if number > 0 {
            session.carry(computation, decide.shape, decide.previous)?;
        }
        let Round { points, rules } = self.round(number);
        let given = match &self.subject {
            Subject::Given(shape) => Some(shape.shown_to(decide.given)),
            Subject::Hinted(_) | Subject::Remembered => None,
        };
        let mut inputs = vec![
            (decide.recalled, Input::Buffer(recalled)),
            (decide.fine, Input::Buffer(seen.rows(image.seen.fine))),
            (decide.middle, Input::Buffer(seen.rows(image.seen.middle))),
            (decide.points, Input::Numbers(points.as_flattened())),
            (decide.rules, Input::Numbers(&rules)),
        ];
        if let Some(numbers) = &given {
            inputs.push((decide.previous, Input::Numbers(numbers)));
        }
        session.run_portion(computation, 0, &inputs)
    }

    fn round(&self, number: usize) -> Round {
        let mut points = [NOTHING; POINTS as usize];
        // Пустая точка закрывает список, а без подсказки их две.
        let hint = match &self.subject {
            Subject::Hinted(hint) => hint.round(number),
            Subject::Given(_) => {
                return Round {
                    points,
                    rules: rules(false, 2, None, true),
                };
            }
            Subject::Remembered => {
                return Round {
                    points,
                    rules: rules(true, 2, None, false),
                };
            }
        };
        let corners = hint.frame().map(|[left, top, right, bottom]| {
            [([left, top], TOP_LEFT), ([right, bottom], BOTTOM_RIGHT)]
        });
        let clues = hint.clues().map(|clue| {
            let kind = match clue.side {
                Side::Object => INSIDE,
                Side::Extra => OUTSIDE,
            };
            (clue.at, kind)
        });
        let mut known = 1;
        let shown = corners.into_iter().flatten().chain(clues);
        for (place, (at, kind)) in points.iter_mut().zip(shown) {
            *place = point(at, kind, self.picture);
            known += 1;
        }
        Round {
            points,
            rules: rules(hint.is_vague(), known, hint.reading(), number > 0),
        }
    }
}

/// Правила круга в том порядке, в каком их читает [`Decide::rules`]. `known` — сколько точек сеть видит.
fn rules(is_vague: bool, known: u32, reading: Option<Reading>, corrects: bool) -> [f32; 4] {
    [
        f32::from(is_vague),
        Decide::open_tokens(known) as f32,
        reading.map_or(-1.0, |Reading(number)| number.into()),
        f32::from(corrects),
    ]
}

/// Сеть училась на серединах точек кадра.
fn point([x, y]: [f32; 2], kind: f32, picture: u32) -> [f32; POINT as usize] {
    let shift = 0.5 / picture as f32;
    [x + shift, y + shift, kind, 0.0]
}
