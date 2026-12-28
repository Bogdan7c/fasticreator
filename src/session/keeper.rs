//! Сторож сессии: ждёт сроков и новостей в своих потоках, чтобы окно не просыпалось зря и не пропускало чужих правок, даже
//! когда его не рисуют.
use kernel::{Ear, Host, Waker};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

/// Сроков нет — спать до звонка. Число лишь держит сон конечным: проснувшись, поток тут же засыпает снова.
const NOTHING_DUE: Duration = Duration::from_secs(3600);

/// Пока он жив, сроки ядра соблюдаются, а окно узнаёт о чужих правках. Потоки кончаются вместе с ним.
#[derive(Debug)]
pub struct Keeper {
    stop: Arc<AtomicBool>,
    wakers: Vec<Waker>,
    threads: Vec<JoinHandle<()>>,
}

impl Keeper {
    /// `ear` слышит новости окна, `wake` просит его перерисоваться.
    pub fn start(host: Host, ear: Ear, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let mut keeper = Self::of_dues(host)?;
        let stop = Arc::clone(&keeper.stop);
        keeper.listen("session-news", ear, move |ear| {
            // Последний звонок — не новость: им останавливают сам поток.
            if ear.wait_for_news(NOTHING_DUE) && !stop.load(Ordering::Acquire) {
                wake();
            }
        })?;
        Ok(keeper)
    }

    /// Следит за одними сроками: окна нет, и будить некого.
    pub fn of_dues(host: Host) -> std::io::Result<Self> {
        let mut keeper = Self {
            stop: Arc::default(),
            wakers: Vec::new(),
            threads: Vec::new(),
        };
        let dues = host.ear_for_tick();
        keeper.listen("session-keeper", dues, move |ear| {
            // Звонок мог прозвенеть, пока считали сроки: ухо выдано раньше и помнит его.
            ear.wait_for_news(host.tick().unwrap_or(NOTHING_DUE));
        })?;
        Ok(keeper)
    }

    fn listen(
        &mut self,
        name: &str,
        mut ear: Ear,
        mut turn: impl FnMut(&mut Ear) + Send + 'static,
    ) -> std::io::Result<()> {
        self.wakers.push(ear.waker());
        let stop = Arc::clone(&self.stop);
        let listening = move || {
            while !stop.load(Ordering::Acquire) {
                turn(&mut ear);
            }
        };
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(listening)?;
        self.threads.push(thread);
        Ok(())
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for waker in &self.wakers {
            waker.wake();
        }
        for thread in self.threads.drain(..) {
            if thread.join().is_err() {
                eprintln!("Сторож сессии упал раньше, чем его остановили");
            }
        }
    }
}
