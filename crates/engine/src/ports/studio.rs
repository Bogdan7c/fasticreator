//! Поток, в котором делают кадры или звук. Просьбы идут по одной, в порядке прихода: у одного клиента в дороге не бывает двух,
//! поэтому клиенты чередуются сами.
use super::workshop::Kit;
use kernel::{Supply, reasons};
use protocol::{Refusal, RefusalCode};
use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel},
    },
    thread::JoinHandle,
    time::Duration,
};

/// Дело мастера. Сам он живёт в своём потоке и никуда из него не уходит: внутри открытые файлы и рисовальщик.
pub(super) trait Craft: 'static {
    type Order: Send + 'static;

    /// `cancel` поднимают, когда программа закрывается.
    fn make(
        &mut self,
        order: Self::Order,
        kit: Kit,
        cancel: &AtomicBool,
    ) -> Result<Supply, Refusal>;

    /// Давно ничего не просили: закрыть файлы и отдать память.
    fn rest(&mut self);
}

struct Errand<Order> {
    order: Order,
    kit: Kit,
    answer: SyncSender<Result<Supply, Refusal>>,
}

enum Desk<Order> {
    /// Ещё не просили, или мастер упал: следующая просьба наймёт нового.
    Empty,
    Working {
        errands: Sender<Errand<Order>>,
        thread: JoinHandle<()>,
    },
    Closed,
}

pub(super) struct Studio<C: Craft> {
    name: &'static str,
    rest_after: Duration,
    hire: fn() -> C,
    desk: Mutex<Desk<C::Order>>,
    is_closing: Arc<AtomicBool>,
}

impl<C: Craft> Studio<C> {
    pub fn new(name: &'static str, rest_after: Duration, hire: fn() -> C) -> Self {
        Self {
            name,
            rest_after,
            hire,
            desk: Mutex::new(Desk::Empty),
            is_closing: Arc::default(),
        }
    }

    /// Ждёт, пока сделают. Зовут из потока клиента.
    pub fn make(&self, order: C::Order, kit: Kit) -> Result<Supply, Refusal> {
        let (answer, made) = sync_channel(1);
        let errand = Errand { order, kit, answer };
        // Мастер мог упасть на прошлой просьбе: тогда поручение возвращается, и его получит новый.
        if let Err(errand) = self.errands()?.send(errand).map_err(|lost| lost.0) {
            self.forget_the_fallen();
            self.errands()?.send(errand).map_err(|_| fell())?;
        }
        made.recv().unwrap_or_else(|_| {
            self.forget_the_fallen();
            Err(fell())
        })
    }

    fn desk(&self) -> MutexGuard<'_, Desk<C::Order>> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn errands(&self) -> Result<Sender<Errand<C::Order>>, Refusal> {
        let mut desk = self.desk();
        match &*desk {
            Desk::Working { errands, .. } => return Ok(errands.clone()),
            Desk::Closed => return Err(Refusal::new(RefusalCode::Unavailable)),
            Desk::Empty => {}
        }
        let (errands, asked) = channel();
        let (hire, rest_after) = (self.hire, self.rest_after);
        let is_closing = Arc::clone(&self.is_closing);
        let thread = std::thread::Builder::new()
            .name(self.name.to_owned())
            .spawn(move || work(&mut hire(), &asked, rest_after, &is_closing))
            .map_err(|error| {
                let refusal = Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_FAILED);
                refusal.with("why", error.to_string())
            })?;
        *desk = Desk::Working {
            errands: errands.clone(),
            thread,
        };
        Ok(errands)
    }

    /// Освобождает место упавшего. Живого не трогает: его уже мог нанять другой клиент.
    fn forget_the_fallen(&self) {
        let mut desk = self.desk();
        if let Desk::Working { thread, .. } = &*desk
            && thread.is_finished()
        {
            *desk = Desk::Empty;
        }
    }

    pub fn close(&self) {
        self.is_closing.store(true, Ordering::Relaxed);
        let former = std::mem::replace(&mut *self.desk(), Desk::Closed);
        if let Desk::Working { errands, thread } = former {
            drop(errands);
            if thread.join().is_err() {
                eprintln!("{}: поток упал", self.name);
            }
        }
    }
}

