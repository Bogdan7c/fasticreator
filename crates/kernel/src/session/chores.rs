//! Общие дела, которые правка оставляет после себя: чужие жесты поверх новой версии, вес истории, лишнее прошлое.
use super::{
    Session,
    hands::{Hand, HandKind, crashed, lost},
    lock::shielded,
    state::Inside,
};
use crate::{events::Cause, time::Now};
use document::editor::{Author, Chore, ChoreSubject, Done};
use protocol::{Refusal, VariantId};
use std::sync::Arc;

/// Сделанное дело и то, о чём оно было.
struct Finished {
    /// В какой ветке его взяли.
    variant: VariantId,
    about: ChoreSubject,
    /// `None` — расчёт упал.
    done: Option<Done>,
}

impl Inside {
    /// Следующее дело. Ветки обходят по порядку: дел у спокойной нет, и до следующей очередь доходит сама.
    fn next_chore(&self) -> Option<(VariantId, Chore)> {
        let mut branches = self.branches.each();
        branches.find_map(|(variant, branch)| Some((variant, branch.editor.next_chore()?)))
    }

    fn accept_chore(&mut self, finished: Finished, now: Now) {
        let Finished {
            variant,
            about,
            done,
        } = finished;
        let Some(branch) = self.branches.get_mut(variant) else {
            // Ветку тем временем убрали.
            self.spent.leave(done);
            return;
        };
        match (done, about.gesture_of()) {
            (Some(done), author) => {
                branch.editor.accept(done);
                self.forget_with_history(variant);
                if let Some(author) = author {
                    self.end_if_lost(variant, author, now);
                }
            }
            // Упало дело прежнего проекта или уже снятого жеста: нынешний ни при чём.
            (None, _) if !branch.editor.still_has(about) => {}
            (None, Some(author)) => self.end_alone(variant, author, crashed(), now),
            // Считать собственное прошлое ядро обязано уметь: раз не вышло, верить его памяти нельзя.
            (None, None) => self.is_damaged = true,
        }
    }

    /// Чужая правка сняла жест. Чужому клиенту говорят об этом сразу, а свой код узнает, когда спросит.
    fn end_if_lost(&mut self, variant: VariantId, author: Author, now: Now) {
        let is_sent = |hand: &Hand| hand.kind == HandKind::Sent && hand.variant == variant;
        if !self.hands.get(&author).is_some_and(is_sent) {
            return;
        }
        let branch = self.branches.get(variant);
        let cause = branch.and_then(|branch| branch.editor.lost_gesture(author));
        if let Some(cause) = cause.cloned() {
            self.end_alone(variant, author, lost(cause), now);
        }
    }

    /// Хозяин в это время ни о чём не просил, поэтому об отказе рассказывают и событием.
    fn end_alone(&mut self, variant: VariantId, author: Author, refusal: Refusal, now: Now) {
        let refusal = Arc::new(refusal);
        let hand = self.hands.get(&author);
        let hand = hand.filter(|hand| hand.variant == variant);
        let client = hand.map(|hand| hand.client);
        let Some(client) = client else {
            // У ядра такого жеста нет, а документ о нём ещё помнит.
            if let Some(branch) = self.branches.get_mut(variant) {
                branch.editor.cancel_gesture_by(author);
            }
            return;
        };
        self.lose_hand(author, Arc::clone(&refusal), now);
        let cause = Cause::client(client);
        self.hub.publish_refusal(cause, &*refusal, now);
    }
}

/// Сколько дел за раз сделает тот, кто их разбирает.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Share {
    /// Свою долю: дальше его ждёт клиент.
    Own,
    /// Все: так работает сторож.
    All,
}

impl Session {
    /// Разбирает дела после своей правки. Кто-то уже этим занят — уходит: двоим там делать нечего.
    pub(super) fn tidy(&self) {
        self.tidy_up(Share::Own);
    }

    pub(super) fn tidy_all(&self) {
        self.tidy_up(Share::All);
    }

    fn tidy_up(&self, share: Share) {
        let most = self.within(|inside, _| {
            let is_free = !std::mem::replace(&mut inside.is_tidying, true);
            is_free.then_some(inside.limits.chores_at_once)
        });
        let Some(most) = most else {
            return;
        };
        let mut finished = None;
        let mut count = 0;
        loop {
            let is_over = share == Share::Own && count >= most;
            let chore = self.within(|inside, now| {
                if let Some(finished) = finished.take() {
                    inside.accept_chore(finished, now);
                }
                // Дело, на котором ядро упало, осталось бы первым навсегда.
                let is_sound = !inside.is_damaged;
                let chore = is_sound.then(|| inside.next_chore()).flatten();
                if chore.is_some() && is_over {
                    // Остальное доделает сторож.
                    inside.hub.ring_for_tick();
                }
                let chore = chore.filter(|_| !is_over);
                inside.is_tidying = chore.is_some();
                chore
            });
            let Some((variant, chore)) = chore else {
                return;
            };
            let about = chore.subject();
            // Пересчёт жеста зовёт расчёты служб, а они вправе упасть.
            let done = shielded(|| chore.work()).ok();
            finished = Some(Finished {
                variant,
                about,
                done,
            });
            count += 1;
        }
    }
}
