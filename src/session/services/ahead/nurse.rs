//! Помощник движка под присмотром ряда: зависшего ряд убьёт, а кто его ждёт, тот подаёт признаки жизни.
use crate::{
    engine::helpers::{Nurse, Running},
    session::works::underway::Underway,
};
use serde_json::Value;
use std::{
    io,
    process::{ChildStdin, ChildStdout, Command},
};

/// Работа, которая ждёт помощника.
pub(super) struct ByTheRow<'a>(pub &'a Underway<'a>);

impl Nurse for ByTheRow<'_> {
    fn start(&self, command: &mut Command) -> io::Result<Box<dyn Running>> {
        let mut helper = self.0.help(command).map_err(|refusal| {
            let why = refusal.details.get("why").and_then(Value::as_str);
            io::Error::other(why.unwrap_or("it did not start").to_owned())
        })?;
        let (input, output) = (helper.input.take(), helper.output.take());
        Ok(Box::new(Tended {
            input,
            output,
            // Вместе с этим живёт и сам помощник: бросили — ряд его убьёт.
            is_over: move || Ok(helper.is_over()?.is_some()),
        }))
    }

    /// Вопрос движка — это и шаг: он спрашивает, только пока помощник жив и срок его не вышел.
    fn keeps_waiting(&self) -> bool {
        self.0.step();
        !self.0.should_stop()
    }
}

/// Помощник, о котором знает ряд.
struct Tended<Look> {
    input: Option<ChildStdin>,
    output: Option<ChildStdout>,
    is_over: Look,
}

impl<Look: FnMut() -> io::Result<bool>> Running for Tended<Look> {
    fn take_input(&mut self) -> Option<ChildStdin> {
        self.input.take()
    }

    fn take_output(&mut self) -> Option<ChildStdout> {
        self.output.take()
    }

    fn is_over(&mut self) -> io::Result<bool> {
        (self.is_over)()
    }
}
