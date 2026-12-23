//! Вопрос к сети «что здесь?»: рамка, точка или ничего, если предмет она уже помнит.
use super::{
    decide::{Decide, POINT, POINTS},
    image::Image,
};
use crate::{
    error::Result,
    session::{Input, Session},
};
use gpu::{Computation, Slice};

/// Виды точек подсказки, как их знает сеть.
const EMPTY: f32 = -1.0;
const INSIDE: f32 = 1.0;
const TOP_LEFT: f32 = 2.0;
const BOTTOM_RIGHT: f32 = 3.0;

const NOTHING: [f32; POINT as usize] = [0.0, 0.0, EMPTY, 0.0];

pub(super) struct Question {
    points: [[f32; POINT as usize]; POINTS as usize],
    /// Можно ли понять вопрос по-разному: тогда сеть выбирает из нескольких ответов.
    is_vague: bool,
    /// Сколько точек сеть видит, считая пустую: она закрывает список.
    known: u32,
}

impl Question {
    /// Предмет в рамке: левый, верхний, правый и нижний край в долях кадра.
    pub(super) fn framed([left, top, right, bottom]: [f32; 4], picture: u32) -> Self {
        let corner = |x, y, kind| point([x, y], kind, picture);
        Self {
            points: [
                corner(left, top, TOP_LEFT),
                corner(right, bottom, BOTTOM_RIGHT),
                NOTHING,
            ],
            is_vague: false,
            known: 3,
        }
    }

    /// Предмет под точкой, в долях кадра. Это может быть и вещь целиком, и её часть.
    pub(super) fn pointed(at: [f32; 2], picture: u32) -> Self {
        Self {
            points: [point(at, INSIDE, picture), NOTHING, NOTHING],
            is_vague: true,
            known: 2,
        }
    }

    /// Предмет, который сеть помнит.
    pub(super) const fn remembered() -> Self {
        Self {
            points: [NOTHING; POINTS as usize],
            is_vague: true,
            known: 2,
        }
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
        if portion > 0 {
            return session.run_portion(computation, portion, &[]);
        }
        let rules = [
            f32::from(self.is_vague),
            Decide::open_tokens(self.known) as f32,
        ];
        let inputs = [
            (decide.recalled, Input::Buffer(recalled)),
            (decide.fine, Input::Buffer(seen.rows(image.seen.fine))),
            (decide.middle, Input::Buffer(seen.rows(image.seen.middle))),
            (decide.points, Input::Numbers(self.points.as_flattened())),
            (decide.rules, Input::Numbers(&rules)),
        ];
        session.run_portion(computation, 0, &inputs)
    }
}

/// Сеть училась на серединах точек кадра.
fn point([x, y]: [f32; 2], kind: f32, picture: u32) -> [f32; POINT as usize] {
    let shift = 0.5 / picture as f32;
    [x + shift, y + shift, kind, 0.0]
}