impl<C: Craft> Drop for Studio<C> {
    fn drop(&mut self) {
        self.close();
    }
}

fn work<C: Craft>(
    craft: &mut C,
    asked: &Receiver<Errand<C::Order>>,
    rest_after: Duration,
    cancel: &AtomicBool,
) {
    let mut is_resting = true;
    loop {
        let errand = if is_resting {
            asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            asked.recv_timeout(rest_after)
        };
        match errand {
            Ok(Errand { order, kit, answer }) => {
                is_resting = false;
                // Просивший мог уйти: тогда сделанное тут же освобождается.
                let _ = answer.send(craft.make(order, kit, cancel));
            }
            Err(RecvTimeoutError::Timeout) => {
                craft.rest();
                is_resting = true;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn fell() -> Refusal {
    Refusal::new(RefusalCode::Failed)
        .because(reasons::ENGINE_FAILED)
        .with("why", "crashed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shelves::Shelves;
    use media_engine::films::FilmStyle;
    use std::sync::atomic::AtomicUsize;

    /// Сколько мастеров наняли, сколько раз они отдохнули и сколько ушло.
    static HIRED: AtomicUsize = AtomicUsize::new(0);
    static RESTED: AtomicUsize = AtomicUsize::new(0);
    static LEFT: AtomicUsize = AtomicUsize::new(0);

    struct Clumsy;

    impl Drop for Clumsy {
        fn drop(&mut self) {
            LEFT.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Craft for Clumsy {
        type Order = &'static str;

        fn make(&mut self, order: &'static str, _: Kit, _: &AtomicBool) -> Result<Supply, Refusal> {
            assert_ne!(order, "break", "упал намеренно");
            Err(Refusal::new(RefusalCode::NotFound).with("order", order))
        }

        fn rest(&mut self) {
            RESTED.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Мастер падает один раз, а просьбы после этого исполняет новый. Без дела он отдыхает, закрытый — не нанимается.
    #[test]
    fn a_fallen_craftsman_is_replaced_and_a_closed_studio_hires_nobody() {
        let kit = Kit {
            gpu: media_engine::test_support::gpu(),
            shelves: Shelves::within("/nonexistent"),
            prepared: FilmStyle::default(),
        };
        let hire = || {
            HIRED.fetch_add(1, Ordering::SeqCst);
            Clumsy
        };
        let studio = Studio::new("test-studio", Duration::from_millis(5), hire);
        assert_eq!(
            HIRED.load(Ordering::SeqCst),
            0,
            "без просьб никого не нанимают"
        );
        let ask = |order| {
            let refusal = studio.make(order, kit.clone()).map(drop).unwrap_err();
            (refusal.code, refusal.reason.map(String::from))
        };
        let answered = (RefusalCode::NotFound, None);
        assert_eq!(ask("one"), answered);
        let fell = Some(reasons::ENGINE_FAILED.to_owned());
        assert_eq!(ask("break"), (RefusalCode::Failed, fell));
        // Поток падает не мгновенно: просьба, пришедшая в этот миг, узнаёт то же, а следующая — уже нет.
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while ask("two") != answered {
            assert!(std::time::Instant::now() < until, "нового так и не наняли");
        }
        assert_eq!(HIRED.load(Ordering::SeqCst), 2);
        while RESTED.load(Ordering::SeqCst) == 0 {
            assert!(std::time::Instant::now() < until, "мастер не отдыхает");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(ask("three"), answered, "после отдыха работает прежний");
        studio.close();
        assert_eq!(
            LEFT.load(Ordering::SeqCst),
            2,
            "закрытая студия дождалась ухода"
        );
        assert_eq!(ask("late").0, RefusalCode::Unavailable);
        assert_eq!(HIRED.load(Ordering::SeqCst), 2);
    }
}
