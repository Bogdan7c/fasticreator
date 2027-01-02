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

    /// Стоит ли за нынешним делом ещё одно. Спрашивает сам писарь, и ждать ему нечего.
    pub(super) fn has_others(&self) -> bool {
        self.deeds.load(SeqCst) > 1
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
        const MEETINGS: usize = 20_000;
        let deeds: Vec<_> = (0..MEETINGS).map(|_| Unfinished::default()).collect();
        deeds.iter().for_each(Unfinished::begins);
        // К каждому делу оба подходят вместе: иначе один успел бы раньше, и столкновения не было бы.
        let arrived = [AtomicUsize::new(0), AtomicUsize::new(0)];
        let meet = |own: usize, at: usize| {
            arrived[own].store(at + 1, SeqCst);
            let mut spins = 0_u32;
            while arrived[1 - own].load(SeqCst) <= at {
                spins += 1;
                // Ждут вплотную, чтобы сойтись точнее, но на занятой машине второму нужен и этот процессор.
                match spins % 1024 {
                    0 => std::thread::yield_now(),
                    _ => std::hint::spin_loop(),
                }
            }
        };
        let (waits, told) = std::thread::scope(|scope| {
            let scribe = scope.spawn(|| {
                let ends = deeds.iter().enumerate();
                let ends = ends.map(|(at, own)| {
                    meet(0, at);
                    own.ends()
                });
                ends.collect::<Vec<_>>()
            });
            let asks = deeds.iter().enumerate();
            let asks = asks.map(|(at, own)| {
                meet(1, at);
                own.is_busy()
            });
            (asks.collect::<Vec<_>>(), scribe.join().unwrap())
        });
        let mut both = waits.iter().zip(&told);
        assert!(
            both.all(|(waits, told)| !waits || *told),
            "ждут, а сказать некому"
        );
    }
}
