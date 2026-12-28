//! Свежий ли у двери список пропусков. Владелец мог поменять его в другой программе, и отказывать по старому списку нельзя.
use std::{
    sync::{Mutex, OnceLock, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// Чаще этого за списком не ходят. Не настройка: стук чужаков не должен занимать диск, а столько подождать, прежде чем войти,
/// не заметит ни человек, ни программа.
const ASKS_AT_MOST_EVERY: Duration = Duration::from_millis(250);

type Renew = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub(crate) struct Renewal {
    how: OnceLock<Renew>,
    /// Когда список начали перечитывать в последний раз.
    began: Mutex<Option<Instant>>,
}

impl Renewal {
    /// Кто принесёт свежий список. Владелец у двери один, и второй раз его не назначают.
    pub fn by(&self, renew: Renew) {
        let _ = self.how.set(renew);
    }

    /// Приносит список не старше этого вызова. `false` — принести некому. Стучащие разом ждут одного чтения.
    ///
    /// Зовут из потока подключения и без замков двери: свежий список тут же раздаёт новые пропуска.
    pub fn renew(&self) -> bool {
        let Some(how) = self.how.get() else {
            return false;
        };
        let asked = Instant::now();
        let mut began = self.began.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(last) = *began {
            // Пока ждали своей очереди, другой уже начал читать позже нашего стука.
            if last >= asked {
                return true;
            }
            thread::sleep(ASKS_AT_MOST_EVERY.saturating_sub(last.elapsed()));
        }
        *began = Some(Instant::now());
        how();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };

    /// Толпа стучит разом и подряд, а за списком ходят редко. Каждому при этом достаётся чтение, начатое после его стука.
    #[test]
    fn a_crowd_does_not_read_the_list_each_time() {
        let renewal = Renewal::default();
        assert!(!renewal.renew(), "принести список некому");
        let read = Arc::<AtomicU32>::default();
        let counted = Arc::clone(&read);
        renewal.by(Box::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        }));
        let began = Instant::now();
        thread::scope(|scope| {
            for _ in 0..16 {
                scope.spawn(|| {
                    for _ in 0..2 {
                        let before = read.load(Ordering::SeqCst);
                        assert!(renewal.renew());
                        assert!(read.load(Ordering::SeqCst) > before, "список старый");
                    }
                });
            }
        });
        let most = began.elapsed().as_millis() / ASKS_AT_MOST_EVERY.as_millis() + 1;
        assert!(u128::from(read.load(Ordering::SeqCst)) <= most);
    }
}
