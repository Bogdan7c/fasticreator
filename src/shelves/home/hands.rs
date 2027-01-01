//! Руки хозяина полок: свои потоки, которые исполняют просьбы окна и смотрят, не положил ли что-нибудь на полки кто-то другой. Кадра окна
//! они не ждут: свёрнутое окно кадров не рисует, а просьба человека обязана дойти до диска и тогда.
use super::{ShelvesHome, lists::Glance};
use crate::{config::BackgroundProgressConfig, shelves::records::Layout};
use std::{
    io,
    sync::PoisonError,
    time::{Duration, Instant},
};

/// Как часто смотрят на диск.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// На файлы списков и на папку шрифтов.
    pub lists: Duration,
    pub effects: Duration,
    pub templates: Duration,
}

impl From<&BackgroundProgressConfig> for Pace {
    fn from(config: &BackgroundProgressConfig) -> Self {
        Self {
            lists: config.settings_check_interval,
            effects: config.effect_folder_interval,
            templates: config.template_check_interval,
        }
    }
}

/// Пока они есть, просьбы окна доходят до диска, а чужие перемены — до окна и клиентов. Уходят не прощаясь: последние просьбы
/// дождётся [`ShelvesHome::finish`], а ждать здесь зависшего диска значило бы держать окно на экране.
pub struct ShelfHands {
    home: ShelvesHome,
}

/// Реже на полку, взгляд на которую сорвался, не смотрят. Не настройка: это уже ошибка программы, и она о ней сказала.
const LONGEST_PAUSE: Duration = Duration::from_secs(60);

/// Чем занят поток, кроме взгляда на диск.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Errand {
    /// Ещё и просьбами окна. Поток для них один: просьбы идут по порядку.
    Orders,
    None,
}

impl ShelfHands {
    /// Большой набор таблиц, шаблон с видео и сетевой диск друг друга не держат: у каждой папки свой поток.
    pub fn start(home: &ShelvesHome, pace: Pace) -> io::Result<Self> {
        let hands = Self { home: home.clone() };
        let hire = |name: &str, every, errand, look: fn(&ShelvesHome)| {
            let home = home.clone();
            let hired = std::thread::Builder::new().name(name.to_owned());
            hired.spawn(move || home.keep_looking(every, errand, look))
        };
        hire("shelves", pace.lists, Errand::Orders, |home| {
            for layout in Layout::ALL {
                home.meet(layout.shelf());
                home.look_at_list(layout, Glance::WhenSettled);
            }
            home.look_at_fonts();
        })?;
        hire("effect-folder", pace.effects, Errand::None, |home| {
            home.look_at_effects();
        })?;
        hire("templates", pace.templates, Errand::None, |home| {
            home.meet(protocol::ShelfName::Templates);
            home.look_at_templates();
        })?;
        Ok(hands)
    }
}

impl Drop for ShelfHands {
    fn drop(&mut self) {
        self.home.known().is_over = true;
        self.home.0.bell.notify_all();
    }
}

impl ShelvesHome {
    fn keep_looking(&self, every: Duration, errand: Errand, look: fn(&Self)) {
        let mut pause = every;
        loop {
            // Взгляд, который срывается, срывается обычно и в следующий раз: просьбы идут своим чередом, а он — всё реже.
            pause = match super::survived(|| look(self)) {
                Some(()) => every,
                None => (pause * 2).min(LONGEST_PAUSE),
            };
            let until = Instant::now() + pause;
            loop {
                if errand == Errand::Orders {
                    self.do_asked();
                }
                let known = self.known();
                if known.is_over {
                    return;
                }
                let has_orders = errand == Errand::Orders && !known.asked.is_empty();
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                if !has_orders {
                    let woken = self.0.bell.wait_timeout(known, left);
                    drop(woken.unwrap_or_else(PoisonError::into_inner));
                }
            }
        }
    }

    /// Один взгляд на все полки: проверке не нужны ни потоки, ни сроки.
    #[cfg(test)]
    pub fn look_now(&self) {
        for shelf in protocol::ShelfName::ALL {
            self.meet(shelf);
        }
        // Таблицы цвета обходят тем реже, чем дольше шёл прошлый обход. Здесь отдыха не ждут: иначе на занятой машине «взгляд
        // сейчас» показывал бы то, что лежало раньше.
        if let Some(folder) = super::lock(&self.0.effects).as_mut() {
            self.look_in(folder, super::Credit::Whole(&kernel::Cause::kernel()));
        }
        for _ in 0..2 {
            for layout in Layout::ALL {
                self.look_at_list(layout, Glance::WhenSettled);
            }
            self.look_at_effects();
            self.look_at_templates();
            self.look_at_fonts();
        }
    }
}
