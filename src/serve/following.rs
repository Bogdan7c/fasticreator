//! Служба живёт по настройкам, пока служит: их меняют на ходу чужая программа, открытое рядом окно и правка файла руками.
//!
//! Это то же правило, что `obey_settings` у окна, для того, что у службы есть: срок автосохранения, каналы и чёрный ящик. Как
//! улучшать и писать кадры, движок каждый раз спрашивает сам.
use super::{NO_CHANNELS, channels};
use crate::{
    black_box::BlackBox,
    session::{door::DoorDesk, project::Scribe},
    terminal::say,
    workspace::{
        SettingsHome, WorkspaceSettings, complaint_line, facts_for_report, usual_diagnostics_folder,
    },
};
use channel::LocalChannel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Кого касаются настройки.
pub(super) struct Obeys {
    pub scribe: Scribe,
    pub black_box: Option<BlackBox>,
    /// `None` — служба говорит только с тем, кто её запустил, и каналов не открывает.
    pub door: Option<Arc<Mutex<DoorDesk>>>,
}

impl Obeys {
    fn obey(&mut self, settings: &WorkspaceSettings) {
        self.scribe.save_itself(settings.autosaving());
        self.scribe.keep_copies(settings.unsaved_work.copies());
        let recorder = settings.black_box.recorder(usual_diagnostics_folder());
        if let Some(black_box) = &mut self.black_box {
            black_box.apply(recorder);
            black_box.describe_settings(facts_for_report(settings));
        }
        if let Some(desk) = &self.door {
            let door = channels(&settings.door, LocalChannel::OF_THIS_SYSTEM);
            if !(door.local || door.web) {
                say(format_args!("{NO_CHANNELS}"));
            }
            lock(desk).follow(&door, &settings.clients);
        }
    }
}

/// Пока он есть, перемены настроек доходят до службы.
pub(super) struct Following(Arc<Mutex<Option<Obeys>>>);

impl Following {
    pub fn start(settings: &SettingsHome, obeys: Obeys) -> Self {
        let served = Arc::new(Mutex::new(Some(obeys)));
        let watched = Arc::clone(&served);
        let follow = move |settings: &SettingsHome| {
            if let Some(obeys) = &mut *lock(&watched) {
                obeys.obey(&settings.now());
            }
            if let Some(trouble) = settings.take_complaint() {
                say(format_args!("{}", complaint_line(&trouble)));
            }
        };
        // Первый раз — самому: пока службу собирали, настройки могли смениться, а файл их — оказаться сломанным.
        follow(settings);
        settings.followed_by(follow);
        Self(served)
    }

    /// Больше ни одна перемена ничего не тронет.
    pub fn stop(self) -> Obeys {
        let obeys = lock(&self.0).take();
        // Забирают их один раз: этот вызов забрал и само слежение.
        obeys.unwrap_or_else(|| unreachable!("слежение заканчивают один раз"))
    }
}

/// Упавший поток оставил после себя целое: под этими замками только зовут чужие методы.
pub(super) fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
