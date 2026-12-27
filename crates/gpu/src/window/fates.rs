//! Судьба кадров монтажа после очереди показа. Окно узнаёт её позже самого показа, поэтому о каждом принятом кадре
//! помнит, пока система показа не ответит.
use super::{FrameFate, PresentTicket, WindowOutput};
use crate::journal;
use trace::FrameTrace;

/// Кадр монтажа, который принят очередью показа, а судьба его ещё не известна.
pub(super) struct Followed {
    pub(super) ticket: PresentTicket,
    pub(super) frame: FrameTrace,
}

/// За столькими кадрами следят одновременно: больше в очереди показа не бывает. Кто не уместился, о том известно
/// только, что его приняли.
pub(super) const MOST_FOLLOWED: usize = 8;

impl WindowOutput {
    /// Запоминает принятый кадр, чтобы позже записать, что с ним стало.
    pub(super) fn follow(&mut self, followed: Followed) {
        if !trace::is_recorded(&journal::PRESENT_PASSED) {
            return;
        }
        if self.followed.len() == MOST_FOLLOWED
            && let Some(oldest) = self.followed.pop_front()
        {
            journal::present_ended(oldest.frame, FrameFate::Unknown);
        }
        self.followed.push_back(followed);
    }

    /// Пишет в журнал судьбу тех кадров, о которых система показа уже ответила. Не ждёт.
    pub(super) fn settle_fates(&mut self) {
        while let Some(oldest) = self.followed.front() {
            // Об отказе самой видеокарты скажет следующий вызов вывода, а кадр остаётся с неизвестной судьбой.
            let fate = self.fate(oldest.ticket).unwrap_or(FrameFate::Unknown);
            if fate == FrameFate::Queued {
                return;
            }
            journal::present_ended(oldest.frame, fate);
            self.followed.pop_front();
        }
    }
}
