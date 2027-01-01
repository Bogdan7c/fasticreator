//! Сторож настроек: свой поток, который пишет файл, когда рука остановилась, замечает чужие записи и рассказывает о переменах.
//! Кадра окна он не ждёт: свёрнутое окно кадров не рисует, а выбор человека обязан дойти до файла и тогда.
use super::{Known, SettingsHome};
use crate::disk_news::DiskNews;
use std::{
    sync::{MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Пока он жив, настройки доходят до файла и до клиентов. Уходит он не прощаясь: последняя запись —
/// [`SettingsHome::write_last`], а ждать здесь зависшего диска значило бы держать окно на экране.
pub struct SettingsKeeper {
    home: SettingsHome,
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
        std::thread::Builder::new()
            .name("settings".to_owned())
            .spawn(move || own.keep())?;
        Ok(Self { home })
    }
}

impl Drop for SettingsKeeper {
    fn drop(&mut self) {
        self.home.known().is_over = true;
        self.home.0.bell.notify_all();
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
        let look_at = self.looks.next(now);
        if look_at <= now {
            return Duty::Look;
        }
        let next = [tell_at, self.write_at].into_iter().flatten();
        let next = next.fold(look_at, Instant::min);
        Duty::Sleep(next.saturating_duration_since(now))
    }
}

impl SettingsHome {
    fn keep(self) {
        let home = self.clone();
        let mut news = DiskNews::start(move || {
            home.known().looks.hear_news();
            home.0.bell.notify_all();
        });
        let mut known = self.known();
        loop {
            match known.duty(&self, Instant::now()) {
                Duty::Leave => {
                    // Новости диска берут тот же замок, и ждать их конца под ним нельзя.
                    drop(known);
                    return;
                }
                Duty::Sleep(length) => known = self.asleep(known, length),
                duty => {
                    // Диска, ядра и чужого кода под замком не касаются.
                    drop(known);
                    match duty {
                        Duty::Tell => self.tell(),
                        Duty::Call => {
                            if let Some(follower) = self.0.follower.get() {
                                follower(&self);
                            }
                        }
                        // Беду с файлом уже записали: расскажет о ней тот, кого позовут.
                        Duty::Write if !self.is_file_busy() => drop(self.write_now()),
                        Duty::Look => {
                            let heard = news.keep(self.0.store.watched()).heard;
                            let found = self.look();
                            let looks = &mut self.known().looks;
                            looks.rely_on(heard);
                            looks.looked(Instant::now(), found);
                        }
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
