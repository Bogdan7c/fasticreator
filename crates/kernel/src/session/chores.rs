//! Общие дела, которые правка оставляет после себя: чужие жесты поверх новой версии, вес истории, лишнее прошлое.
use super::{Session, lock::shielded};
use crate::{events::Cause, reasons};
use document::editor::{Chore, Done};
use protocol::{Refusal, RefusalCode};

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
        let mut done = None;
        let mut count = 0;
        loop {
            let is_over = share == Share::Own && count >= most;
            let chore = self.within(|inside, _| {
                if let Some(done) = done.take() {
                    let leftovers = inside.editor.accept(done);
                    inside.spent.push(Box::new(leftovers));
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
            done = self.do_chore(chore);
            count += 1;
        }
    }

    /// Пересчёт жеста зовёт расчёты служб, а они вправе упасть. Виноват в этом жест, а не документ: снимают только его.
    fn do_chore(&self, chore: Chore) -> Option<Done> {
        let author = chore.gesture_of();
        match shielded(|| chore.work()) {
            Ok(done) => Some(done),
            Err(_) => {
                self.within(|inside, now| {
                    let hand = author.and_then(|author| inside.hands.remove(&author));
                    match (author, hand) {
                        (Some(author), hand) => {
                            inside.editor.cancel_gesture_by(author);
                            let refusal = Refusal::new(RefusalCode::Failed)
                                .because(reasons::GESTURE_LOST)
                                .with("why", reasons::CRASHED);
                            if let Some(hand) = hand {
                                inside.hub.drop_gesture(hand.client, hand.gesture);
                                let cause = Cause::client(hand.client);
                                inside.hub.publish_refusal(cause, &refusal, now);
                            }
                        }
                        // Считать собственное прошлое ядро обязано уметь: раз не вышло, верить его памяти нельзя.
                        (None, _) => inside.is_damaged = true,
                    }
                });
                None
            }
        }
    }
}
