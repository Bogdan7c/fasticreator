//! Присланный пакет: команды языка поверх документа.
use document::{
    editor::{Batch, CommandError},
    model::knowledge::Question,
};
use operations::{Account, PackageFault, run};

/// Отказ пакета вместе с вопросами, на которые ему не хватило ответов.
pub(super) struct Faulty {
    pub fault: PackageFault,
    pub questions: Vec<Question>,
}

impl From<CommandError> for Box<Faulty> {
    fn from(cause: CommandError) -> Self {
        let questions = questions_of(Some(&cause));
        Self::new(Faulty {
            fault: cause.into(),
            questions,
        })
    }
}

fn questions_of(cause: Option<&CommandError>) -> Vec<Question> {
    match cause {
        Some(CommandError::NotReady(questions)) => questions.clone(),
        _ => Vec::new(),
    }
}

/// Исполняет присланный пакет.
pub(super) fn run_sent(
    batch: &mut Batch,
    commands: &[protocol::Command],
) -> Result<Account, Box<Faulty>> {
    run(batch, commands).map_err(|fault| {
        let questions = questions_of(batch.unanswered().as_ref());
        Box::new(Faulty { fault, questions })
    })
}
