//! Ответ из чужого потока тому, кто спит.
use media_engine::playback::Wake;
use std::sync::mpsc::Sender;

/// Отвечает и будит того, кто ждёт: сам он по часам не смотрит.
///
/// Кончились ответы — будит ещё раз, чем бы дело ни кончилось, хоть паникой. Закрытый канал — тоже ответ, а узнать о нём во сне нельзя.
pub struct Answering<T> {
    /// `None` — отвечать больше некому.
    reply: Option<Sender<T>>,
    wake: Wake,
}

impl<T> Answering<T> {
    pub const fn new(reply: Sender<T>, wake: Wake) -> Self {
        Self {
            reply: Some(reply),
            wake,
        }
    }

    /// Ждать могли и перестать. Тогда ответ пропадает здесь же, со всем, что он держал.
    pub fn answer(&self, answer: T) {
        let Some(reply) = &self.reply else {
            return;
        };
        if reply.send(answer).is_ok() {
            (self.wake)();
        }
    }
}

impl<T> Drop for Answering<T> {
    fn drop(&mut self) {
        // Сперва закрыть канал: разбуженный раньше увидел бы, что ответ ещё возможен, и заснул бы снова — уже навсегда.
        self.reply = None;
        (self.wake)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            Arc, Mutex,
            mpsc::{TryRecvError, channel},
        },
        thread,
    };

    /// Что увидит разбуженный, когда его будят.
    fn seen_when_woken(
        work: impl FnOnce(Answering<u8>) + Send + 'static,
    ) -> Vec<Result<u8, TryRecvError>> {
        let (reply, answers) = channel();
        let (answers, seen) = (Mutex::new(answers), Arc::new(Mutex::new(Vec::new())));
        let wake = {
            let seen = Arc::clone(&seen);
            Arc::new(move || {
                let now = answers.lock().unwrap().try_recv();
                seen.lock().unwrap().push(now);
            })
        };
        let answering = Answering::new(reply, wake);
        // Паника — один из концов, о которых и спрашивают.
        let _fell = thread::spawn(move || work(answering)).join();
        seen.lock().unwrap().clone()
    }

    #[test]
    fn the_one_who_waits_is_woken_by_every_answer_and_by_the_end() {
        let gone = Err(TryRecvError::Disconnected);
        let told = seen_when_woken(|own| {
            own.answer(1);
            own.answer(2);
        });
        assert_eq!(told, [Ok(1), Ok(2), gone]);
        assert_eq!(seen_when_woken(drop), [gone]);
        let fell = seen_when_woken(|_own| std::panic::resume_unwind(Box::new("поток упал")));
        assert_eq!(fell, [gone]);
    }
}
