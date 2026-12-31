//! Плёнки, о которых сейчас просят: просьба и собственный почин службы — одно дело.
//!
//! Пока просьба жива, где бы она ни стояла, сама служба за такую плёнку не берётся, а начатое своё бросает: две работы об одном делили бы одну руку, и остановить пришлось бы обе.
//! Просьбу сняли — плёнка снова ничья.
use super::known_films::{Cause, Print};
use crate::session::works::tools::Afresh;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};

/// Копия — о тех же просьбах.
#[derive(Clone, Default)]
pub(super) struct Asks(Arc<Asked>);

#[derive(Default)]
struct Asked {
    /// Сколько просьб о каждой.
    films: Mutex<HashMap<Print, usize>>,
    /// Кого будить, когда просьб стало больше или меньше. Пусто — о своих делах службу ещё не спрашивали.
    followers: OnceLock<Afresh>,
}

impl Asks {
    pub fn wakes(&self, followers: &Afresh) {
        self.0.followers.get_or_init(|| followers.clone());
    }

    /// О плёнке просят, пока жив ответ.
    pub fn take(&self, film: Print) -> Ask {
        *self.films().entry(film).or_default() += 1;
        self.tell();
        Ask {
            film,
            asks: self.clone(),
        }
    }

    pub fn is_asked(&self, film: Print) -> bool {
        self.films().contains_key(&film)
    }

    fn films(&self) -> MutexGuard<'_, HashMap<Print, usize>> {
        // Под замком только счёт: паника соседа его не портит.
        self.0.films.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self) {
        if let Some(followers) = self.0.followers.get() {
            followers.ask_again();
        }
    }
}

/// Просьба об одной плёнке.
pub(super) struct Ask {
    film: Print,
    asks: Asks,
}

impl Ask {
    /// Почему берутся за плёнку: `None` — никто не просил.
    pub const fn cause(ask: Option<&Self>) -> Cause {
        match ask {
            Some(_) => Cause::Asked,
            None => Cause::Ahead,
        }
    }
}

impl Drop for Ask {
    fn drop(&mut self) {
        {
            let mut films = self.asks.films();
            if let Some(count) = films.get_mut(&self.film) {
                *count -= 1;
                if *count == 0 {
                    films.remove(&self.film);
                }
            }
        }
        self.asks.tell();
    }
}
