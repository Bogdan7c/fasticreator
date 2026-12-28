//! Когда пора заканчивать: система попросила сигналом, а у службы ещё и собеседник закрыл stdin. Перестали быть слышны сами
//! сигналы — тоже пора: программа, которую нельзя попросить, однажды была бы убита вместе с несохранённой работой.
use async_signal::{Signal, Signals};
use futures_util::{Stream, StreamExt as _};
use std::{
    cell::Cell,
    io,
    sync::mpsc::{Receiver, Sender, channel},
};

/// Почему заканчивают.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    Asked,
    /// Тот, кто запустил, закрыл свой конец разговора.
    LeftAlone,
    /// Просьбы системы больше не слышны, и вот почему.
    Deaf(String),
}

pub struct Stop {
    asks: Sender<Ending>,
    asked: Receiver<Ending>,
    is_asked_again: Cell<bool>,
}

impl Stop {
    /// Слушает сигналы с этого мига. Прежнее действие сигнала, мгновенная смерть, больше не наступит.
    pub fn on_signals() -> io::Result<Self> {
        let signals = [
            #[cfg(unix)]
            Signal::Term,
            // Закрыли терминал, из которого запускали.
            #[cfg(unix)]
            Signal::Hup,
            Signal::Int,
        ];
        let ignored = ignored_at_start();
        let heard = signals
            .into_iter()
            .filter(|signal| ignored & bit(*signal) == 0);
        Self::on(Signals::new(heard)?)
    }

    pub fn on(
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
        Ok(Self {
            asks,
            asked,
            is_asked_again: Cell::new(false),
        })
    }

    /// Просит закончить того, кто сам этого решить не может.
    pub fn another(&self) -> Sender<Ending> {
        self.asks.clone()
    }

    /// Ждёт просьбы, сколько придётся.
    pub fn wait(&self) -> Ending {
        // Отправитель есть у нас самих, поэтому канал не закроется.
        let asked = self.asked.recv();
        asked.unwrap_or_else(|error| Ending::Deaf(error.to_string()))
    }

    /// Заканчивать уже начали, а просят ещё раз: дальше ничего не ждут.
    pub fn is_asked_again(&self) -> bool {
        if self.asked.try_recv().is_ok() {
            self.is_asked_again.set(true);
        }
        self.is_asked_again.get()
    }
}

/// Номер сигнала битом, как их перечисляет система.
const fn bit(signal: Signal) -> u64 {
    1 << (signal as i32 - 1)
}

/// Каких сигналов запустивший велел не слушать: так поступают `nohup` и оболочка с фоновыми делами. Стали бы слушать — закрытый
/// терминал заканчивал бы программу, которую от него нарочно отвязали.
#[cfg(target_os = "linux")]
fn ignored_at_start() -> u64 {
    // Не прочиталось — слушают всё: несохранённая работа дороже.
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mask = status
        .lines()
        .find_map(|line| line.strip_prefix("SigIgn:"))
        .and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok());
    mask.unwrap_or_default()
}

/// Здесь этого не узнать.
#[cfg(not(target_os = "linux"))]
const fn ignored_at_start() -> u64 {
    0
}
