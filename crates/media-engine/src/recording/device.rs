//! Что с устройством микрофона. Знает об этом одно место, и меняют его два потока: микрофона, который устройство включает, и записи, который его ждёт.
//!
//! Открытие бывает и зависает внутри системы, и прервать его некому. Поэтому ждут до срока, а «открыто» и «не дождались» — один неделимый выбор: не дождались — опоздавшее устройство уже не
//! заиграет, открыли — ждать перестают и ни при каком сроке не говорят, что оно закрыто.
use std::sync::atomic::{AtomicU8, Ordering};

const SHUT: u8 = 0;
/// Его просят, а ответа ещё нет.
const OPENING: u8 = 1;
const OPEN: u8 = 2;
/// Срок вышел, а устройство так и не ответило.
const GIVEN_UP: u8 = 3;
/// Слушать его перестали, а оно ещё не отпустило.
const LEAVING: u8 = 4;

/// Порядок у всех один, SeqCst: просящий остановить и включающий смотрят на признаки друг друга, и хотя бы один другого увидит.
#[derive(Debug, Default)]
pub(super) struct Device(AtomicU8);

impl Device {
    /// Сейчас попросят систему. С этого мига микрофон считают открытым: о зависшем на полпути сказать «закрыт» нельзя.
    pub(super) fn is_asked(&self) {
        self.0.store(OPENING, Ordering::SeqCst);
    }

    /// Последний шаг перед тем, как устройство начнёт слушать. `false` — его уже не ждут, и слушать нельзя.
    pub(super) fn lets_in(&self) -> bool {
        let opened = self
            .0
            .compare_exchange(OPENING, OPEN, Ordering::SeqCst, Ordering::SeqCst);
        matches!(opened, Ok(_) | Err(OPEN))
    }

    /// Ждать больше не будут. `false` — поздно: оно уже открыто.
    pub(super) fn is_given_up(&self) -> bool {
        let given_up =
            self.0
                .compare_exchange(OPENING, GIVEN_UP, Ordering::SeqCst, Ordering::SeqCst);
        given_up.is_ok()
    }

    pub(super) fn is_shut(&self) {
        self.0.store(SHUT, Ordering::SeqCst);
    }

    /// Сказанное до конца записи забрали, осталось закрыть само устройство. Это оно делает, когда может.
    pub(super) fn is_heard_out(&self) {
        self.0.store(LEAVING, Ordering::SeqCst);
    }

    /// Может ли в нём ещё лежать сказанное, о котором запись не знает.
    pub(super) fn is_listening(&self) -> bool {
        self.0.load(Ordering::SeqCst) == OPEN
    }

    /// Горит ли знак: слушают или вот-вот начнут.
    pub(super) fn is_lit(&self) -> bool {
        matches!(self.0.load(Ordering::SeqCst), OPENING | OPEN | LEAVING)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_comes_first_decides() {
        let late = Device::default();
        assert!(!late.is_lit() && !late.lets_in(), "его не просили");
        late.is_asked();
        assert!(late.is_lit() && !late.is_listening());
        assert!(late.is_given_up());
        assert!(!late.is_lit() && !late.lets_in(), "опоздало");

        let quick = Device::default();
        quick.is_asked();
        assert!(quick.lets_in() && quick.lets_in());
        assert!(!quick.is_given_up() && quick.is_lit(), "уже слушает");
        assert!(quick.is_listening());
        quick.is_heard_out();
        assert!(quick.is_lit() && !quick.is_listening(), "ещё не отпустило");
        quick.is_shut();
        assert!(!quick.is_lit());
    }
}
