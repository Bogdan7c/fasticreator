//! Общие дела, которые правка оставляет после себя: чужие жесты поверх новой версии, вес истории, лишнее прошлое.
use super::{
    Session,
    hands::{HandKind, crashed, lost},
    lock::shielded,
    state::Inside,
};
use crate::{events::Cause, time::Now};
use document::editor::{Author, ChoreSubject, Done};
use protocol::Refusal;
use std::sync::Arc;

/// Сделанное дело и то, о чём оно было.
struct Finished {
    about: ChoreSubject,
    /// `None` — расчёт упал.
    done: Option<Done>,
}

impl Inside {
    fn accept_chore(&mut self, finished: Finished, now: Now) {
        let Finished { about, done } = finished;
        match (done, about.gesture_of()) {
            (Some(done), author) => {
                self.editor.accept(done);
                if let Some(author) = author {
                    self.end_if_lost(author, now);
                }
            }
            // Упало дело прежнего проекта или уже снятого жеста: нынешний ни при чём.
            (None, _) if !self.editor.still_has(about) => {}
            (None, Some(author)) => self.end_alone(author, crashed(), now),
            // Считать собственное прошлое ядро обязано уметь: раз не вышло, верить его памяти нельзя.
            (None, None) => self.is_damaged = true,
        }
    }

    /// Чужая правка сняла жест. Чужому клиенту говорят об этом сразу, а свой код узнает, когда спросит.
    fn end_if_lost(&mut self, author: Author, now: Now) {
        let kind = self.hands.get(&author).map(|hand| hand.kind);
        if kind != Some(HandKind::Sent) {
            return;
        }
        if let Some(cause) = self.editor.lost_gesture(author).cloned() {
            self.end_alone(author, lost(cause), now);
        }
    }

    /// Хозяин в это время ни о чём не просил, поэтому об отказе рассказывают и событием.
    fn end_alone(&mut self, author: Author, refusal: Refusal, now: Now) {
        let refusal = Arc::new(refusal);
        let client = self.hands.get(&author).map(|hand| hand.client);
        self.lose_hand(author, Arc::clone(&refusal), now);
        match client {
            Some(client) => self
                .hub
                .publish_refusal(Cause::client(client), &*refusal, now),
            None => {
                self.editor.cancel_gesture_by(author);
            }
        }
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
                let chore = is_sound.then(|| inside.editor.next_chore()).flatten();
                if chore.is_some() && is_over {
                    // Остальное доделает сторож.
                    inside.hub.ring_for_tick();
                }
                let chore = chore.filter(|_| !is_over);
                inside.is_tidying = chore.is_some();
                chore
            });
            let Some(chore) = chore else {
                return;
            };
            let about = chore.subject();
            // Пересчёт жеста зовёт расчёты служб, а они вправе упасть.
            let done = shielded(|| chore.work()).ok();
            finished = Some(Finished { about, done });
            count += 1;
        }
    }
}
