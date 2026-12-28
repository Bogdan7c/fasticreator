//! Служба, которую клиент запускает сам и с которой говорит через её stdin и stdout.
use super::{Dial, Hangup, Line, over_bytes};
use std::{
    io,
    process::{Command, Stdio},
    thread,
};

/// Запускает программу на каждую связь. Службе, чей разговор оборвался, больше не с кем говорить: она сохраняет проект и
/// выходит, а следующая откроет его заново.
pub struct Launch(Box<dyn Fn() -> Command + Send + Sync>);

impl Launch {
    /// `command` — что запускать: `fasticreator --serve film.fcreator --stdin`.
    pub fn new(command: impl Fn() -> Command + Send + Sync + 'static) -> Self {
        Self(Box::new(command))
    }
}

impl Dial for Launch {
    fn dial(&self) -> io::Result<Line> {
        let mut command = (self.0)();
        let mut program = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (Some(to), Some(from)) = (program.stdin.take(), program.stdout.take()) else {
            return Err(io::Error::other(
                "the program was started without its streams",
            ));
        };
        // Закончившуюся программу должен кто-то дождаться, иначе она останется в списке процессов.
        thread::Builder::new()
            .name("editor-service".to_owned())
            .spawn(move || program.wait())?;
        Ok(over_bytes(from, to, ClosedStdin))
    }
}

/// Служба кончает сама, когда закрывается её stdin: он закроется вместе с пишущей половиной.
struct ClosedStdin;

impl Hangup for ClosedStdin {
    fn hang_up(&self) {}
}
