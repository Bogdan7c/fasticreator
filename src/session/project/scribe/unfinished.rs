//! Занят ли писарь и кому сказать, когда он освободится.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

/// Дела, которые писарь взял и о которых ещё не рассказал, чем они кончились.
#[derive(Default)]
pub(super) struct Unfinished {
    deeds: AtomicUsize,
    /// Его застали занятым, и теперь ждут.
    is_awaited: AtomicBool,
}

impl Unfinished {
    pub(super) fn begins(&self) {
        self.deeds.fetch_add(1, SeqCst);
    }

    /// Застали занятым — конца дела ждут, и о нём скажут. Не спрашивал никто — говорить незачем: срок автосохранения проходит и у окна, в котором ничего не меняли, а
    /// будить его ради этого нельзя.
    pub(super) fn is_busy(&self) -> bool {
        if self.deeds.load(SeqCst) == 0 {
            return false;
        }
        // Сперва отметка, потом второй взгляд. Освободился писарь между ними — либо он увидит отметку, либо его увидят свободным, и никто не останется ждать впустую.
        self.is_awaited.store(true, SeqCst);
        self.deeds.load(SeqCst) > 0
    }

    /// Об одном деле рассказано всё. Ответ — ждал ли этого кто-нибудь.
    #[must_use = "тот, кто ждёт, сам не проснётся"]
    pub(super) fn ends(&self) -> bool {
        self.deeds.fetch_sub(1, SeqCst);
        self.is_awaited.swap(false, SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_one_who_saw_it_busy_is_told_that_it_is_free() {
        let own = Unfinished::default();
        own.begins();
        assert!(!own.ends(), "никто не спрашивал");

        own.begins();
        own.begins();
        assert!(own.is_busy());
        assert!(own.ends());
        assert!(own.is_busy(), "осталось ещё одно дело");
        assert!(own.ends());
        assert!(!own.is_busy());

        own.begins();
        assert!(!own.ends(), "прежний вопрос уже не в счёт");
    }

    /// Вопрос и конец дела сталкиваются как угодно. Услышал «занят» — о конце скажут.
    #[test]
    fn a_question_that_meets_the_end_is_never_left_without_an_answer() {
        for _ in 0..2000 {
            let own = Unfinished::default();
            own.begins();
            std::thread::scope(|scope| {
                let is_told = scope.spawn(|| own.ends());
                let is_waiting = own.is_busy();
                let is_told = is_told.join().unwrap();
                assert!(!is_waiting || is_told, "ждут, а сказать некому");
            });
        }
    }
}
