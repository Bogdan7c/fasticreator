//! Что с устройством микрофона. Знает об этом одно место, и меняют его два потока: устройства, который ходит в систему, и микрофона, который забирает звук и никого не ждёт.
//!
//! Система вправе не ответить: ни на просьбу открыть, ни на просьбу слушать, ни на просьбу закрыть. Прервать её некому. Поэтому ждут до срока, а «открыто» и «не дождались» — один неделимый
//! выбор: не дождались — опоздавшее устройство уже не заиграет. Слушает ли оно при этом, не знает никто, и говорят о нём так и есть: не отвечает ([`MicrophoneSign::DoesNotAnswer`]). Знак гаснет
//! только тогда, когда устройство отпустили на самом деле.
use std::sync::atomic::{AtomicU8, Ordering};

const SHUT: u8 = 0;
/// Его просят, а ответа ещё нет.
const OPENING: u8 = 1;
const OPEN: u8 = 2;
/// Слушать его перестали, а система ещё не отпустила.
const LEAVING: u8 = 3;
/// Срок вышел, а система так и не ответила.
const SILENT: u8 = 4;

/// Что известно об устройстве тому, кто смотрит со стороны. Порядок — чем дальше, тем важнее сказать: [`Self::of_all`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum MicrophoneSign {
    /// Закрыто.
    #[default]
    Off,
    /// Система не ответила за отведённый срок. Слушает ли устройство, неизвестно, и закрытым его не называют.
    DoesNotAnswer,
    /// Слушает, вот-вот начнёт или ещё закрывается.
    On,
}

impl MicrophoneSign {
    /// Горит ли знак. Неизвестно — горит.
    pub fn is_lit(self) -> bool {
        self != Self::Off
    }

    /// Один знак на все записи: прежнее устройство система могла так и не отпустить, а рядом уже идёт новая. О том, которое слушает наверняка, сказать важнее.
    pub fn of_all(signs: impl IntoIterator<Item = Self>) -> Self {
        signs.into_iter().max().unwrap_or_default()
    }
}

/// Порядок у всех один, SeqCst: просящий остановить и включающий смотрят на признаки друг друга, и хотя бы один другого увидит.
#[derive(Debug, Default)]
pub(super) struct Device(AtomicU8);

impl Device {
    /// Сейчас попросят систему. С этого мига микрофон считают открытым: о зависшем на полпути сказать «закрыт» нельзя.
    pub(super) fn is_asked(&self) {
        self.0.store(OPENING, Ordering::SeqCst);
    }

    /// Последний шаг перед тем, как устройство начнёт слушать, или первый его звук. `false` — его уже не ждут, и слушать нельзя.
    pub(super) fn lets_in(&self) -> bool {
        let opened = self.changes(OPENING, OPEN);
        opened || self.is(OPEN)
    }

    /// Ждать открытия больше не будут. `false` — поздно: оно уже открыто.
    pub(super) fn is_given_up(&self) -> bool {
        self.changes(OPENING, SILENT)
    }

    /// Сказанное до конца записи забрали, осталось закрыть само устройство. Это система делает, когда может.
    pub(super) fn is_heard_out(&self) {
        // О том, кто уже не ответил, знать больше не стали.
        let _ = self.changes(OPEN, LEAVING) || self.changes(OPENING, LEAVING);
    }

    /// Закрыть его велели, а система не отвечает дольше срока.
    pub(super) fn is_stuck(&self) {
        self.0.store(SILENT, Ordering::SeqCst);
    }

    pub(super) fn is_shut(&self) {
        self.0.store(SHUT, Ordering::SeqCst);
    }

    /// Пустили ли его слушать: своим звуком или последним словом перед запуском.
    pub(super) fn is_open(&self) -> bool {
        self.is(OPEN)
    }

    /// Может ли от него ещё прийти сказанное.
    pub(super) fn may_be_heard(&self) -> bool {
        self.is(OPENING) || self.is(OPEN)
    }

    pub(super) fn sign(&self) -> MicrophoneSign {
        match self.0.load(Ordering::SeqCst) {
            SHUT => MicrophoneSign::Off,
            SILENT => MicrophoneSign::DoesNotAnswer,
            _ => MicrophoneSign::On,
        }
    }

    fn is(&self, state: u8) -> bool {
        self.0.load(Ordering::SeqCst) == state
    }

    fn changes(&self, from: u8, to: u8) -> bool {
        let changed = self
            .0
            .compare_exchange(from, to, Ordering::SeqCst, Ordering::SeqCst);
        changed.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_comes_first_decides() {
        let late = Device::default();
        assert!(!late.sign().is_lit() && !late.lets_in(), "его не просили");
        late.is_asked();
        assert!(late.sign() == MicrophoneSign::On && late.may_be_heard());
        assert!(late.is_given_up());
        assert_eq!(
            late.sign(),
            MicrophoneSign::DoesNotAnswer,
            "неизвестное — не «закрыто»"
        );
        assert!(!late.lets_in() && !late.may_be_heard(), "опоздало");
        late.is_heard_out();
        assert_eq!(late.sign(), MicrophoneSign::DoesNotAnswer);

        let quick = Device::default();
        quick.is_asked();
        assert!(quick.lets_in() && quick.lets_in() && quick.is_open());
        assert!(!quick.is_given_up(), "уже слушает");
        quick.is_heard_out();
        assert!(
            quick.sign() == MicrophoneSign::On && !quick.may_be_heard(),
            "ещё не отпустило"
        );
        quick.is_stuck();
        assert_eq!(quick.sign(), MicrophoneSign::DoesNotAnswer);
        quick.is_shut();
        assert_eq!(quick.sign(), MicrophoneSign::Off);

        // Остановили раньше, чем оно открылось: начать слушать ему уже не дадут.
        let stopped = Device::default();
        stopped.is_asked();
        stopped.is_heard_out();
        assert!(!stopped.lets_in() && stopped.sign() == MicrophoneSign::On);
    }
}
