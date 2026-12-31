//! Место под всё снятое. Снимок занимает его с мига, когда под него завели память, и до мига, когда её отпустили, — у кого бы он
//! всё это время ни лежал: в запасе плеера, на экране, наготове или в очереди на чтение. Поэтому предел у всех один и дважды
//! ничего не считается.
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Default)]
pub struct SnapRoom {
    most: AtomicU64,
    used: AtomicU64,
}

/// Занятое. Место возвращается вместе с этим значением.
pub struct TakenRoom {
    room: Arc<SnapRoom>,
    bytes: u64,
}

impl SnapRoom {
    pub fn of(most: u64) -> Arc<Self> {
        let room = Self::default();
        room.allow(most);
        Arc::new(room)
    }

    /// Новый предел. Занятого сверх него не отбирают: просто нового не дадут, пока не освободится.
    pub fn allow(&self, most: u64) {
        self.most.store(most, Ordering::Relaxed);
    }

    pub fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }

    pub fn left(&self) -> u64 {
        let most = self.most.load(Ordering::Relaxed);
        most.saturating_sub(self.used())
    }

    /// `None` — столько уже не помещается.
    pub fn take(self: &Arc<Self>, bytes: u64) -> Option<TakenRoom> {
        let most = self.most.load(Ordering::Relaxed);
        let with_it = |used: u64| used.checked_add(bytes).filter(|used| *used <= most);
        let order = Ordering::Relaxed;
        self.used.try_update(order, order, with_it).ok()?;
        Some(TakenRoom {
            room: Arc::clone(self),
            bytes,
        })
    }
}

impl TakenRoom {
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }
}

impl Drop for TakenRoom {
    fn drop(&mut self) {
        self.room.used.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

/// Место — вещь, а не значение: два одинаковых заказа на снимки берут из одного и того же.
impl PartialEq for SnapRoom {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl fmt::Debug for SnapRoom {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "SnapRoom({} used, {} left)",
            self.used(),
            self.left()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_given_up_to_the_limit_and_comes_back() {
        let room = SnapRoom::of(10);
        let first = room.take(6).unwrap();
        assert!(room.take(5).is_none(), "дали больше, чем есть");
        assert_eq!(
            (room.used(), room.left()),
            (6, 4),
            "отказ ничего не занимает"
        );
        let second = room.take(4).unwrap();
        assert_eq!(room.left(), 0);
        drop(first);
        assert_eq!((room.used(), second.bytes()), (4, 4));
        // Предел сузили: занятое остаётся, нового не дают.
        room.allow(3);
        assert_eq!(room.left(), 0);
        assert!(room.take(1).is_none());
        drop(second);
        assert!(room.take(3).is_some());
    }

    #[test]
    fn an_endless_wish_is_refused_and_not_wrapped_around() {
        let room = SnapRoom::of(u64::MAX);
        let _held = room.take(1).unwrap();
        assert!(room.take(u64::MAX).is_none());
        assert_eq!(room.used(), 1);
    }
}
