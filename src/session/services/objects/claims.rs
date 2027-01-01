//! Чей путь чинят или ищут заново: на один предмет — одна такая работа.
//!
//! Две сразу затёрли бы друг друга, поэтому вторую не берут уже в миг просьбы, даже если первая ещё стоит в очереди. Отпускают предмет там же, где починка теряет к нему
//! интерес: новый кусок лёг, ничего не вышло или велели остановиться. Ждать, пока её память уберут, нельзя: заказчик слышит о конце раньше и вправе тут же просить снова.
use crate::model::ids::ObjectId;
use kernel::{ProjectTurn, StopFlag};
use protocol::{JobId, VariantId};
use std::sync::{
    Arc, Mutex, OnceLock, PoisonError, Weak,
    atomic::{AtomicBool, Ordering},
};

/// Предмет. Номера у проектов и веток свои.
pub(super) type Whose = (ProjectTurn, VariantId, ObjectId);

/// Починки, которые заказаны и ещё не кончились. Копия — та же самая память: путь меняют две службы, и затереть друг друга им нельзя.
#[derive(Clone, Default)]
pub(super) struct Claims(Arc<Mutex<Vec<Weak<Claim>>>>);

/// Предмет за одной починкой.
pub(super) struct Claim {
    whose: Whose,
    /// Работа и её знак остановки. Пусто — она ещё ждёт очереди.
    begun: OnceLock<(JobId, StopFlag)>,
    is_over: AtomicBool,
}

impl Claims {
    /// Берёт предмет. Ошибка — его уже чинят; номер работы известен, если та началась.
    pub fn take(&self, whose: Whose) -> Result<Arc<Claim>, Option<JobId>> {
        // Под замком только список: паника соседа его не портит.
        let mut claims = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        claims.retain(|claim| claim.upgrade().is_some_and(|claim| !claim.is_free()));
        let taken = claims.iter().filter_map(Weak::upgrade);
        let mut taken = taken.filter(|claim| claim.whose == whose);
        if let Some(taken) = taken.next() {
            return Err(taken.begun.get().map(|(job, _)| *job));
        }
        let claim = Arc::new(Claim {
            whose,
            begun: OnceLock::new(),
            is_over: AtomicBool::new(false),
        });
        claims.push(Arc::downgrade(&claim));
        Ok(claim)
    }
}

impl Claim {
    fn is_free(&self) -> bool {
        let is_stopped = || self.begun.get().is_some_and(|(_, stop)| stop.is_raised());
        self.is_over.load(Ordering::Acquire) || is_stopped()
    }

    /// Очередь дошла: чинит его эта работа.
    pub fn begin(&self, job: JobId, stop: StopFlag) {
        // Второй раз одну работу не начинают.
        let _ = self.begun.set((job, stop));
    }

    /// Предмет починке больше не нужен.
    pub fn release(&self) {
        self.is_over.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whose(variant: u64, object: u64) -> Whose {
        let object = ObjectId::from_value(object);
        (ProjectTurn::FIRST, VariantId(variant), object)
    }

    /// Предмет занят с просьбы до конца, чем бы та ни кончилась. Другому предмету и той же вещи в другой ветке это не мешает.
    #[test]
    fn an_object_is_taken_from_the_ask_to_the_end() {
        let claims = Claims::default();
        let own = claims.take(whose(1, 5)).ok().unwrap();
        assert_eq!(claims.take(whose(1, 5)).err(), Some(None), "ещё в очереди");
        assert!(claims.take(whose(1, 6)).is_ok() && claims.take(whose(2, 5)).is_ok());
        let stop = StopFlag::default();
        own.begin(JobId(7), stop.clone());
        assert_eq!(claims.take(whose(1, 5)).err(), Some(Some(JobId(7))));
        own.release();
        let second = claims.take(whose(1, 5)).ok().unwrap();
        // Заказ не приняли, и поручение выбросили.
        drop(second);
        let third = claims.take(whose(1, 5)).ok().unwrap();
        third.begin(JobId(8), stop);
        assert_eq!(claims.take(whose(1, 5)).err(), Some(Some(JobId(8))));
    }
}
