//! Сторож настроек: свой поток, который пишет файл, когда рука остановилась, замечает чужие записи и рассказывает о переменах.
//! Кадра окна он не ждёт: свёрнутое окно кадров не рисует, а выбор человека обязан дойти до файла и тогда.
use super::{Known, SettingsHome};
use kernel::News as Told;
use std::{
    sync::{MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Пока он жив, настройки доходят до файла и до клиентов. Уходя, дописывает начатое.
pub struct SettingsKeeper {
    home: SettingsHome,
    thread: Option<JoinHandle<()>>,
}

/// Дело, которому пришёл срок.
enum Duty {
    Leave,
    /// Позвать того, кто живёт по этим настройкам.
    Call,
    Tell,
    Write,
    Look,
    Sleep(Duration),
}

impl SettingsKeeper {
    pub fn start(home: SettingsHome) -> std::io::Result<Self> {
        let own = home.clone();
        let thread = std::thread::Builder::new()
            .name("settings".to_owned())
            .spawn(move || own.keep())?;
        Ok(Self {
            home,
            thread: Some(thread),
        })
    }
}

impl Drop for SettingsKeeper {
    fn drop(&mut self) {
        self.home.known().is_over = true;
        self.home.0.bell.notify_all();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("Сторож настроек упал раньше, чем его остановили");
        }
        self.home.write_now();
    }
}

impl Known {
    fn duty(&mut self, home: &SettingsHome, now: Instant) -> Duty {
        if self.is_over {
            return Duty::Leave;
        }
        if std::mem::take(&mut self.is_fresh) {
            return Duty::Call;
        }
        let tell_at = self.news.due(home.0.pace.news_every, now);
        if tell_at.is_some_and(|at| at <= now) {
            return Duty::Tell;
        }
        if self.write_at.is_some_and(|at| at <= now) {
            return Duty::Write;
        }
        if self.look_at <= now {
            self.look_at = now + home.0.pace.looks_every;
            return Duty::Look;
        }
        let next = [tell_at, self.write_at].into_iter().flatten();
        let next = next.fold(self.look_at, Instant::min);
        Duty::Sleep(next.saturating_duration_since(now))
    }
}

impl SettingsHome {
    fn keep(self) {
        let mut known = self.known();
        loop {
            match known.duty(&self, Instant::now()) {
                Duty::Leave => return,
                Duty::Sleep(length) => known = self.asleep(known, length),
                duty => {
                    let news = match duty {
                        Duty::Tell => Some(known.news.take(Instant::now())),
                        _ => None,
                    };
                    // Диска, ядра и чужого кода под замком не касаются.
                    drop(known);
                    match (duty, news) {
                        (_, Some((cause, body))) => {
                            if let Some(host) = self.host() {
                                host.publish(Told::new(cause, body));
                            }
                        }
                        (Duty::Call, _) => {
                            if let Some(follower) = self.0.follower.get() {
                                follower(&self);
                            }
                        }
                        (Duty::Write, _) if !self.is_file_busy() => self.write_now(),
                        (Duty::Look, _) => self.look(),
                        _ => {}
                    }
                    known = self.known();
                }
            }
        }
    }

    fn asleep<'a>(
        &'a self,
        known: MutexGuard<'a, Known>,
        length: Duration,
    ) -> MutexGuard<'a, Known> {
        let woken = self.0.bell.wait_timeout(known, length);
        woken.unwrap_or_else(PoisonError::into_inner).0
    }
}
