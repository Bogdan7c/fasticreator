//! Диск под копиями: зависает, просыпается и умирает вместе с программой посреди записи.
use super::*;
use crate::session::project::{Lifetime, Step};
use std::io;
use std::sync::Condvar;

/// Дольше этого зависшую папку не ждут. Столько же дают и соседней, исправной, поэтому запас нужен и на занятую машину.
const GIVES_UP_IN: Duration = Duration::from_millis(40);

#[derive(Clone, Default)]
pub(super) struct CopiesDisk(Arc<(Mutex<Now>, Condvar)>);

#[derive(Default)]
struct Now {
    is_held: bool,
    /// Личная папка не отвечает тем, кто ищет в ней копии.
    is_asleep: bool,
    /// Программу убьют за миг до этого шага.
    dies_before: Option<Step>,
    is_dead: bool,
    /// Файл, который подменят, пока диск подтверждает, что тот до него дошёл, и чем.
    swaps: Option<(PathBuf, Vec<u8>)>,
}

/// Папка в памяти компьютера: перезагрузка её сотрёт.
pub(super) const IN_MEMORY: &str = "memory";

pub(super) fn is_in_memory(path: &Path) -> bool {
    path.iter().any(|part| part == IN_MEMORY)
}

fn lives(folder: &Path) -> Lifetime {
    match is_in_memory(folder) {
        true => Lifetime::UntilRestart,
        false => Lifetime::Lasting,
    }
}

impl CopiesDisk {
    /// Места, куда ложатся копии нового окна. Зависает из них одна личная папка: у проектов диски свои.
    ///
    /// `has_more` — есть ли у программы ещё и временная папка: без неё места может не найтись вовсе.
    pub fn under(folder: &TempDir, has_more: bool, clock: &Clock) -> (Self, SafePlaces) {
        let disk = Self::default();
        let own = folder.file("own");
        let more = has_more.then(|| folder.file(SHARED));
        let places = SafePlaces::of(Some(own.clone()), more).that_answer(lives);
        let (waiting, acting) = (disk.clone(), disk.clone());
        let patience = move || match waiting.is_held() {
            true => GIVES_UP_IN,
            false => HELD_AT_MOST,
        };
        let clock = clock.clone();
        let places = places.searched_for(HELD_AT_MOST).at(move || clock.now());
        let places = places.on_disk(patience, move |step, path| {
            if step == Step::Confirm {
                acting.swaps(path);
            }
            acting.comes_to(step, path.starts_with(&own))
        });
        (disk, places)
    }

    fn comes_to(&self, step: Step, is_own: bool) -> io::Result<()> {
        let (now, changed) = &*self.0;
        let mut now = now.lock().unwrap();
        if now.dies_before == Some(step) {
            now.is_dead = true;
        }
        if is_own && !now.is_dead {
            // О зависшей уборке есть своя проверка: здесь её конца ждут после каждого шага.
            let is_search = step == Step::Search;
            let is_copy = step == Step::Copy;
            let waits = |now: &mut Now| {
                let is_silent = match is_search {
                    true => now.is_asleep,
                    false => is_copy && now.is_held,
                };
                is_silent && !now.is_dead
            };
            now = changed
                .wait_timeout_while(now, HELD_AT_MOST, waits)
                .unwrap()
                .0;
        }
        let is_dead = now.is_dead;
        drop(now);
        if is_dead {
            // Убитый ничего за собой не убирает.
            std::panic::resume_unwind(Box::new("программу убили"));
        }
        Ok(())
    }

    /// Пока диск отвечал, на месте файла оказалось другое.
    fn swaps(&self, file: &Path) {
        let mut now = self.0.0.lock().unwrap();
        if let Some((_, theirs)) = now.swaps.take_if(|(planned, _)| planned == file) {
            fs::write(file, theirs).unwrap();
        }
    }

    /// Подменит `file`, когда диск попросят его подтвердить. `None` — не подменит ничего. Отвечает, успели ли подменить по прежней просьбе.
    pub fn will_swap(&self, plan: Option<(PathBuf, Vec<u8>)>) -> bool {
        let mut now = self.0.0.lock().unwrap();
        let is_done = now.swaps.is_none();
        now.swaps = plan;
        is_done
    }

    fn becomes(&self, change: impl FnOnce(&mut Now)) {
        change(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
    }

    pub fn is_held(&self) -> bool {
        self.0.0.lock().unwrap().is_held
    }

    /// Кончилась ли программа, у которой этот диск под копиями.
    pub fn is_dead(&self) -> bool {
        self.0.0.lock().unwrap().is_dead
    }

    pub fn hangs(&self, is_held: bool) {
        self.becomes(|now| now.is_held = is_held);
    }

    /// Личная папка не отвечает, когда в ней ищут, или наконец ответила.
    pub fn sleeps(&self, is_asleep: bool) {
        self.becomes(|now| now.is_asleep = is_asleep);
    }

    pub fn dies(&self) {
        self.becomes(|now| now.is_dead = true);
    }

    pub fn dies_before(&self, step: Step) {
        self.becomes(|now| now.dies_before = Some(step));
    }
}
