//! Порт решений владельца: окно с вопросом, строка в терминале или готовое правило службы.
use protocol::{Question, QuestionId};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Только это действие и только один раз.
    Once,
    /// Такое же действие можно повторять, пока не выйдет время.
    For(Duration),
    No,
}

/// Кто решает за ядро, когда право выдано с условием «спросить».
pub trait OwnerDecisions: Send + Sync {
    /// `None` — ответа пока нет. Ждать здесь не надо: вопрос спросят снова, пока не выйдет его срок.
    fn answer(&self, question: &Question) -> Option<Answer>;
}

/// Обходит вопросы вне замка ядра. Ответы отдают потом в [`Hub::answer`](crate::Hub::answer).
pub fn consult(owner: &dyn OwnerDecisions, questions: &[Question]) -> Vec<(QuestionId, Answer)> {
    let answered = |question: &Question| Some((question.id, owner.answer(question)?));
    questions.iter().filter_map(answered).collect()
}
