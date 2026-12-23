//! Цвет под указателем: вопрос к видеокарте и ответ на него.
use crate::state::color_hand::Picked;
use media_engine::error::Result;
use media_engine::scopes::{Pending, ScopePainter};

/// Кадр, о котором спрашивают.
#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    pub(super) number: u64,
    pub(super) picture: &'a gpu::Texture,
    /// Доли сторон кадра.
    pub(super) at: [f32; 2],
}

struct Question {
    frame: u64,
    at: [f32; 2],
    answer: Pending<[f32; 3]>,
    is_answered: bool,
}

#[derive(Default)]
pub(super) struct ColorProbe {
    question: Option<Question>,
    answer: Option<Picked>,
}

impl ColorProbe {
    /// Последний известный цвет и место, которому он принадлежит.
    pub(super) const fn answer(&self) -> Option<Picked> {
        self.answer
    }

    /// Ждёт ли цвет видеокарту.
    pub(super) fn is_waiting(&self) -> bool {
        self.question.as_ref().is_some_and(|it| !it.is_answered)
    }

    /// Спрашивает о новом месте или кадре. Новый вопрос ждёт ответа на прежний: при быстрой мыши
    /// иначе не дождались бы ни одного.
    pub(super) fn follow(
        &mut self,
        painter: &mut ScopePainter,
        asked: Option<Asked<'_>>,
    ) -> Result<()> {
        let Some(asked) = asked else {
            *self = Self::default();
            return Ok(());
        };
        if let Some(question) = self.question.as_mut().filter(|it| !it.is_answered) {
            let Some(color) = question.answer.poll()? else {
                return Ok(());
            };
            question.is_answered = true;
            let at = question.at;
            self.answer = Some(Picked { at, color });
        }
        let is_known = self
            .question
            .as_ref()
            .is_some_and(|it| it.frame == asked.number && it.at == asked.at);
        if !is_known {
            self.question = Some(Question {
                frame: asked.number,
                at: asked.at,
                answer: painter.probe(asked.picture, asked.at)?,
                is_answered: false,
            });
        }
        Ok(())
    }
}
