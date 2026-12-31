//! То, что нужно окну на каждом кадре. Лежит отдельно от стола: готовый заказ окно берёт, не дожидаясь решений, а пока никого не снимают,
//! не берёт ни одного замка.
use super::{
    desk::{Desk, Screen},
    guarded::Guarded,
};
use media_engine::snaps::SnapOrder;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering},
};

/// Что на экране окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    pub screen: Screen,
    /// Снят ли кадр, который сейчас на экране.
    pub is_taken: bool,
}

/// Окно пишет сюда, что показало, и спрашивает, ждёт ли этого стол; стол сначала говорит, что ждёт, и лишь потом смотрит, что показано.
/// Порядок у всех один ([`SeqCst`](Ordering::SeqCst)), поэтому хоть одна из сторон увидит другую и показанное не потеряется.
#[derive(Default)]
pub(super) struct Front {
    is_awaited: AtomicBool,
    is_taking: AtomicBool,
    /// [`Seen`] одним числом. Ноль — у программы нет окна.
    seen: AtomicU8,
    order: Guarded<Option<Arc<SnapOrder>>>,
}

/// Что вышло после решений стола.
pub(super) struct Published {
    /// Заказ сменился на другой: окно должно его взять.
    pub is_order_new: bool,
    /// Прежний, если сменился. Вместе с ним может уйти и лента звука, поэтому отпускают его без замка.
    pub former: Option<Arc<SnapOrder>>,
}

impl Seen {
    fn packed(self) -> u8 {
        let screen = match self.screen {
            Screen::Moves => 1,
            Screen::Stands => 2,
            Screen::Blank => 3,
        };
        screen << 1 | u8::from(self.is_taken)
    }

    fn of(packed: u8) -> Option<Self> {
        let screen = match packed >> 1 {
            1 => Screen::Moves,
            2 => Screen::Stands,
            3 => Screen::Blank,
            _ => return None,
        };
        let is_taken = packed & 1 == 1;
        Some(Self { screen, is_taken })
    }
}

impl Front {
    /// У программы появилось окно. Что в нём, оно скажет само.
    pub fn attach_window(&self) {
        let fresh = Seen {
            screen: Screen::Stands,
            is_taken: false,
        };
        let order = Ordering::SeqCst;
        // Окно уже что-то сказало — его слово вернее.
        let _known = self.seen.compare_exchange(0, fresh.packed(), order, order);
    }

    pub fn seen(&self) -> Option<Seen> {
        Seen::of(self.seen.load(Ordering::SeqCst))
    }

    /// Окно показало это. `is_taken` — снят ли новый кадр; `None` — на экране прежний. Ответ — ждёт ли этого стол.
    pub fn see(&self, screen: Screen, is_taken: Option<bool>) -> bool {
        // Пишет сюда одно окно, поэтому прочитанное не устареет.
        let known = self.seen().is_some_and(|seen| seen.is_taken);
        let is_taken = is_taken.unwrap_or(known);
        let seen = Seen { screen, is_taken };
        self.seen.store(seen.packed(), Ordering::SeqCst);
        self.is_awaited()
    }

    pub fn is_awaited(&self) -> bool {
        self.is_awaited.load(Ordering::SeqCst)
    }

    /// Снимают ли что-нибудь прямо сейчас.
    pub fn is_taking(&self) -> bool {
        self.is_taking.load(Ordering::Relaxed)
    }

    /// Стол берётся решать: с этого мига показанное окном ему нужно.
    pub fn call(&self) {
        self.is_awaited.store(true, Ordering::SeqCst);
    }

    /// Решено. Зовут под замком стола: иначе решения вышли бы не в том порядке.
    pub fn publish(&self, desk: &Desk) -> Published {
        let order = desk.order();
        let mut shown = self.order.lock();
        let is_same = match (&*shown, &order) {
            (Some(before), Some(after)) => Arc::ptr_eq(before, after),
            (None, None) => true,
            _ => false,
        };
        let is_order_new = !is_same && order.is_some();
        let former = if is_same {
            None
        } else {
            std::mem::replace(&mut *shown, order)
        };
        drop(shown);
        self.is_taking.store(desk.shots() > 0, Ordering::Relaxed);
        self.is_awaited
            .store(desk.awaits_the_window(), Ordering::SeqCst);
        Published {
            is_order_new,
            former,
        }
    }

    /// Готовый заказ. Замок здесь держат, только чтобы скопировать ссылку.
    pub fn order(&self) -> Option<Arc<SnapOrder>> {
        self.is_awaited().then(|| self.order.lock().clone())?
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn locks_taken(&self) -> usize {
        self.order.taken()
    }
}
