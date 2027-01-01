//! Одна дверь к месту клипа.
//!
//! Место считают по дереву чужих клипов ([`ClipSights`](super::ClipSights)): каждая связь ведёт в нём строго вглубь. Без конца спрашивать можно
//! единственным способом: клип меряет себя, чтобы встать в ряд, а мерка спрашивает, где он стоит. Всякий такой вопрос проходит через
//! `Clip::line_shift`, а тот отвечает только здесь.
use super::{Clip, Project};
use crate::model::ids::ClipId;
use std::cell::RefCell;

thread_local! {
    /// Клипы, чьё место этот поток считает прямо сейчас: снаружи внутрь.
    static WAITING: RefCell<Vec<ClipId>> = const { RefCell::new(Vec::new()) };
}

/// Отвечает на вопрос, где стоит `clip`. `None` — этот ответ сам ждёт того же места: пусть клип стоит, как его нарисовали.
pub(super) fn ask_once<T>(clip: ClipId, answer: impl FnOnce() -> T) -> Option<T> {
    /// Выходит из двери, даже если расчёт сорвался: иначе клип до конца программы стоял бы, как нарисован.
    struct Leaving;
    impl Drop for Leaving {
        fn drop(&mut self) {
            WAITING.with_borrow_mut(|waiting| waiting.pop());
        }
    }
    if WAITING.with_borrow(|waiting| waiting.contains(&clip)) {
        #[cfg(test)]
        watch::note(clip);
        return None;
    }
    WAITING.with_borrow_mut(|waiting| waiting.push(clip));
    let _leaving = Leaving;
    Some(answer())
}

impl Project {
    /// Снимает связи, которых в открытом файле быть не может: с пропавшими клипами и по кругу. Отдаёт тех, кто держался по кругу: все, за кого они
    /// держались, на месте, и человек должен узнать, почему связи больше нет.
    pub(super) fn untie_what_cannot_hold(&mut self) -> Vec<ClipId> {
        let written = self.clone();
        self.drop_lost_follows();
        self.drop_lost_parents_everywhere();
        // Чинить нечего почти всегда, и тогда документ остался той же памятью.
        if self.is_same(&written) {
            return Vec::new();
        }
        let mut untied = Vec::new();
        for (sequence, montage) in written.sequences() {
            for clip in montage.clips().filter(|clip| clip.leans_on_others()) {
                let kept = self.clip_in(sequence, clip.id());
                let is_untied = kept.is_some_and(|kept| has_let_go(clip, kept));
                let mut held = clip.holds_on_to().into_iter();
                if is_untied && held.all(|held| written.clip_in(sequence, held).is_some()) {
                    untied.push(clip.id());
                }
            }
        }
        untied
    }
}

/// Держался ли клип `was` за кого-то, за кого `now` уже не держится.
pub(super) fn has_let_go(was: &Clip, now: &Clip) -> bool {
    now.leans_on_others() != was.leans_on_others()
        || now.belonging != was.belonging
        || now.beside != was.beside
        || now.matte != was.matte
}

/// Сколько раз дверь удержала программу от бесконечного вопроса.
#[cfg(test)]
pub(crate) mod watch {
    use super::*;

    thread_local! {
        static STOPPED: RefCell<Vec<ClipId>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn note(clip: ClipId) {
        STOPPED.with_borrow_mut(|stopped| stopped.push(clip));
    }

    /// Клипы, которых дверь остановила с прошлого вопроса.
    pub(crate) fn taken() -> Vec<ClipId> {
        STOPPED.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Второй вопрос о том же клипе остаётся без ответа, о другом — получает его. Ответили — и спрашивать можно снова.
    #[test]
    fn a_clip_that_waits_for_itself_gets_no_answer() {
        let (one, other) = (ClipId::from_value(1), ClipId::from_value(2));
        watch::taken();
        let asked = ask_once(one, || {
            let again = ask_once(other, || ask_once(one, || 7));
            (again, ask_once(other, || 5))
        });
        assert_eq!(asked, Some((Some(None), Some(5))));
        assert_eq!(watch::taken(), [one]);
        assert_eq!(ask_once(one, || 3), Some(3));
    }

    /// Расчёт сорвался на полпути: за дверью никто не остался.
    #[test]
    fn a_broken_answer_leaves_the_door_open() {
        let clip = ClipId::from_value(1);
        let broken = std::panic::catch_unwind(|| ask_once(clip, || panic!("расчёт сорвался")));
        assert!(broken.is_err());
        assert_eq!(ask_once(clip, || 3), Some(3));
    }
}
