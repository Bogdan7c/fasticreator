//! Часы: их переводят, сроки проходят, а папка просыпается не сразу.
use super::*;
use crate::{
    preferences::UnsavedWorkSettings,
    session::project::{Destination, Step, write},
};
use kernel::Cause;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

const DAY: i64 = 24 * 60 * 60;
/// Дольше этого копию, от которой отказались, не хранят: так стоит в настройках.
const KEPT_FOR: i64 = 30 * DAY;

/// Часы, общие для всех окон: на сколько секунд они разошлись с настоящими.
#[derive(Clone, Default)]
pub(super) struct Clock(Arc<AtomicI64>);

impl Clock {
    pub fn now(&self) -> SystemTime {
        let by = self.0.load(Ordering::Relaxed);
        let apart = Duration::from_secs(by.unsigned_abs());
        match by < 0 {
            true => SystemTime::now() - apart,
            false => SystemTime::now() + apart,
        }
    }

    fn by(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }

    fn is_set(&self, by: i64) {
        self.0.store(by, Ordering::Relaxed);
    }
}

/// Часы перевели: вперёд, назад или обратно. Терять из-за этого нельзя ничего.
pub(super) fn clock_is_changed(life: &mut Life) {
    let by = life.dice.pick(&[0, KEPT_FOR + DAY, -KEPT_FOR - DAY]);
    life.told.push(format!("  на {} суток", by / DAY));
    life.clock.is_set(by);
    life.launches_since_the_change = 0;
}

/// Прошли не часы, а дни: редактор за это время запускали. Отказы в конце концов стареют.
pub(super) fn days_pass(life: &mut Life) {
    life.launches_since_the_change = 2;
    for _ in 0..2 {
        life.clock.is_set(life.clock.by() + KEPT_FOR + DAY);
        life.looks_beside(&life.places.clone());
    }
}

/// Срок копии вышел, и одно окно вот-вот её уберёт. А другое в этот миг записало на её место настоящий проект и закрылось.
pub(super) fn saves_over_an_expired_copy(life: &mut Life) {
    if life.disk.now().is_held || life.copies.is_held() || life.app.save.is_waiting() {
        return;
    }
    let declined = life.ledger.declined();
    let found = life.found().into_iter();
    let mut stale = found.filter(|found| found.is_copy && declined.contains(&found.work));
    let Some(stale) = stale.next() else {
        return;
    };
    let path = stale.path;
    life.told.push(format!("  поверх {}", path.display()));
    life.launches_since_the_change = 2;
    life.ledger.is_asked_to_save(&life.open);
    let is_done = Arc::<AtomicBool>::default();
    let over = {
        let (host, home) = (
            life.app.controller.host().clone(),
            life.app.controller.home().clone(),
        );
        let (path, is_done) = (path.clone(), is_done.clone());
        move |step: Step, sweeps: &Path| {
            if step == Step::Sweep
                && sweeps == path
                && !is_done.load(Ordering::Acquire)
                && let Ok(Some(seen)) = FilePrint::on_disk(&path)
            {
                let to = Destination::replacing(&path, seen);
                let written = write(&host, &home, to, host.project_turn(), Cause::kernel());
                is_done.store(written.is_ok(), Ordering::Release);
                home.let_go();
            }
            Ok(())
        }
    };
    let places = life.places.clone().on_disk(|| HELD_AT_MOST, over);
    for _ in 0..3 {
        life.clock.is_set(life.clock.by() + KEPT_FOR + DAY);
        life.looks_beside(&places);
    }
    if is_done.load(Ordering::Acquire) {
        life.told.push("  записали".to_owned());
        life.saved_over.insert(path.clone());
        if life.work_at(&path).as_ref() != Some(&life.open) {
            life.fails("сохранённый проект убрали как копию", &life.found());
        }
        life.ledger.is_given_up(&life.open);
        // Заменить прежнюю копию согласились.
        life.ledger.is_given_up(&stale.work);
        life.follow_the_file();
        life.begins_again();
    }
}

impl Life {
    /// Соседняя программа запускается и закрывается: ищет оставшееся и прибирает за прежними.
    fn looks_beside(&self, places: &SafePlaces) {
        let keeps = UnsavedWorkSettings::default().keeps_discarded();
        let files = FILES.map(|name| self.folder.file(name));
        let files = match self.remembers_recent {
            true => &files[..],
            false => &[],
        };
        places.clone().keeping_discarded(keeps).untold_now(files);
    }
}
