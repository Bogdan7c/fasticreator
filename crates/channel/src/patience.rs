//! Сколько ждать собеседника. Сокету срок говорят перед каждым чтением: на приветствие он один на всё, а в разговоре — на каждый
//! кусок.
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{Shutdown, TcpStream},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Patience {
    /// Всё, что надо, обязано прийти к этому мигу, на сколько бы кусков оно ни разбилось.
    Until(Instant),
    /// Столько ждут каждого куска.
    Each(Duration),
    Forever,
}

/// Откуда приходят байты.
pub(crate) trait Source: Read + Send {
    /// Канал без сроков вправе этого не уметь: stdin ждут, сколько он молчит.
    fn wait(&mut self, patience: Patience);

    /// См. [`Incoming::wait_until_gone`](crate::pipe::Incoming::wait_until_gone).
    fn wait_until_gone(&mut self) -> bool {
        false
    }

    /// См. [`Incoming::is_gone`](crate::pipe::Incoming::is_gone).
    fn is_gone(&mut self) -> bool {
        false
    }
}

/// Сколько ждать, пока собеседник закроет связь совсем.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Watch {
    UntilGone,
    /// Только посмотреть.
    Now,
}

/// Сокет: и локальный, и сетевой.
pub(crate) trait Socket: Read + Write + Send + Sync + Sized + 'static {
    /// Второй конец того же сокета: один поток читает, другой пишет.
    fn twin(&self) -> io::Result<Self>;
    fn set_reading_limit(&self, limit: Option<Duration>) -> io::Result<()>;
    fn set_writing_limit(&self, limit: Option<Duration>) -> io::Result<()>;
    fn shut(&self, how: Shutdown) -> io::Result<()>;
    /// Закрыта ли связь в обе стороны: собеседник ничего больше не прочитает. `false` — нет или система этого не говорит.
    fn is_hung_up(&self, watch: Watch) -> bool;
}

/// О конце собеседника Unix говорит сразу, даже если присланное им ещё не прочитано.
#[cfg(all(unix, not(target_vendor = "apple")))]
fn is_hung_up(socket: &impl std::os::fd::AsFd, watch: Watch) -> bool {
    use rustix::event::{PollFlags, Timespec};
    let at_most = match watch {
        Watch::UntilGone => None,
        Watch::Now => Some(Timespec::default()),
    };
    // Чтения и записи не ждут: их об этом и не спрашивают, а о конце система скажет сама.
    has_ended(socket, PollFlags::empty(), at_most.as_ref())
}

/// Системы Apple молчат о конце, если их ни о чём не спросили. Спрошенные о чтении, концом называют и закрытую половину, а такой
/// собеседник ещё ждёт ответа. Остаётся запись: конец у неё — только настоящий. Но место для записи есть почти всегда, и такой
/// вопрос вернулся бы сразу, поэтому на сокет поглядывают.
#[cfg(target_vendor = "apple")]
fn is_hung_up(socket: &impl std::os::fd::AsFd, watch: Watch) -> bool {
    use rustix::event::{PollFlags, Timespec};
    /// Не настройка: ушедшего замечают быстрее, чем за кадр, а двадцать взглядов в секунду ничего не стоят.
    const LOOKS_EVERY: Duration = Duration::from_millis(50);
    loop {
        if has_ended(socket, PollFlags::OUT, Some(&Timespec::default())) {
            return true;
        }
        match watch {
            Watch::UntilGone => std::thread::sleep(LOOKS_EVERY),
            Watch::Now => return false,
        }
    }
}

/// Сказала ли система за это время, что связи больше нет. `None` — ждать, пока не скажет.
#[cfg(unix)]
fn has_ended(
    socket: &impl std::os::fd::AsFd,
    asked: rustix::event::PollFlags,
    at_most: Option<&rustix::event::Timespec>,
) -> bool {
    use rustix::{
        event::{PollFd, PollFlags, poll},
        io::Errno,
    };
    let mut line = [PollFd::new(socket, asked)];
    loop {
        match poll(&mut line, at_most) {
            Err(Errno::INTR) => {}
            Err(_) => return false,
            Ok(_) => return line[0].revents().contains(PollFlags::HUP),
        }
    }
}

#[cfg(not(unix))]
fn is_hung_up<S>(_: &S, _: Watch) -> bool {
    false
}

