//! Руки хозяина полок: свои потоки, которые исполняют просьбы окна и смотрят, не положил ли что-нибудь на полки кто-то другой. Кадра окна
//! они не ждут: свёрнутое окно кадров не рисует, а просьба человека обязана дойти до диска и тогда.
use super::{ShelvesHome, lists::Glance};
use crate::{
    config::BackgroundProgressConfig,
    disk_news::{DiskNews, LookPace, Looks, Places},
    shelves::records::Layout,
};
use std::{
    io,
    sync::{
        Arc, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Как часто смотрят на диск, пока там что-то меняется.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// На файлы списков и на папку шрифтов.
    pub lists: Duration,
    pub effects: Duration,
    pub templates: Duration,
    /// А так — пока новостей нет.
    pub quiet: Duration,
}

impl From<&BackgroundProgressConfig> for Pace {
    fn from(config: &BackgroundProgressConfig) -> Self {
        Self {
            lists: config.settings_check_interval,
            effects: config.effect_folder_interval,
            templates: config.template_check_interval,
            quiet: config.quiet_check_interval,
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

/// Что поручено потоку.
struct Watch {
    errand: Errand,
    /// За чем следить. Спрашивают перед каждым взглядом: папок внутри становится больше.
    places: fn(&ShelvesHome) -> Places,
    /// Один взгляд. Ответ — когда посмотреть ещё раз, даже если новостей не будет: сейчас увидели не всё.
    look: fn(&ShelvesHome) -> Option<Instant>,
}

impl ShelfHands {
    /// Большой набор таблиц, шаблон с видео и сетевой диск друг друга не держат: у каждой папки свой поток.
    pub fn start(home: &ShelvesHome, pace: Pace) -> io::Result<Self> {
        let hands = Self { home: home.clone() };
        let hire = |name: &str, settling, watch: Watch| {
            let home = home.clone();
            let hired = std::thread::Builder::new().name(name.to_owned());
            let pace = LookPace {
                settling,
                quiet: pace.quiet,
            };
            hired.spawn(move || home.keep_looking(pace, watch))
        };
        let lists = Watch {
            errand: Errand::Orders,
            places: ShelvesHome::places_of_lists,
            look: |home| {
                for layout in Layout::ALL {
                    home.meet(layout.shelf());
                    home.look_at_list(layout, Glance::WhenSettled);
                }
                home.look_at_fonts();
                None
            },
        };
        let effects = Watch {
            errand: Errand::None,
            places: ShelvesHome::places_of_effects,
            look: |home| {
                home.look_at_effects();
                home.next_walk_for_luts()
            },
        };
        let templates = Watch {
            errand: Errand::None,
            places: ShelvesHome::places_of_templates,
            look: |home| {
                home.meet(protocol::ShelfName::Templates);
                home.look_at_templates();
                None
            },
        };
        hire("shelves", pace.lists, lists)?;
        hire("effect-folder", pace.effects, effects)?;
        hire("templates", pace.templates, templates)?;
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
    fn keep_looking(&self, pace: LookPace, watch: Watch) {
        let has_news = Arc::<AtomicBool>::default();
        let mut news = DiskNews::start({
            let (home, has_news) = (self.clone(), Arc::clone(&has_news));
            move || {
                has_news.store(true, Ordering::Release);
                // Замок берут, чтобы не разминуться с тем, кто новость уже спросил, а уснуть ещё не успел.
                drop(home.known());
                home.0.bell.notify_all();
            }
        });
        let mut looks = Looks::new(pace);
        let mut pause = pace.settling;
        loop {
            // О чём система не расскажет, увидит редкий взгляд.
            let _heard = news.keep((watch.places)(self));
            let looked = super::survived(|| (watch.look)(self));
            let now = Instant::now();
            looks.looked(now);
            // Взгляд, который срывается, срывается обычно и в следующий раз: просьбы идут своим чередом, а он — всё реже.
            pause = match looked {
                Some(_) => pace.settling,
                None => (pause * 2).min(LONGEST_PAUSE),
            };
            let again = looked.flatten();
            let is_broken = looked.is_none();
            loop {
                if watch.errand == Errand::Orders {
                    self.do_asked();
                }
                let known = self.known();
                if known.is_over {
                    return;
                }
                if has_news.swap(false, Ordering::Acquire) {
                    looks.hear_news();
                }
                let until = if is_broken {
                    now + pause
                } else {
                    again.map_or(looks.next(now), |again| looks.next(now).min(again))
                };
                let has_orders = watch.errand == Errand::Orders && !known.asked.is_empty();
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
            self.look_at_effects_now();
            self.look_at_templates();
            self.look_at_fonts();
        }
    }
}
