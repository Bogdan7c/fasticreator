//! Диск под копиями: зависает, просыпается и умирает вместе с программой посреди записи.
use super::*;
use crate::session::project::{Lifetime, Step};
use std::io;

/// Дольше этого зависшую папку не ждут.
const GIVES_UP_IN: Duration = Duration::from_millis(5);

#[derive(Clone, Default)]
pub(super) struct CopiesDisk(Arc<(Mutex<Now>, Condvar)>);

#[derive(Default)]
struct Now {
    is_held: bool,
    /// Программу убьют за миг до этого шага.
    dies_before: Option<Step>,
    is_dead: bool,
}

impl CopiesDisk {
    /// Места, куда ложатся копии нового окна. Зависает из них одна личная папка: у проектов диски свои.
    ///
    /// `has_more` — есть ли у программы ещё и временная папка: без неё места может не найтись вовсе.
    pub fn under(folder: &TempDir, has_more: bool) -> (Self, SafePlaces) {
        let disk = Self::default();
        let own = folder.file("own");
        let more = has_more.then(|| folder.file(SHARED));
        let places = SafePlaces::of(Some(own.clone()), more).that_live(Lifetime::Lasting);
        let (waiting, acting) = (disk.clone(), disk.clone());
        let patience = move || match waiting.is_held() {
            true => GIVES_UP_IN,
            false => HELD_AT_MOST,
        };
        let places = places.searched_for(HELD_AT_MOST);
        let places = places.on_disk(patience, move |step, path| {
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
            let waits = |now: &mut Now| now.is_held && !now.is_dead;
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

    fn becomes(&self, change: impl FnOnce(&mut Now)) {
        change(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
    }

    pub fn is_held(&self) -> bool {
        self.0.0.lock().unwrap().is_held
    }

    pub fn hangs(&self, is_held: bool) {
        self.becomes(|now| now.is_held = is_held);
    }

    pub fn dies(&self) {
        self.becomes(|now| now.is_dead = true);
    }

    pub fn dies_before(&self, step: Step) {
        self.becomes(|now| now.dies_before = Some(step));
    }
}