/// Собеседник, закрывший связь, сроку не помеха. Системы Apple на закрытом с той стороны сокете срок назначить отказываются
/// (`EINVAL`), а присланное до закрытия в нём ещё лежит: его читают без срока, потому что ждать там уже нечего.
fn unless_gone(set: io::Result<()>, limit: Option<Duration>) -> io::Result<()> {
    if cfg!(target_vendor = "apple") && is_refused_to_the_gone(&set, limit) {
        return Ok(());
    }
    set
}

/// Нулевой срок стандартная библиотека отвергает тем же словом, но это ошибка спросившего.
fn is_refused_to_the_gone(set: &io::Result<()>, limit: Option<Duration>) -> bool {
    let is_invalid = |error: &io::Error| error.kind() == ErrorKind::InvalidInput;
    set.as_ref().is_err_and(is_invalid) && limit != Some(Duration::ZERO)
}

macro_rules! sockets {
    ($($(#[$when:meta])* $name:ty),+ $(,)?) => {$(
        $(#[$when])*
        impl Socket for $name {
            fn twin(&self) -> io::Result<Self> {
                self.try_clone()
            }

            fn set_reading_limit(&self, limit: Option<Duration>) -> io::Result<()> {
                unless_gone(self.set_read_timeout(limit), limit)
            }

            fn set_writing_limit(&self, limit: Option<Duration>) -> io::Result<()> {
                unless_gone(self.set_write_timeout(limit), limit)
            }

            fn shut(&self, how: Shutdown) -> io::Result<()> {
                self.shutdown(how)
            }

            fn is_hung_up(&self, watch: Watch) -> bool {
                is_hung_up(self, watch)
            }
        }
    )+};
}

sockets! {
    TcpStream,
    #[cfg(unix)]
    std::os::unix::net::UnixStream,
}

/// Читает сокет не дольше, чем велено. Вышедший срок — всегда [`ErrorKind::TimedOut`], как бы его ни называла система.
#[derive(Debug)]
pub(crate) struct Patient<S> {
    socket: S,
    patience: Patience,
    /// Срок, о котором система уже знает: повторять его незачем.
    told: Option<Duration>,
}

impl<S: Socket> Patient<S> {
    /// У нового сокета срока нет.
    pub fn new(socket: S) -> Self {
        Self {
            socket,
            patience: Patience::Forever,
            told: None,
        }
    }

    fn limit(&self) -> io::Result<Option<Duration>> {
        match self.patience {
            Patience::Until(end) => {
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(ErrorKind::TimedOut.into());
                }
                Ok(Some(left))
            }
            Patience::Each(limit) => Ok(Some(limit)),
            Patience::Forever => Ok(None),
        }
    }
}

impl<S: Socket> Source for Patient<S> {
    fn wait(&mut self, patience: Patience) {
        self.patience = patience;
    }

    fn wait_until_gone(&mut self) -> bool {
        self.socket.is_hung_up(Watch::UntilGone)
    }

    fn is_gone(&mut self) -> bool {
        self.socket.is_hung_up(Watch::Now)
    }
}

impl<S: Socket> Read for Patient<S> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let limit = self.limit()?;
        if limit != self.told {
            self.socket.set_reading_limit(limit)?;
            self.told = limit;
        }
        self.socket.read(to).map_err(in_one_word)
    }
}

/// Unix называет вышедший срок `WouldBlock`, Windows — `TimedOut`.
pub(crate) fn in_one_word(error: io::Error) -> io::Error {
    match error.kind() {
        ErrorKind::WouldBlock => ErrorKind::TimedOut.into(),
        _ => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ назначить срок прощают только ушедшему собеседнику: нулевой срок и прочие беды остаются ошибками.
    #[test]
    fn only_a_refusal_to_the_gone_is_forgiven() {
        let refused = |kind: ErrorKind| Err(io::Error::from(kind));
        let limit = Some(Duration::from_secs(1));
        for forgiven in [limit, None] {
            assert!(is_refused_to_the_gone(
                &refused(ErrorKind::InvalidInput),
                forgiven
            ));
        }
        assert!(!is_refused_to_the_gone(&Ok(()), limit));
        assert!(!is_refused_to_the_gone(
            &refused(ErrorKind::NotConnected),
            limit
        ));
        let zero = Some(Duration::ZERO);
        assert!(!is_refused_to_the_gone(
            &refused(ErrorKind::InvalidInput),
            zero
        ));
    }
}
