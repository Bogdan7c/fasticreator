//! Когда службе пора заканчивать. Причин две: система попросила сигналом или собеседник закрыл stdin.
use async_signal::{Signal, Signals};
use futures_util::StreamExt as _;
use std::{
    io,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::Duration,
};

pub(super) struct Stop {
    asks: Sender<()>,
    asked: Receiver<()>,
}

impl Stop {
    /// Слушает сигналы с этого мига. Прежнее действие сигнала, мгновенная смерть, больше не наступит.
    pub fn on_signals() -> io::Result<Self> {
        let mut signals = Signals::new([
            #[cfg(unix)]
            Signal::Term,
            // Закрыли терминал, из которого запускали.
            #[cfg(unix)]
            Signal::Hup,
            Signal::Int,
        ])?;
        let (asks, asked) = channel();
        let asks_by_signal = asks.clone();
        let listening = move || {
            while let Some(signal) = pollster::block_on(signals.next()) {
                match signal {
                    // Служба уже заканчивает, и слушать больше незачем.
                    Ok(_) if asks_by_signal.send(()).is_err() => return,
                    Ok(_) => {}
                    Err(error) => {
                        eprintln!("The signals of the system are not heard any more: {error}");
                        return;
                    }
                }
            }
        };
        std::thread::Builder::new()
            .name("signals".to_owned())
            .spawn(listening)?;
        Ok(Self { asks, asked })
    }

    /// Просит закончить того, кто сам этого решить не может.
    pub fn another(&self) -> Sender<()> {
        self.asks.clone()
    }

    /// Ждёт просьбы не дольше `at_most`. Отвечает, пора ли.
    pub fn is_asked_within(&self, at_most: Duration) -> bool {
        // Отправитель есть у нас самих, поэтому канал не закроется.
        self.asked.recv_timeout(at_most) != Err(RecvTimeoutError::Timeout)
    }
}
