//! Щель между «место выбрали» и «место заняли» — для проверок. Угадывать её часами нельзя: на занятом компьютере проверка либо не успеет, либо
//! пройдёт, ничего не проверив.
pub mod every_call;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

type Deed = Box<dyn FnOnce() + Send>;

/// Кто какого места ждёт. Проверки идут рядом, а дороги к месту бывают в чужих потоках: различает их само место.
static WAITING: LazyLock<Mutex<HashMap<PathBuf, Deed>>> = LazyLock::new(Mutex::default);

fn waiting() -> MutexGuard<'static, HashMap<PathBuf, Deed>> {
    // Под замком только кладут и берут.
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Сделает `deed`, когда готовое вот-вот встанет на `place`: место уже выбрали, но ещё не заняли. Один раз.
pub fn just_before_settling(place: &Path, deed: impl FnOnce() + Send + 'static) {
    waiting().insert(place.to_owned(), Box::new(deed));
}

/// Готовое сейчас встанет на `place`.
pub(crate) fn meet_the_gap(place: &Path) {
    let deed = waiting().remove(place);
    if let Some(deed) = deed {
        deed();
    }
}
