//! Когда службе пора заканчивать: система попросила сигналом или собеседник закрыл stdin. Перестали быть слышны сами сигналы —
//! тоже пора: служба, которую нельзя попросить, однажды была бы убита вместе с несохранённой работой.
use async_signal::{Signal, Signals};
use futures_util::{Stream, StreamExt as _};
use std::{
    io,
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};

/// Почему заканчивают.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ending {
    Asked,
    /// Тот, кто запустил, закрыл свой конец разговора.
    LeftAlone,
    /// Просьбы системы больше не слышны, и вот почему.
    Deaf(String),
}

pub(super) struct Stop {
    asks: Sender<Ending>,
    asked: Receiver<Ending>,
}

impl Stop {
    /// Слушает сигналы с этого мига. Прежнее действие сигнала, мгновенная смерть, больше не наступит.
    pub fn on_signals() -> io::Result<Self> {
        Self::on(Signals::new([
            #[cfg(unix)]
            Signal::Term,
            // Закрыли терминал, из которого запускали.
            #[cfg(unix)]
            Signal::Hup,
            Signal::Int,
        ])?)
    }

    pub(super) fn on(
        mut signals: impl Stream<Item = io::Result<Signal>> + Unpin + Send + 'static,
    ) -> io::Result<Self> {
        let (asks, asked) = channel();
        let asks_by_signal = asks.clone();
        let listening = move || {
            loop {
                let ending = match pollster::block_on(signals.next()) {
                    Some(Ok(_)) => Ending::Asked,
                    Some(Err(error)) => Ending::Deaf(error.to_string()),
                    None => Ending::Deaf("the system stopped sending them".to_owned()),
                };
                let is_deaf = matches!(ending, Ending::Deaf(_));
                // Некому слушать — служба уже закончила.
                if asks_by_signal.send(ending).is_err() || is_deaf {
                    return;
                }
            }
        };
        std::thread::Builder::new()
            .name("signals".to_owned())
            .spawn(listening)?;
        Ok(Self { asks, asked })
    }

    /// Просит закончить того, кто сам этого решить не может.
    pub fn another(&self) -> Sender<Ending> {
        self.asks.clone()
    }

    /// Ждёт просьбы не дольше `at_most`.
    pub fn within(&self, at_most: Duration) -> Option<Ending> {
        // Отправитель есть у нас самих, поэтому ошибка здесь одна: срок вышел.
        self.asked.recv_timeout(at_most).ok()
    }
}
